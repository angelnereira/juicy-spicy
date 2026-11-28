//! Puente TCP local de juicy-spicy.
//!
//! Protocolo (una línea JSON por mensaje, terminada en `\n`):
//!
//! - petición: `{"id":"1","method":"status","params":{}}`
//! - éxito:    `{"id":"1","ok":true,"result":<StateSnapshot>}`
//! - error:    `{"id":"1","ok":false,"error":"..."}`
//! - push:     `{"event":"state_changed","state":<StateSnapshot>}`
//!
//! Métodos: `status`, `load_track`, `play`, `pause`, `set_bpm`,
//! `set_gain` (alias `set_volume` de la UI), `set_eq`, `set_crossfader`,
//! `cue`, `sync`,
//! `youtube_import` (metadatos de playlist vía API oficial),
//! `project_open` (abre un manifiesto `.jsmx` y sus `.mix`).
//! Los controles tipo Mixxx (`gain`, `eq`, `crossfader`, `cue`) viajan en cada
//! snapshot con `#[serde(default)]`, por lo que snapshots antiguos siguen
//! siendo válidos al deserializarse.
//! El transporte usa `std::net::TcpListener` y un hilo por conexión; no hay
//! dependencias de async runtime. El push lo emite un hilo de eventos único
//! que escribe en los sockets registrados y descarta los que ya murieron.

use juicy_core::{AppState, EqBand};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

/// Petición entrante del protocolo del puente.
#[derive(Debug, Deserialize)]
pub struct Request {
    /// Se devuelve tal cual en la respuesta (el contrato usa IDs como `"1"`).
    #[serde(default)]
    pub id: Value,
    pub method: String,
    #[serde(default = "empty_params")]
    pub params: Value,
}

fn empty_params() -> Value {
    json!({})
}

type ClientId = u64;
type SharedClients = Arc<Mutex<HashMap<ClientId, Arc<Mutex<TcpStream>>>>>;
/// (cliente que originó el cambio o `None` para todos, línea ya serializada).
type Push = (Option<ClientId>, String);

/// Enlaza `addr` y atiende conexiones hasta que el listener se cierra.
///
/// `addr` acepta lo que acepte `ToSocketAddrs` (`"127.0.0.1:8787"`, un
/// `SocketAddr`, etc.). Cada conexión se atiende en su propio hilo y comparte
/// un clon de `AppState`.
pub fn serve<A: ToSocketAddrs>(addr: A, state: AppState) -> Result<(), String> {
    let listener = TcpListener::bind(addr)
        .map_err(|e| format!("no se pudo enlazar el puente TCP: {e}"))?;
    serve_listener(listener, state)
}

/// Igual que [`serve`] pero con el `TcpListener` ya enlazado.
///
/// Permite arrancar el daemon en un puerto efímero (`127.0.0.1:0`) sin carrera
/// entre «descubrir el puerto» y «enlazarlo», algo que usan los tests.
pub fn serve_listener(listener: TcpListener, state: AppState) -> Result<(), String> {
    let clients: SharedClients = Arc::new(Mutex::new(HashMap::new()));
    let push_tx = spawn_event_thread(Arc::clone(&clients))?;
    let mut next_id = 0u64;

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                next_id = next_id.wrapping_add(1);
                let client_id = next_id;
                let state = state.clone();
                let clients = Arc::clone(&clients);
                let push_tx = push_tx.clone();
                thread::Builder::new()
                    .name(format!("juicy-bridge-conn-{client_id}"))
                    .spawn(move || {
                        handle_connection(client_id, stream, state, clients, push_tx);
                    })
                    .map_err(|e| format!("no se pudo lanzar el hilo de conexión: {e}"))?;
            }
            Err(e) => eprintln!("juicy-bridge: conexión rechazada: {e}"),
        }
    }

    Ok(())
}

/// Hilo único de eventos: recibe líneas `state_changed` ya serializadas y las
/// reparte a todos los clientes registrados. Nunca toca `AppState`, por lo que
/// no puede bloquear a los hilos de conexión mientras escriben en la red.
fn spawn_event_thread(clients: SharedClients) -> Result<Sender<Push>, String> {
    let (tx, rx) = mpsc::channel::<Push>();
    thread::Builder::new()
        .name("juicy-bridge-events".to_string())
        .spawn(move || {
            while let Ok((origin, line)) = rx.recv() {
                broadcast_line(&clients, &line, origin);
            }
        })
        .map_err(|e| format!("no se pudo lanzar el hilo de eventos: {e}"))?;
    Ok(tx)
}

/// Escribe una línea a todos los clientes vivos. Los sockets que fallan al
/// escribir se eliminan del registro para no seguir enviando a muertos.
fn broadcast_line(clients: &SharedClients, line: &str, origin: Option<ClientId>) {
    let dead: Vec<ClientId> = {
        let map = match clients.lock() {
            Ok(map) => map,
            Err(_) => return,
        };
        map.iter()
            .filter_map(|(id, stream)| {
                // Quien originó la mutación ya recibe el snapshot nuevo como
                // respuesta: no debe recibir además un push que compita con
                // ella en el mismo socket.
                if origin == Some(*id) {
                    return None;
                }
                let mut guard = match stream.lock() {
                    Ok(guard) => guard,
                    Err(_) => return Some(*id),
                };
                match guard.write_all(line.as_bytes()).and_then(|_| guard.flush()) {
                    Ok(()) => None,
                    Err(_) => Some(*id),
                }
            })
            .collect()
    };

    if !dead.is_empty() {
        if let Ok(mut map) = clients.lock() {
            for id in dead {
                map.remove(&id);
            }
        }
    }
}

/// Atiende un socket: registra su parte escritora, lee peticiones línea a línea
/// y las responde. El `try_clone` evita que el push y la respuesta se peleen por
/// el mismo handle; el mutex compartido serializa todas las escrituras.
fn handle_connection(
    client_id: ClientId,
    stream: TcpStream,
    state: AppState,
    clients: SharedClients,
    push_tx: Sender<Push>,
) {
    let writer = match stream.try_clone() {
        Ok(writer) => Arc::new(Mutex::new(writer)),
        Err(e) => {
            eprintln!("juicy-bridge: no se pudo clonar el socket {client_id}: {e}");
            return;
        }
    };

    if let Ok(mut map) = clients.lock() {
        map.insert(client_id, Arc::clone(&writer));
    }

    let reader = BufReader::new(stream);
    for line in reader.lines() {
        let line = match line {
            Ok(line) => line,
            Err(_) => break,
        };
        if line.trim().is_empty() {
            continue;
        }

        let (response, pending_push) = match serde_json::from_str::<Request>(&line) {
            Ok(request) => handle_request(&state, request),
            Err(e) => (
                json!({
                    "id": Value::Null,
                    "ok": false,
                    "error": format!("JSON inválido: {e}"),
                }),
                None,
            ),
        };

        let mut payload = match serde_json::to_string(&response) {
            Ok(payload) => payload,
            Err(_) => break,
        };
        payload.push('\n');

        let alive = {
            let mut guard = match writer.lock() {
                Ok(guard) => guard,
                Err(_) => break,
            };
            guard
                .write_all(payload.as_bytes())
                .and_then(|_| guard.flush())
                .is_ok()
        };
        if !alive {
            break;
        }

        // Garantía respuesta-primero: la respuesta con el mismo `id` ya fue
        // escrita y flushed en este socket. Solo entonces se difunde el push
        // a los demás clientes; el originante queda excluido de él.
        if let Some(push) = pending_push {
            let _ = push_tx.send((Some(client_id), push));
        }
    }

    if let Ok(mut map) = clients.lock() {
        map.remove(&client_id);
    }
}

/// Convierte una petición en `(respuesta, push pendiente)`. El push NO se envía
/// aquí: el hilo de conexión lo encola después de haber escrito la respuesta,
/// para que nunca corra delante de ella en el socket del solicitante.
fn handle_request(state: &AppState, request: Request) -> (Value, Option<String>) {
    let Request { id, method, params } = request;
    match dispatch(state, &method, &params) {
        Ok((result, push)) => (
            json!({ "id": id, "ok": true, "result": result }),
            push,
        ),
        Err(error) => (
            json!({ "id": id, "ok": false, "error": error }),
            None,
        ),
    }
}

fn dispatch(
    state: &AppState,
    method: &str,
    params: &Value,
) -> Result<(Value, Option<String>), String> {
    match method {
        "status" => Ok((snapshot_value(state)?, None)),
        "load_track" => {
            let deck = parse_deck(params)?;
            let path = params
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "path requerido".to_string())?;
            state.set_track(deck, path.to_string())?;
            changed(state)
        }
        "play" => {
            let deck = parse_deck(params)?;
            state.set_playing(deck, true)?;
            changed(state)
        }
        "pause" => {
            let deck = parse_deck(params)?;
            state.set_playing(deck, false)?;
            changed(state)
        }
        "set_bpm" => {
            let deck = parse_deck(params)?;
            let bpm = params
                .get("bpm")
                .and_then(Value::as_f64)
                .ok_or_else(|| "bpm requerido".to_string())?;
            state.set_bpm(deck, bpm)?;
            changed(state)
        }
        "set_gain" => {
            let deck = parse_deck(params)?;
            let value = parse_unit(params, "value")?;
            state.set_gain(deck, value)?;
            changed(state)
        }
        // Alias usado por la sección de mezcla de la UI (`volume` en vez de
        // `value`): el fader de canal es la misma ganancia normalizada.
        "set_volume" => {
            let deck = parse_deck(params)?;
            let value = parse_unit(params, "volume")?;
            state.set_gain(deck, value)?;
            changed(state)
        }
        "set_eq" => {
            let deck = parse_deck(params)?;
            let raw_band = params
                .get("band")
                .and_then(Value::as_str)
                .ok_or_else(|| "band requerido (low|mid|high)".to_string())?;
            let band = EqBand::parse(raw_band)?;
            let value = parse_unit(params, "value")?;
            state.set_eq(deck, band, value)?;
            changed(state)
        }
        "set_crossfader" => {
            let value = parse_unit(params, "value")?;
            state.set_crossfader(value)?;
            changed(state)
        }
        "cue" => {
            let deck = parse_deck(params)?;
            state.cue(deck)?;
            changed(state)
        }
        "sync" => {
            let deck = parse_deck(params)?;
            state.sync(deck)?;
            changed(state)
        }
        "youtube_import" => {
            let url = params
                .get("url")
                .and_then(Value::as_str)
                .ok_or_else(|| "url requerido".to_string())?;
            if url.trim().is_empty() {
                return Err("url no puede estar vacío".into());
            }
            // Solo metadatos vía YouTube Data API v3; nunca audio ni streams.
            let library = juicy_ytmusic::sync(url)
                .map_err(|e| format!("importación de YouTube Music falló: {e}"))?;
            let result = serde_json::to_value(library)
                .map_err(|e| format!("no se pudo serializar la biblioteca: {e}"))?;
            Ok((result, None))
        }
        "project_open" => {
            let path = params
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "path requerido (.jsmx)".to_string())?;
            let (project, mixes) = juicy_format::resolve_project(path)
                .map_err(|e| format!("no se pudo abrir el proyecto: {e}"))?;
            let playlists: Vec<Value> = mixes
                .iter()
                .map(|mix| {
                    json!({
                        "name": mix.name,
                        "playlist_id": mix.playlist_id,
                        "source_url": mix.source_url,
                        "tracks": mix.tracks.len(),
                    })
                })
                .collect();
            let summary = juicy_format::project_summary_text(
                std::path::Path::new(path),
                &project,
                &mixes,
            );
            Ok((
                json!({
                    "name": project.name,
                    "entry": project.entry,
                    "playlists": playlists,
                    "summary": summary,
                }),
                None,
            ))
        }
        other => Err(format!("method desconocido: {other}")),
    }
}

fn snapshot_value(state: &AppState) -> Result<Value, String> {
    serde_json::to_value(state.snapshot())
        .map_err(|e| format!("no se pudo serializar el estado: {e}"))
}

/// Tras una mutación, devuelve el snapshot para la respuesta y la línea de push
/// lista para difundir. Serializar aquí evita depender de que `StateSnapshot`
/// sea `Clone` y mantiene respuesta y push exactamente sobre el mismo estado.
fn changed(state: &AppState) -> Result<(Value, Option<String>), String> {
    let snapshot = snapshot_value(state)?;
    let push = json!({ "event": "state_changed", "state": snapshot });
    let mut line = serde_json::to_string(&push)
        .map_err(|e| format!("no se pudo serializar el evento: {e}"))?;
    line.push('\n');
    Ok((snapshot, Some(line)))
}

/// Control normalizado `[0, 1]`. El rango lo valida `AppState`, aquí solo se
/// exige que el JSON traiga un número (los literales JSON no pueden ser NaN).
fn parse_unit(params: &Value, key: &str) -> Result<f64, String> {
    params
        .get(key)
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("{key} requerido (0..=1)"))
}

fn parse_deck(params: &Value) -> Result<u8, String> {
    let deck = params
        .get("deck")
        .and_then(Value::as_u64)
        .ok_or_else(|| "deck requerido".to_string())?;
    if deck == 0 || deck > u64::from(u8::MAX) {
        return Err(format!("deck {deck} fuera de rango (1..=255)"));
    }
    Ok(deck as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_request_with_defaults() {
        let request: Request = serde_json::from_str(r#"{"method":"status"}"#).unwrap();
        assert_eq!(request.id, Value::Null);
        assert_eq!(request.params, json!({}));
    }

    #[test]
    fn rejects_unknown_method_without_touching_state() {
        let state = AppState::new();
        let (response, pending_push) = handle_request(
            &state,
            Request {
                id: json!("9"),
                method: "nope".into(),
                params: json!({}),
            },
        );
        assert!(pending_push.is_none());
        assert_eq!(response["id"], "9");
        assert_eq!(response["ok"], false);
        assert!(response["error"].as_str().unwrap().contains("desconocido"));
    }

    /// Petición -> (resultado, push) sin red; el push se comprueba como línea.
    fn call(state: &AppState, method: &str, params: Value) -> (Value, Option<String>) {
        handle_request(
            state,
            Request { id: json!("t"), method: method.to_string(), params },
        )
    }

    #[test]
    fn mixxx_methods_are_dispatched_and_serialized() {
        let state = AppState::with_decks(2);

        let (gain, push) = call(&state, "set_gain", json!({ "deck": 1, "value": 0.8 }));
        assert_eq!(gain["ok"], true);
        assert_eq!(gain["result"]["decks"][0]["gain"], 0.8);
        assert!(push.unwrap().contains("state_changed"));

        // Alias que envía la UI de mezcla.
        let (volume, _) = call(&state, "set_volume", json!({ "deck": 2, "volume": 0.6 }));
        assert_eq!(volume["ok"], true);
        assert_eq!(volume["result"]["decks"][1]["gain"], 0.6);

        let (eq, _) = call(
            &state,
            "set_eq",
            json!({ "deck": 2, "band": "high", "value": 0.3 }),
        );
        assert_eq!(eq["result"]["decks"][1]["eq"]["high"], 0.3);

        let (cross, _) = call(&state, "set_crossfader", json!({ "value": 0.25 }));
        assert_eq!(cross["result"]["crossfader"], 0.25);

        let (cued, _) = call(&state, "cue", json!({ "deck": 1 }));
        assert_eq!(cued["result"]["decks"][0]["position_frames"], 0);

        call(&state, "set_bpm", json!({ "deck": 1, "bpm": 130.0 })).0;
        let (synced, _) = call(&state, "sync", json!({ "deck": 2 }));
        assert_eq!(synced["result"]["decks"][1]["bpm"], 130.0);
        assert_eq!(synced["result"]["decks"][0]["id"], 1);
        assert_eq!(synced["result"]["decks"][1]["id"], 2);
    }

    #[test]
    fn mixxx_methods_reject_bad_params_without_mutating() {
        let state = AppState::with_decks(2);

        for (method, params) in [
            ("set_gain", json!({ "deck": 1, "value": 1.5 })),
            ("set_gain", json!({ "deck": 1 })),
            ("set_eq", json!({ "deck": 1, "band": "bass", "value": 0.5 })),
            ("set_eq", json!({ "deck": 1, "band": "low", "value": -0.1 })),
            ("set_crossfader", json!({ "value": 2.0 })),
            ("cue", json!({ "deck": 9 })),
        ] {
            let (response, push) = call(&state, method, params);
            assert_eq!(response["ok"], false, "{method} debería fallar");
            assert!(push.is_none(), "{method} no debe emitir push en error");
        }

        let (status, _) = call(&state, "status", json!({}));
        assert_eq!(status["result"]["decks"][0]["gain"], 1.0);
        assert_eq!(status["result"]["crossfader"], 0.5);
    }
}
