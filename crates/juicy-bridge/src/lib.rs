//! Puente TCP local de juicy-spicy.
//!
//! Protocolo (una línea JSON por mensaje, terminada en `\n`):
//!
//! - petición: `{"id":"1","method":"status","params":{}}`
//! - éxito:    `{"id":"1","ok":true,"result":<StateSnapshot>}`
//! - error:    `{"id":"1","ok":false,"error":"..."}`
//! - push:     `{"event":"state_changed","state":<StateSnapshot>}`
//!
//! Métodos: `status`, `load_track` (alias `library_load`), `play`, `pause`,
//! `set_bpm`, `set_gain` (alias `set_volume` de la UI), `set_eq`,
//! `set_crossfader`, `cue`, `sync`,
//! `hotcue`, `hotcue_clear`, `loop`, `loop_exit`, `reloop` (8 pads y loops
//! cuantizados al beat cuando `settings.quantize` está activo),
//! `set_effect`, `clear_effect` (unit 1→deck 1, 2→deck 2),
//! `record_start`, `record_stop` (WAV PCM16 del master, hilo propio),
//! `get_analysis` (BPM/energía de un archivo),
//! `youtube_import` (metadatos de playlist vía API oficial),
//! `project_open` (abre un manifiesto `.jsmx` y sus `.mix`),
//! `settings_get`, `settings_set` (`{key,value}` o los campos de la UI;
//! incluye los flags `quantize`/`autoplay`/`vinyl_mode`),
//! `library_scan` (carpeta local → pistas con metadatos y BPM estimado;
//! `limit` opcional, 200 por defecto, y 50 MiB máximos por archivo para
//! decodificar; los grandes se devuelven con `analysis: "skipped_large_file"`).
//! Los controles tipo Mixxx (`gain`, `eq`, `crossfader`, `cue`) y `settings`
//! viajan en cada snapshot con `#[serde(default)]`, por lo que snapshots
//! antiguos siguen siendo válidos al deserializarse. Cada deck expone además
//! `vu: [f32; 2]`: el RMS real por canal medido por el callback de CPAL sobre
//! las muestras de salida, nunca un valor derivado del BPM.
//! El transporte usa `std::net::TcpListener` y un hilo por conexión; no hay
//! dependencias de async runtime. El push lo emite un hilo de eventos único
//! que escribe en los sockets registrados y descarta los que ya murieron.
//!
//! `load_track`/`library_load` decodifican la ruta real (MP3, WAV, FLAC, OGG o
//! M4A) y cargan el clip en un backend CPAL por deck que vive durante todo el
//! `serve`. Los controles de deck actúan también sobre ese backend real.
//!
//! M4 añade la capa de datos (`juicy-db`) y los stems:
//! `db_import_folder`, `db_query`, `db_playlist_create`, `db_playlist_add`,
//! `db_track_update`, `db_list_folders`, `db_stats`, `stem_set` y `stems_get`.
//! M5 añade `db_import_mix` (playlist `.mix` local) y los stems semánticos
//! `voice`/`bass`/`instruments`/`percussion` con `gain`, `intensity` y `on`.
//! La base se abre lazy en el hilo de control con la ruta de `JUICY_DB_PATH`;
//! `stem_set` emite `stems_changed` a los demás clientes. Los stems y los
//! datos de biblioteca **no** se incluyen en `status` para que el snapshot no
//! crezca con una consulta SQLite en cada petición: se leen con los métodos
//! dedicados. El motor en vivo es `bands`; `demucs` queda como adaptador.

use juicy_audio::{
    has_output_device, AudioClip, CpalBackend, MasterRecorder, Stem, StemState, BAND_ENGINE,
};
use juicy_core::{
    recording_path, AppState, AudioBackend, AudioConfig, EffectKind, EffectState, EqBand, Settings,
    HOTCUE_COUNT,
};
use juicy_db::{Db, TrackChanges, TrackFilters};
use serde::Deserialize;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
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
/// Petición enviada al hilo de control junto con su canal de respuesta.
type ControlRequest = (Request, Sender<(Value, Option<String>)>);

/// Backends de audio reales, uno por deck. Los `Stream` de CPAL no son `Send`
/// en todas las plataformas: este gestor vive en el hilo de control del
/// `serve` y las conexiones le envían las peticiones por canal, sin moverlo.
pub type DeckBackends = Arc<Mutex<HashMap<u8, CpalBackend>>>;

/// Grabador del master compartido por todos los decks y todas las peticiones.
pub type SharedRecorder = Arc<MasterRecorder>;

/// Crea un gestor de backends vacío (lo usa el daemon y los tests).
// El `Arc` es intencional: la API del puente expone el mismo gestor por deck,
// pero los `Stream` de CPAL no son `Send`. Se mantiene en el hilo de control.
#[allow(clippy::arc_with_non_send_sync)]
pub fn new_backends() -> DeckBackends {
    Arc::new(Mutex::new(HashMap::new()))
}

thread_local! {
    /// Conexión SQLite del hilo de control (o del hilo de un test). Se reabre
    /// si `JUICY_DB_PATH` cambia entre peticiones, para que cada daemon use su
    /// propia base sin arrastrar la de otro proceso.
    static THREAD_DB: RefCell<Option<(PathBuf, Db)>> = const { RefCell::new(None) };
}

/// Ejecuta `action` sobre la base del hilo, abriéndola bajo demanda.
fn with_db<T>(action: impl FnOnce(&Db) -> Result<T, String>) -> Result<T, String> {
    THREAD_DB.with(|slot| {
        let mut guard = slot.borrow_mut();
        let path = juicy_db::db_path();
        if guard.as_ref().is_none_or(|(opened, _)| *opened != path) {
            let db = Db::open_at(&path)?;
            *guard = Some((path, db));
        }
        let (_, db) = guard.as_ref().expect("base recién abierta");
        action(db)
    })
}

/// Asegura que exista un backend para el deck, sin abrir dispositivo de audio.
/// Los controles de stems funcionan aunque todavía no se haya cargado una
/// pista (el banco vive en el backend, no en el stream).
fn ensure_backend(backends: &DeckBackends, deck: u8) -> Result<(), String> {
    let mut map = backends
        .lock()
        .map_err(|_| "el gestor de backends está envenenado".to_string())?;
    map.entry(deck).or_insert_with(CpalBackend::new);
    Ok(())
}

/// Fija un stem en el backend del deck indicado: `set_stem(deck, stem, gain, on)`.
/// Expuesto públicamente para que el daemon y las pruebas compartan la misma
/// ruta de control que el método TCP `stem_set`.
pub fn set_stem(
    backends: &DeckBackends,
    deck: u8,
    stem: Stem,
    gain: f32,
    on: bool,
) -> Result<Vec<StemState>, String> {
    let mut map = backends
        .lock()
        .map_err(|_| "el gestor de backends está envenenado".to_string())?;
    let backend = map.entry(deck).or_insert_with(CpalBackend::new);
    backend.set_stem(stem, gain, on);
    Ok(backend.stems())
}

/// Igual que [`set_stem`] con intensidad explícita (0..=1).
pub fn set_stem_with_intensity(
    backends: &DeckBackends,
    deck: u8,
    stem: Stem,
    gain: f32,
    intensity: f32,
    on: bool,
) -> Result<Vec<StemState>, String> {
    let mut map = backends
        .lock()
        .map_err(|_| "el gestor de backends está envenenado".to_string())?;
    let backend = map.entry(deck).or_insert_with(CpalBackend::new);
    backend.set_stem_with_intensity(stem, gain, intensity, on);
    Ok(backend.stems())
}

/// Estados de stems del deck en forma JSON.
fn stems_value(deck: u8, states: &[StemState]) -> Value {
    json!({
        "deck": deck,
        "engine": BAND_ENGINE,
        "stems": states.iter().map(|state| json!({
            "stem": state.stem.as_str(),
            "label": state.stem.band_label(),
            "gain": state.gain,
            "intensity": state.intensity,
            "on": state.on,
        })).collect::<Vec<_>>(),
    })
}

/// Enlaza `addr` y atiende conexiones hasta que el listener se cierra.
///
/// `addr` acepta lo que acepte `ToSocketAddrs` (`"127.0.0.1:8787"`, un
/// `SocketAddr`, etc.). Cada conexión se atiende en su propio hilo; todas las
/// peticiones se serializan en el hilo de control, que es el único que toca
/// los backends de audio.
pub fn serve<A: ToSocketAddrs>(addr: A, state: AppState) -> Result<(), String> {
    serve_with_backends(addr, state, new_backends())
}

/// Igual que [`serve`] pero con un gestor de backends ya creado, para que el
/// daemon pueda precargar el demo y compartir esos mismos streams con el
/// `dispatch` de las conexiones.
pub fn serve_with_backends<A: ToSocketAddrs>(
    addr: A,
    state: AppState,
    backends: DeckBackends,
) -> Result<(), String> {
    let listener = TcpListener::bind(addr)
        .map_err(|e| format!("no se pudo enlazar el puente TCP: {e}"))?;
    serve_listener_with_backends(listener, state, backends)
}

/// Igual que [`serve`] pero con el `TcpListener` ya enlazado.
///
/// Permite arrancar el daemon en un puerto efímero (`127.0.0.1:0`) sin carrera
/// entre «descubrir el puerto» y «enlazarlo», algo que usan los tests.
pub fn serve_listener(listener: TcpListener, state: AppState) -> Result<(), String> {
    serve_listener_with_backends(listener, state, new_backends())
}

/// Igual que [`serve_listener`] pero compartiendo el gestor de backends dado.
///
/// El hilo que llama a esta función se convierte en el hilo de control: los
/// streams CPAL se crean y se destruyen ahí, nunca se envían a otro hilo.
pub fn serve_listener_with_backends(
    listener: TcpListener,
    state: AppState,
    backends: DeckBackends,
) -> Result<(), String> {
    let clients: SharedClients = Arc::new(Mutex::new(HashMap::new()));
    let push_tx = spawn_event_thread(Arc::clone(&clients))?;
    let (control_tx, control_rx) = mpsc::channel::<ControlRequest>();
    // Un único grabador para toda la vida del daemon: `record_start` y
    // `record_stop` deben hablar con el mismo hilo y los mismos anillos.
    let recorder: SharedRecorder = Arc::new(MasterRecorder::new());

    // Aceptar conexiones en su propio hilo permite que el hilo de control se
    // quede atendiendo peticiones (y por tanto los backends) sin bloquearse.
    let clients_for_accept = Arc::clone(&clients);
    let push_for_accept = push_tx.clone();
    thread::Builder::new()
        .name("juicy-bridge-accept".to_string())
        .spawn(move || {
            let mut next_id = 0u64;
            for stream in listener.incoming() {
                match stream {
                    Ok(stream) => {
                        next_id = next_id.wrapping_add(1);
                        let client_id = next_id;
                        let clients = Arc::clone(&clients_for_accept);
                        let control_tx = control_tx.clone();
                        let push_tx = push_for_accept.clone();
                        if let Err(e) = thread::Builder::new()
                            .name(format!("juicy-bridge-conn-{client_id}"))
                            .spawn(move || {
                                handle_connection(client_id, stream, clients, control_tx, push_tx);
                            })
                        {
                            eprintln!("juicy-bridge: no se pudo lanzar la conexión {client_id}: {e}");
                        }
                    }
                    Err(e) => eprintln!("juicy-bridge: conexión rechazada: {e}"),
                }
            }
        })
        .map_err(|e| format!("no se pudo lanzar el hilo de aceptación: {e}"))?;

    // Único punto donde se ejecuta `dispatch`: aquí viven los streams reales.
    while let Ok((request, reply_tx)) = control_rx.recv() {
        let response = handle_request_with_recorder(&state, &backends, &recorder, request);
        let _ = reply_tx.send(response);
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
    clients: SharedClients,
    control_tx: Sender<ControlRequest>,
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
            Ok(request) => {
                // El hilo de control ejecuta `dispatch` con el gestor de
                // backends; esta conexión solo espera su respuesta.
                let (reply_tx, reply_rx) = mpsc::channel();
                if control_tx.send((request, reply_tx)).is_err() {
                    break;
                }
                match reply_rx.recv() {
                    Ok(result) => result,
                    Err(_) => break,
                }
            }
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
#[cfg(test)]
fn handle_request(
    state: &AppState,
    backends: &DeckBackends,
    request: Request,
) -> (Value, Option<String>) {
    // Las pruebas unitarias que no arrancan un daemon usan un grabador por
    // hilo; el daemon usa el suyo propio (ver `serve_listener_with_backends`).
    thread_local! {
        static TEST_RECORDER: SharedRecorder = Arc::new(MasterRecorder::new());
    }
    TEST_RECORDER.with(|recorder| {
        handle_request_with_recorder(state, backends, recorder, request)
    })
}

fn handle_request_with_recorder(
    state: &AppState,
    backends: &DeckBackends,
    recorder: &SharedRecorder,
    request: Request,
) -> (Value, Option<String>) {
    let Request { id, method, params } = request;
    // El VU es telemetría en vivo del callback de CPAL: se refleja en el
    // estado antes de despachar para que `status` y los pushes lo incluyan,
    // sin emitir eventos ni derivarlo del BPM.
    sync_vu(state, backends);
    match dispatch(state, backends, recorder, &method, &params) {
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
    backends: &DeckBackends,
    recorder: &SharedRecorder,
    method: &str,
    params: &Value,
) -> Result<(Value, Option<String>), String> {
    match method {
        "status" => Ok((snapshot_value(state)?, None)),
        "load_track" | "library_load" => {
            let deck = parse_deck(params)?;
            let path = params
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "path requerido".to_string())?;
            // Decodificar ANTES de tocar el estado: un archivo inexistente o
            // corrupto no debe dejar el deck como si estuviera sonando.
            let clip = AudioClip::from_path(path)
                .map_err(|e| format!("no se pudo cargar audio de {path}: {e}"))?;
            let config = AudioConfig::default();
            let started = load_clip_in_deck(backends, deck, clip, &config)?;
            state.set_track(deck, path.to_string())?;
            state.set_playing(deck, started)?;
            if started {
                state.set_audio_running(config.sample_rate);
            }
            changed(state)
        }
        "play" => {
            let deck = parse_deck(params)?;
            if let Some(result) = with_backend(backends, deck, AudioBackend::play) {
                result?;
                state.set_audio_running(AudioConfig::default().sample_rate);
            }
            state.set_playing(deck, true)?;
            changed(state)
        }
        "pause" => {
            let deck = parse_deck(params)?;
            if let Some(result) = with_backend(backends, deck, AudioBackend::pause) {
                result?;
                if !any_backend_playing(backends) {
                    state.set_audio_stopped();
                }
            }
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
            with_backend(backends, deck, |backend| backend.set_gain(value as f32));
            changed(state)
        }
        // Alias usado por la sección de mezcla de la UI (`volume` en vez de
        // `value`): el fader de canal es la misma ganancia normalizada.
        "set_volume" => {
            let deck = parse_deck(params)?;
            let value = parse_unit(params, "volume")?;
            state.set_gain(deck, value)?;
            with_backend(backends, deck, |backend| backend.set_gain(value as f32));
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
            with_backend(backends, deck, |backend| backend.cue());
            changed(state)
        }
        "sync" => {
            let deck = parse_deck(params)?;
            // `state.sync` valida que exista otro deck, copia su BPM y
            // devuelve la fase destino (cuantizada si procede).
            let state_position = state.sync(deck)?;
            let other = state
                .snapshot()
                .decks
                .into_iter()
                .find(|other| other.id != deck)
                .map(|other| other.id);
            let config_rate = state.sample_rate();
            let device_rate = with_backend(backends, deck, |b| b.sample_rate())
                .unwrap_or(config_rate);
            // El cursor real se lee del otro backend y se convierte a cuadros
            // del sample_rate de configuración antes de cuantizarlo.
            let other_frames = other
                .and_then(|id| with_backend(backends, id, |b| b.cursor()))
                .map(|cursor| (cursor as f64 * f64::from(config_rate) / f64::from(device_rate)).round() as u64)
                .unwrap_or(state_position);
            let aligned = if state.settings().quantize {
                let bpm = state.snapshot().decks.iter().find(|d| d.id == deck).unwrap().bpm;
                AppState::quantize_frames(other_frames, bpm, config_rate)
            } else {
                other_frames
            };
            state.set_position_frames(deck, aligned)?;
            let device_frames =
                (aligned as f64 * f64::from(device_rate) / f64::from(config_rate)).round() as usize;
            with_backend(backends, deck, move |b| b.set_cursor(device_frames));
            changed(state)
        }
        "set_position" => {
            let deck = parse_deck(params)?;
            let frames = params
                .get("frames")
                .and_then(Value::as_u64)
                .ok_or_else(|| "frames requerido".to_string())?;
            state.set_position_frames(deck, frames)?;
            let device_frames = to_device_frames(frames, state, backends, deck);
            with_backend(backends, deck, move |b| b.set_cursor(device_frames));
            changed(state)
        }
        "hotcue" => {
            let deck = parse_deck(params)?;
            let n = parse_hotcue(params)?;
            // Guarda o salta; el cursor real del backend sigue al del estado.
            let position = state.hotcue(deck, n)?;
            let frames = to_device_frames(position, state, backends, deck);
            with_backend(backends, deck, move |b| b.set_cursor(frames));
            changed(state)
        }
        "hotcue_clear" => {
            let deck = parse_deck(params)?;
            let n = parse_hotcue(params)?;
            state.hotcue_clear(deck, n)?;
            changed(state)
        }
        "loop" => {
            let deck = parse_deck(params)?;
            let beats = params
                .get("beats")
                .and_then(Value::as_u64)
                .ok_or_else(|| "beats requerido (1|2|4|8)".to_string())?;
            let loop_state = state.set_loop(deck, beats)?;
            let start = to_device_frames(loop_state.start, state, backends, deck);
            let end = to_device_frames(loop_state.end, state, backends, deck);
            with_backend(backends, deck, move |b| {
                b.set_loop(start, end);
                b.set_cursor(start);
            });
            changed(state)
        }
        "loop_exit" => {
            let deck = parse_deck(params)?;
            state.loop_exit(deck)?;
            with_backend(backends, deck, |b| b.clear_loop());
            changed(state)
        }
        "reloop" => {
            let deck = parse_deck(params)?;
            let start = state.reloop(deck)?;
            let frames = to_device_frames(start, state, backends, deck);
            // El rango del loop ya está activo en el backend desde `loop`.
            with_backend(backends, deck, move |b| b.set_cursor(frames));
            changed(state)
        }
        "set_effect" => {
            let unit = parse_fx_unit(params)?;
            let effect = parse_effect(params)?;
            let on = params
                .get("on")
                .and_then(Value::as_bool)
                .ok_or_else(|| "on requerido (booleano)".to_string())?;
            let value = params.get("value").and_then(Value::as_f64);
            let mode = params.get("mode").and_then(Value::as_str);
            let applied = state.set_effect(unit, effect, on, value, mode)?;
            apply_effect_to_backend(backends, unit, applied);
            changed(state)
        }
        "clear_effect" => {
            let unit = parse_fx_unit(params)?;
            state.clear_effect(unit)?;
            apply_effect_to_backend(backends, unit, EffectState::default());
            changed(state)
        }
        "record_start" => {
            if recorder.is_active() {
                return Err("ya hay una grabación activa".to_string());
            }
            let decks: Vec<u8> = backends
                .lock()
                .map_err(|_| "el gestor de backends está envenenado".to_string())?
                .keys()
                .copied()
                .collect();
            let rate = decks
                .first()
                .and_then(|deck| with_backend(backends, *deck, |b| b.sample_rate()))
                .unwrap_or_else(|| state.sample_rate());
            let path = recorder.start(&recording_path(), rate, &decks)?;
            // El callback ya mezcla en los anillos; adjuntar el grabador
            // solo cambia atómicos y reconstruye el stream si estaba abierto.
            for (slot, deck) in decks.iter().enumerate().take(juicy_audio::MAX_SLOTS) {
                if let Some(result) = with_backend(backends, *deck, |b| {
                    b.attach_recorder(Arc::clone(recorder), slot)
                }) {
                    result?;
                }
            }
            state.set_recording(true, Some(path.to_string_lossy().into_owned()));
            changed(state)
        }
        "record_stop" => {
            // stop_session acota el drenaje, así que puede cerrarse antes de
            // desconectar los callbacks; luego se liberan los backends.
            let path = recorder.stop()?;
            // Ojo: el guard de `lock()` en la cabecera de un `for` vive todo
            // el bucle; hay que soltarlo antes de volver a entrar en with_backend.
            let decks: Vec<u8> = backends
                .lock()
                .map_err(|_| "el gestor de backends está envenenado".to_string())?
                .keys()
                .copied()
                .collect();
            for deck in decks {
                if let Some(result) = with_backend(backends, deck, |b| b.detach_recorder()) {
                    result?;
                }
            }
            state.set_recording(false, Some(path.to_string_lossy().into_owned()));
            changed(state)
        }
        "get_analysis" => {
            let path = params
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "path requerido".to_string())?;
            if path.trim().is_empty() {
                return Err("path no puede estar vacío".to_string());
            }
            let file = Path::new(path);
            if !file.is_file() {
                return Err(format!("archivo no encontrado: {path}"));
            }
            let result = if file
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"))
            {
                let analysis = juicy_library::AudioAnalysis::from_wav(file)
                    .map_err(|error| format!("no se pudo analizar {path}: {error}"))?;
                json!({
                    "path": path,
                    "estimated_bpm": analysis.estimated_bpm,
                    "energy": analysis.energy,
                    "key": analysis.key,
                    "analysis": juicy_library::ANALYSIS_OK,
                    "waveform": analysis.waveform,
                    "waveform_source": "analysis",
                })
            } else if AudioClip::is_supported(file) {
                // Igual que `library_scan`: etiquetas sí, BPM sin decodificador.
                // Sin decodificación no hay forma de onda: se informa null.
                json!({
                    "path": path,
                    "estimated_bpm": Value::Null,
                    "energy": 0.0,
                    "key": juicy_library::read_extra_metadata(file).key,
                    "analysis": juicy_library::ANALYSIS_METADATA_ONLY,
                    "waveform": Value::Null,
                    "waveform_source": "metadata",
                })
            } else {
                return Err(format!("formato no soportado: {path}"));
            };
            Ok((result, None))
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
        "settings_get" => {
            let settings = serde_json::to_value(state.settings())
                .map_err(|e| format!("no se pudo serializar la configuración: {e}"))?;
            Ok((settings, None))
        }
        "settings_set" => {
            let mut settings = state.settings();
            if let Some(key) = params.get("key").and_then(Value::as_str) {
                let value = params
                    .get("value")
                    .ok_or_else(|| "value requerido junto a key".to_string())?;
                apply_setting(&mut settings, key, value)?;
            } else {
                // Compatibilidad con la UI: envía todos los campos a la vez.
                let mut applied = false;
                for key in SETTING_INPUT_KEYS {
                    if let Some(value) = params.get(*key) {
                        apply_setting(&mut settings, key, value)?;
                        applied = true;
                    }
                }
                if !applied {
                    return Err(format!(
                        "key/value o alguno de {} requerido",
                        SETTING_KEYS.join(", ")
                    ));
                }
            }
            // Solo se refleja en memoria si se pudo persistir en disco.
            settings.save()?;
            state.set_settings(settings.clone())?;
            let result = serde_json::to_value(&settings)
                .map_err(|e| format!("no se pudo serializar la configuración: {e}"))?;
            changed_with_result(state, result)
        }
        "library_scan" => {
            let path = params
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "path requerido (carpeta a escanear)".to_string())?;
            if path.trim().is_empty() {
                return Err("path no puede estar vacío".to_string());
            }
            let limit = match params.get("limit") {
                None => juicy_library::DEFAULT_SCAN_LIMIT,
                Some(value) => {
                    let raw = value
                        .as_u64()
                        .filter(|raw| *raw <= usize::MAX as u64)
                        .ok_or_else(|| "limit debe ser un entero positivo".to_string())?;
                    let limit = raw as usize;
                    if limit == 0 {
                        return Err("limit debe ser al menos 1".to_string());
                    }
                    limit
                }
            };
            let options = juicy_library::ScanOptions {
                limit,
                ..juicy_library::ScanOptions::default()
            };
            let tracks = juicy_library::scan_directory_with_options(path, options)?;
            let result = serde_json::to_value(tracks)
                .map_err(|e| format!("no se pudieron serializar las pistas: {e}"))?;
            Ok((result, None))
        }
        // ---- M4: capa de datos relacional/semántica -----------------------
        "db_import_folder" => {
            let path = params
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "path requerido (carpeta a importar)".to_string())?;
            if path.trim().is_empty() {
                return Err("path no puede estar vacío".to_string());
            }
            let summary = with_db(|db| db.import_folder(path))?;
            let result = serde_json::to_value(summary)
                .map_err(|e| format!("no se pudo serializar la importación: {e}"))?;
            db_changed_result(result)
        }
        "db_import_mix" => {
            let path = params
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "path requerido (archivo .mix)".to_string())?;
            if path.trim().is_empty() {
                return Err("path no puede estar vacío".to_string());
            }
            // `load_mix` valida formato/versión; la base se abre en el hilo
            // de control y el cambio se notifica a los demás clientes.
            let summary = with_db(|db| db.import_mix(path))?;
            let result = serde_json::to_value(summary)
                .map_err(|e| format!("no se pudo serializar la importación: {e}"))?;
            db_changed_result(result)
        }
        "db_query" => {
            let raw = params.get("filters").cloned().unwrap_or_else(|| json!({}));
            if !raw.is_object() {
                return Err("filters debe ser un objeto".to_string());
            }
            let filters: TrackFilters = serde_json::from_value(raw)
                .map_err(|e| format!("filters inválidos: {e}"))?;
            if filters.limit.is_some_and(|limit| limit < 1) {
                return Err("limit debe ser al menos 1".to_string());
            }
            if filters.offset.is_some_and(|offset| offset < 0) {
                return Err("offset no puede ser negativo".to_string());
            }
            let tracks = with_db(|db| db.query_tracks(filters))?;
            let result = serde_json::to_value(tracks)
                .map_err(|e| format!("no se pudieron serializar las pistas: {e}"))?;
            Ok((result, None))
        }
        "db_playlist_create" => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| "name requerido".to_string())?;
            let source_url = parse_optional_str_field(params, "source_url")?;
            let playlist_id = parse_optional_str_field(params, "playlist_id")?;
            let playlist = with_db(|db| {
                db.create_playlist(name, source_url.as_deref(), playlist_id.as_deref())
            })?;
            let result = serde_json::to_value(playlist)
                .map_err(|e| format!("no se pudo serializar la playlist: {e}"))?;
            db_changed_result(result)
        }
        "db_playlist_add" => {
            let playlist = params
                .get("playlist")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| params.get("playlist").and_then(Value::as_u64).map(|id| id.to_string()))
                .ok_or_else(|| "playlist requerido (id o nombre)".to_string())?;
            let track_path = params
                .get("track_path")
                .and_then(Value::as_str)
                .ok_or_else(|| "track_path requerido".to_string())?;
            let position = match params.get("position") {
                None | Some(Value::Null) => None,
                Some(value) => Some(
                    value
                        .as_i64()
                        .filter(|position| *position >= 1)
                        .ok_or_else(|| "position debe ser un entero >= 1".to_string())?,
                ),
            };
            with_db(|db| db.add_track_to_playlist(&playlist, track_path, position))?;
            db_changed_result(json!({ "playlist": playlist, "track_path": track_path, "position": position }))
        }
        "db_track_update" => {
            let path = params
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "path requerido".to_string())?;
            let raw = params
                .get("changes")
                .filter(|value| value.is_object())
                .ok_or_else(|| "changes debe ser un objeto".to_string())?;
            let changes: TrackChanges = serde_json::from_value(raw.clone())
                .map_err(|e| format!("changes inválidos: {e}"))?;
            let track = with_db(|db| db.update_track(path, changes))?;
            let result = serde_json::to_value(track)
                .map_err(|e| format!("no se pudo serializar la pista: {e}"))?;
            db_changed_result(result)
        }
        "db_list_folders" => {
            let folders = with_db(|db| db.list_folders())?;
            let result = serde_json::to_value(folders)
                .map_err(|e| format!("no se pudieron serializar las carpetas: {e}"))?;
            Ok((result, None))
        }
        "db_stats" => {
            let stats = with_db(|db| db.stats())?;
            let result = serde_json::to_value(stats)
                .map_err(|e| format!("no se pudieron serializar las estadísticas: {e}"))?;
            Ok((result, None))
        }
        // ---- M4: stems en tiempo real ------------------------------------
        "stem_set" => {
            let deck = parse_deck(params)?;
            let raw_stem = params
                .get("stem")
                .and_then(Value::as_str)
                .ok_or_else(|| "stem requerido (voice|bass|instruments|percussion)".to_string())?;
            let stem = Stem::parse(raw_stem)?;
            let gain = params
                .get("gain")
                .and_then(Value::as_f64)
                .ok_or_else(|| "gain requerido".to_string())?;
            // `intensity` es opcional y se limita a [0, 1] en el backend.
            let intensity = match params.get("intensity") {
                None | Some(Value::Null) => 1.0,
                Some(value) => value
                    .as_f64()
                    .filter(|value| (0.0..=1.0).contains(value))
                    .ok_or_else(|| "intensity debe ser un número en 0..=1".to_string())?,
            };
            let on = params
                .get("on")
                .and_then(Value::as_bool)
                .ok_or_else(|| "on requerido (booleano)".to_string())?;
            let states = set_stem_with_intensity(
                backends,
                deck,
                stem,
                gain as f32,
                intensity as f32,
                on,
            )?;
            let result = stems_value(deck, &states);
            let push = json!({
                "event": "stems_changed",
                "deck": deck,
                "stems": result["stems"],
            });
            let mut line = serde_json::to_string(&push)
                .map_err(|e| format!("no se pudo serializar el evento: {e}"))?;
            line.push('\n');
            Ok((result, Some(line)))
        }
        "stems_get" => {
            let deck = parse_deck(params)?;
            ensure_backend(backends, deck)?;
            let states = with_backend(backends, deck, |backend| backend.stems())
                .ok_or_else(|| format!("backend del deck {deck} no disponible"))?;
            Ok((stems_value(deck, &states), None))
        }
        other => Err(format!("method desconocido: {other}")),
    }
}

/// Ejecuta `action` sobre el backend real del deck, si existe. Los backends se
/// crean bajo demanda al cargar una pista; un deck sin pista no tiene backend.
fn with_backend<F, R>(backends: &DeckBackends, deck: u8, action: F) -> Option<R>
where
    F: FnOnce(&mut CpalBackend) -> R,
{
    let mut map = backends.lock().ok()?;
    let backend = map.get_mut(&deck)?;
    Some(action(backend))
}

/// `true` si algún backend está reproduciendo audio real.
fn any_backend_playing(backends: &DeckBackends) -> bool {
    backends
        .lock()
        .map(|map| map.values().any(|backend| backend.is_playing()))
        .unwrap_or(false)
}

/// Abre (si hace falta), carga y arranca el backend del deck. Devuelve `true`
/// solo cuando hay salida real en marcha; en un equipo sin dispositivo CPAL el
/// clip queda cargado y listo, pero la función devuelve `false` para que el
/// estado no finja que suena.
fn load_clip_in_deck(
    backends: &DeckBackends,
    deck: u8,
    clip: AudioClip,
    config: &AudioConfig,
) -> Result<bool, String> {
    let mut map = backends
        .lock()
        .map_err(|_| "el gestor de backends está envenenado".to_string())?;
    let mut backend = map.remove(&deck).unwrap_or_else(CpalBackend::new);
    let has_device = has_output_device();

    let result = (|| -> Result<bool, String> {
        if has_device && !backend.is_open() {
            AudioBackend::open(&mut backend, config)?;
        }
        // `load` reconstruye el stream si ya existía: al cambiar de pista se
        // descarta el clip anterior sin detener los demás decks.
        backend.load(clip)?;
        if has_device {
            AudioBackend::play(&mut backend)?;
            Ok(true)
        } else {
            eprintln!(
                "juicy-bridge: sin dispositivo de salida; el deck {deck} carga la pista pero no suena"
            );
            let _ = AudioBackend::pause(&mut backend);
            Ok(false)
        }
    })();

    if result.is_err() {
        let _ = AudioBackend::pause(&mut backend);
    }
    // Se reinserta incluso en error: el backend parado conserva el clip y la
    // ganancia para no perder el estado del deck entre peticiones.
    map.insert(deck, backend);
    result
}

/// Copia al snapshot el nivel RMS real y el cursor del backend de cada deck.
/// Se ejecuta al inicio de cada petición: el VU lo mide el callback de CPAL
/// sobre las muestras de salida y nunca se calcula a partir del BPM; la
/// posición viene del cursor real del dispositivo, que es la fuente de verdad.
/// Solo emite `DeckPositionChanged` cuando la posición cambió de verdad.
fn sync_vu(state: &AppState, backends: &DeckBackends) {
    let levels: Vec<(u8, [f32; 2], u64)> = backends
        .lock()
        .map(|map| {
            map.iter()
                .map(|(deck, backend)| (*deck, backend.rms(), backend.cursor() as u64))
                .collect()
        })
        .unwrap_or_default();
    if levels.is_empty() {
        return;
    }
    let current = state.snapshot();
    for (deck, vu, cursor) in levels {
        state.set_vu(deck, vu);
        let known = current
            .decks
            .iter()
            .find(|item| item.id == deck)
            .map(|item| item.position_frames);
        if known != Some(cursor) {
            // El error solo puede venir de un deck inexistente en el estado.
            let _ = state.set_position_frames(deck, cursor);
        }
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
    changed_with_result(state, snapshot)
}

/// Igual que [`changed`] pero con un resultado distinto del snapshot (por
/// ejemplo la configuración devuelta por `settings_set`). El push sigue
/// llevando el snapshot completo.
fn changed_with_result(state: &AppState, result: Value) -> Result<(Value, Option<String>), String> {
    let push = json!({ "event": "state_changed", "state": snapshot_value(state)? });
    let mut line = serde_json::to_string(&push)
        .map_err(|e| format!("no se pudo serializar el evento: {e}"))?;
    line.push('\n');
    Ok((result, Some(line)))
}

/// Push ligero cuando cambia la base de datos (la UI recarga su consulta).
fn db_changed_result(result: Value) -> Result<(Value, Option<String>), String> {
    let mut line = serde_json::to_string(&json!({ "event": "db_changed" }))
        .map_err(|e| format!("no se pudo serializar el evento: {e}"))?;
    line.push('\n');
    Ok((result, Some(line)))
}

/// Claves aceptadas por `settings_set` (en forma `key/value` o a la vez).
const SETTING_KEYS: &[&str] = &[
    "bridge_host",
    "bridge_port",
    "audio_latency_ms",
    "theme_seed",
    "last_project",
    "quantize",
    "autoplay",
    "vinyl_mode",
];

/// Alias de la UI admitidos cuando `settings_set` envía todos los campos.
const SETTING_INPUT_KEYS: &[&str] = &[
    "bridge_host",
    "host",
    "bridge_port",
    "port",
    "audio_latency_ms",
    "latency_ms",
    "latency",
    "theme_seed",
    "last_project",
    "quantize",
    "autoplay",
    "vinyl_mode",
];

/// Aplica un campo de configuración, aceptando los alias que usa la UI.
fn apply_setting(settings: &mut Settings, key: &str, value: &Value) -> Result<(), String> {
    match key {
        "bridge_host" | "host" => {
            settings.bridge_host = parse_string(value, "bridge_host")?;
        }
        "bridge_port" | "port" => {
            let port = value
                .as_u64()
                .filter(|port| *port <= u64::from(u16::MAX))
                .ok_or_else(|| "bridge_port debe ser un entero entre 1 y 65535".to_string())?;
            settings.bridge_port = port as u16;
        }
        "audio_latency_ms" | "latency_ms" | "latency" => {
            let latency = value
                .as_u64()
                .filter(|latency| *latency <= u64::from(u32::MAX))
                .ok_or_else(|| "audio_latency_ms debe ser un entero".to_string())?;
            settings.audio_latency_ms = latency as u32;
        }
        "theme_seed" => {
            settings.theme_seed = parse_optional_string(value, "theme_seed")?;
        }
        "last_project" => {
            settings.last_project = parse_optional_string(value, "last_project")?;
        }
        "quantize" => {
            settings.quantize = parse_bool(value, "quantize")?;
        }
        "autoplay" => {
            settings.autoplay = parse_bool(value, "autoplay")?;
        }
        "vinyl_mode" => {
            settings.vinyl_mode = parse_bool(value, "vinyl_mode")?;
        }
        other => {
            return Err(format!(
                "configuración desconocida: {other} ({} )",
                SETTING_KEYS.join(", ")
            ));
        }
    }
    Ok(())
}

fn parse_string(value: &Value, name: &str) -> Result<String, String> {
    value
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| format!("{name} debe ser una cadena"))
}

fn parse_optional_string(value: &Value, name: &str) -> Result<Option<String>, String> {
    if value.is_null() {
        Ok(None)
    } else {
        parse_string(value, name).map(Some)
    }
}

/// Campo de texto opcional: ausente o `null` ⇒ `None`; otro tipo ⇒ error.
fn parse_optional_str_field(params: &Value, key: &str) -> Result<Option<String>, String> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(format!("{key} debe ser una cadena o null")),
    }
}

fn parse_bool(value: &Value, name: &str) -> Result<bool, String> {
    value
        .as_bool()
        .ok_or_else(|| format!("{name} debe ser un booleano"))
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

fn parse_hotcue(params: &Value) -> Result<u8, String> {
    let raw = params
        .get("n")
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("n requerido (1..={HOTCUE_COUNT})"))?;
    if raw == 0 || raw > HOTCUE_COUNT as u64 {
        return Err(format!("n {raw} fuera de rango (1..={HOTCUE_COUNT})"));
    }
    Ok(raw as u8)
}

fn parse_fx_unit(params: &Value) -> Result<u8, String> {
    let raw = params
        .get("unit")
        .and_then(Value::as_u64)
        .ok_or_else(|| "unit requerido (1|2)".to_string())?;
    if !(1..=2).contains(&raw) {
        return Err(format!("unit {raw} fuera de rango (1|2)"));
    }
    Ok(raw as u8)
}

fn parse_effect(params: &Value) -> Result<Option<EffectKind>, String> {
    match params.get("effect") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(name)) => EffectKind::parse(name).map(Some),
        Some(_) => Err("effect debe ser una cadena o null".to_string()),
    }
}

/// Convierte cuadros del sample_rate de configuración al del dispositivo.
fn to_device_frames(frames: u64, state: &AppState, backends: &DeckBackends, deck: u8) -> usize {
    let config_rate = state.sample_rate();
    let device_rate = with_backend(backends, deck, |b| b.sample_rate()).unwrap_or(config_rate);
    (frames as f64 * f64::from(device_rate) / f64::from(config_rate)).round() as usize
}

/// Aplica la unidad FX a su deck. `filter` activa el one-pole real; el resto
/// son estado + atenuación simple (alcance documentado en `juicy-audio`).
fn apply_effect_to_backend(backends: &DeckBackends, unit: u8, effect: EffectState) {
    let intensity = effect.value.unwrap_or(0.5).clamp(0.0, 1.0);
    with_backend(backends, unit, |backend| {
        if effect.on && effect.effect == Some(EffectKind::Filter) {
            backend.set_filter(Some(effect.mode), intensity);
        } else {
            backend.set_filter(None, 0.0);
        }
        let floor = match effect.effect {
            Some(EffectKind::Echo) if effect.on => 0.75,
            Some(EffectKind::Reverb) if effect.on => 0.50,
            Some(EffectKind::Flanger) if effect.on => 0.60,
            _ => 1.0,
        };
        backend.set_attenuation(1.0 - intensity * (1.0 - floor));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn parses_request_with_defaults() {
        let request: Request = serde_json::from_str(r#"{"method":"status"}"#).unwrap();
        assert_eq!(request.id, Value::Null);
        assert_eq!(request.params, json!({}));
    }

    #[test]
    fn rejects_unknown_method_without_touching_state() {
        let state = AppState::new();
        let backends = new_backends();
        let (response, pending_push) = handle_request(
            &state,
            &backends,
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
        let backends = new_backends();
        call_with_backends(state, &backends, method, params)
    }

    /// Igual que `call` pero devuelve solo la respuesta (para aserciones JSON).
    fn call_value(state: &AppState, method: &str, params: Value) -> Value {
        call(state, method, params).0
    }

    fn call_with_backends(
        state: &AppState,
        backends: &DeckBackends,
        method: &str,
        params: Value,
    ) -> (Value, Option<String>) {
        handle_request(
            state,
            backends,
            Request { id: json!("t"), method: method.to_string(), params },
        )
    }

    fn demo_path() -> String {
        format!("{}/../../assets/audio/demo.wav", env!("CARGO_MANIFEST_DIR"))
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

        let (bpm, _) = call(&state, "set_bpm", json!({ "deck": 1, "bpm": 130.0 }));
        assert_eq!(bpm["ok"], true);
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

    /// `library_load` decodifica el WAV real y lo deja dentro del backend del
    /// deck, no solo en el snapshot del estado.
    #[test]
    fn library_load_decodes_and_loads_the_real_backend() {
        let state = AppState::with_decks(2);
        let backends = new_backends();
        let path = demo_path();
        let (response, push) = call_with_backends(
            &state,
            &backends,
            "library_load",
            json!({ "deck": 1, "path": path }),
        );
        assert_eq!(response["ok"], true, "{}", response["error"]);
        assert_eq!(response["result"]["decks"][0]["track"], path);
        assert!(push.unwrap().contains("state_changed"));

        let map = backends.lock().unwrap();
        let backend = map.get(&1).expect("backend del deck 1 creado");
        let clip = backend.clip().expect("clip real cargado en el backend");
        assert_eq!(clip.sample_rate, 44_100);
        assert_eq!(clip.channels, 2);
        assert_eq!(clip.frames(), 44_100 * 6);
        // Sin dispositivo CPAL el clip sigue cargado, pero el estado no miente.
        assert_eq!(
            response["result"]["decks"][0]["playing"],
            has_output_device()
        );
    }

    #[test]
    fn load_track_failure_does_not_claim_audio_is_playing() {
        let state = AppState::with_decks(2);
        let backends = new_backends();
        let (response, push) = call_with_backends(
            &state,
            &backends,
            "load_track",
            json!({ "deck": 2, "path": "/tmp/juicy-bridge-archivo-inexistente.mp3" }),
        );
        assert_eq!(response["ok"], false);
        assert!(response["error"].as_str().unwrap().contains("no se pudo cargar audio"));
        assert!(push.is_none(), "un error no debe emitir push");

        let (status, _) = call_with_backends(&state, &backends, "status", json!({}));
        assert_eq!(status["result"]["decks"][1]["track"], Value::Null);
        assert_eq!(status["result"]["decks"][1]["playing"], false);
        assert!(backends.lock().unwrap().get(&2).is_none());
    }

    #[test]
    fn controls_reach_the_real_backend() {
        let state = AppState::with_decks(2);
        let backends = new_backends();
        let path = demo_path();
        let (loaded, _) = call_with_backends(
            &state,
            &backends,
            "library_load",
            json!({ "deck": 1, "path": path }),
        );
        assert_eq!(loaded["ok"], true, "{}", loaded["error"]);

        call_with_backends(&state, &backends, "set_gain", json!({ "deck": 1, "value": 0.25 }));
        call_with_backends(&state, &backends, "cue", json!({ "deck": 1 }));
        {
            let map = backends.lock().unwrap();
            let backend = map.get(&1).unwrap();
            assert_eq!(backend.gain(), 0.25);
            // Con dispositivo real el callback avanza el cursor apenas se
            // hace `cue`; comprobamos que volvió al inicio del clip.
            assert!(
                backend.cursor() < 44_100,
                "cue debe reiniciar el cursor cerca de 0: {}",
                backend.cursor()
            );
        }

        // El alias de la UI mueve el mismo fader del backend real.
        call_with_backends(&state, &backends, "set_volume", json!({ "deck": 1, "volume": 0.75 }));
        assert_eq!(backends.lock().unwrap().get(&1).unwrap().gain(), 0.75);

        if has_output_device() {
            call_with_backends(&state, &backends, "pause", json!({ "deck": 1 }));
            assert!(!backends.lock().unwrap().get(&1).unwrap().is_playing());
            call_with_backends(&state, &backends, "play", json!({ "deck": 1 }));
            assert!(backends.lock().unwrap().get(&1).unwrap().is_playing());
        }
    }

    #[test]
    fn hotcue_loop_and_reloop_are_dispatched() {
        let state = AppState::with_decks(2);
        let mut settings = Settings::default();
        settings.quantize = false;
        state.set_settings(settings).unwrap();
        state.set_bpm(1, 120.0).unwrap();
        state.set_position_frames(1, 500).unwrap();

        let saved = call_value(&state, "hotcue", json!({ "deck": 1, "n": 2 }));
        assert_eq!(saved["ok"], true, "{}", saved["error"]);
        assert_eq!(saved["result"]["decks"][0]["hotcues"][1], 500);
        state.set_position_frames(1, 999).unwrap();
        let jumped = call_value(&state, "hotcue", json!({ "deck": 1, "n": 2 }));
        assert_eq!(jumped["result"]["decks"][0]["position_frames"], 500);

        let cleared = call_value(&state, "hotcue_clear", json!({ "deck": 1, "n": 2 }));
        assert_eq!(cleared["result"]["decks"][0]["hotcues"][1], Value::Null);

        let looped = call_value(&state, "loop", json!({ "deck": 1, "beats": 4 }));
        assert_eq!(looped["ok"], true, "{}", looped["error"]);
        assert_eq!(looped["result"]["decks"][0]["loop"]["start"], 500);
        assert_eq!(looped["result"]["decks"][0]["loop"]["end"], 500 + 22_050 * 4);
        state.set_position_frames(1, 8_000).unwrap();
        let relooped = call_value(&state, "reloop", json!({ "deck": 1 }));
        assert_eq!(relooped["result"]["decks"][0]["position_frames"], 500);
        let exited = call_value(&state, "loop_exit", json!({ "deck": 1 }));
        assert_eq!(exited["result"]["decks"][0]["loop"], Value::Null);

        for (method, params) in [
            ("hotcue", json!({ "deck": 1, "n": 9 })),
            ("hotcue_clear", json!({ "deck": 1, "n": 0 })),
            ("loop", json!({ "deck": 1, "beats": 3 })),
            ("reloop", json!({ "deck": 1 })),
        ] {
            let bad = call_value(&state, method, params);
            assert_eq!(bad["ok"], false, "{method} aceptó parámetros inválidos");
            assert!(bad["error"].is_string());
        }
    }

    #[test]
    fn effects_are_dispatched_with_their_state() {
        let state = AppState::with_decks(2);
        let set = call_value(
            &state,
            "set_effect",
            json!({ "unit": 1, "effect": "filter", "on": true, "value": 0.4, "mode": "hp" }),
        );
        assert_eq!(set["ok"], true, "{}", set["error"]);
        assert_eq!(set["result"]["effects"][0]["effect"], "filter");
        assert_eq!(set["result"]["effects"][0]["on"], true);
        assert_eq!(set["result"]["effects"][0]["value"], 0.4);
        assert_eq!(set["result"]["effects"][0]["mode"], "hp");
        assert_eq!(set["result"]["effects"][1]["effect"], Value::Null);

        let cleared = call_value(&state, "clear_effect", json!({ "unit": 1 }));
        assert_eq!(cleared["result"]["effects"][0]["on"], false);
        for (method, params) in [
            ("set_effect", json!({ "unit": 3, "effect": null, "on": false })),
            ("set_effect", json!({ "unit": 1, "effect": "bass", "on": false })),
            ("set_effect", json!({ "unit": 1, "effect": null })),
            ("clear_effect", json!({ "unit": 0 })),
        ] {
            let bad = call_value(&state, method, params);
            assert_eq!(bad["ok"], false, "{method} aceptó parámetros inválidos");
        }
    }

    #[test]
    fn get_analysis_returns_bpm_and_energy() {
        let state = AppState::new();
        let response = call_value(&state, "get_analysis", json!({ "path": demo_path() }));
        assert_eq!(response["ok"], true, "{}", response["error"]);
        assert_eq!(response["result"]["analysis"], "ok");
        assert!(response["result"]["estimated_bpm"].is_number());
        assert!(response["result"]["energy"].as_f64().unwrap() > 0.0);
        assert!(
            response["result"].get("key").is_some(),
            "get_analysis debe incluir el campo key: {response}"
        );

        let missing = call_value(
            &state,
            "get_analysis",
            json!({ "path": "/tmp/juicy-bridge-archivo-inexistente.wav" }),
        );
        assert_eq!(missing["ok"], false);
        assert!(missing["error"].as_str().unwrap().contains("no encontrado"));
    }

    /// Contrato F2/F3: waveform de 64 picos para WAV, null para formatos que
    /// solo aportan metadatos (sin decodificar).
    #[test]
    fn get_analysis_exposes_waveform_for_wav_and_null_for_metadata_only() {
        let state = AppState::new();
        let response = call_value(&state, "get_analysis", json!({ "path": demo_path() }));
        assert_eq!(response["ok"], true, "{}", response["error"]);
        assert_eq!(response["result"]["analysis"], "ok");

        let waveform = response["result"]["waveform"]
            .as_array()
            .expect("get_analysis debe devolver un array waveform para WAV");
        assert_eq!(waveform.len(), 64);
        assert!(
            waveform.iter().all(|value| value
                .as_f64()
                .is_some_and(|value| (0.0..=1.0).contains(&value))),
            "waveform fuera de rango: {waveform:?}"
        );
        assert!(waveform
            .iter()
            .any(|value| value.as_f64().is_some_and(|value| value > 0.0)));
        assert_eq!(response["result"]["waveform_source"], "analysis");
        // El caso A1 de M5 exige que el campo histórico `key` siga presente.
        assert!(response["result"].get("key").is_some());

        // MP3 soportado pero sin decodificar: solo metadatos, waveform null.
        let dir = std::env::temp_dir().join(format!(
            "juicy-bridge-waveform-{}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        let fake_mp3 = dir.join("sin-decodificar.mp3");
        fs::write(&fake_mp3, b"contenido de prueba sin decodificar").unwrap();
        let response = call_value(
            &state,
            "get_analysis",
            json!({ "path": fake_mp3.to_string_lossy() }),
        );
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(response["ok"], true, "{}", response["error"]);
        assert_eq!(response["result"]["analysis"], "metadata_only");
        assert!(response["result"]["waveform"].is_null());
        assert_eq!(response["result"]["waveform_source"], "metadata");
    }

    /// El VU del backend llega al snapshot que devuelve `status`. En un equipo
    /// sin dispositivo CPAL el valor es 0; aquí se siembra el atómico que
    /// compartiría el callback para comprobar el cableado completo.
    #[test]
    fn status_includes_real_vu_per_deck() {
        let state = AppState::with_decks(2);
        let backends = new_backends();
        let idle = call_with_backends(&state, &backends, "status", json!({})).0;
        assert_eq!(idle["result"]["decks"][0]["vu"], json!([0.0, 0.0]));
        assert_eq!(idle["result"]["decks"][1]["vu"], json!([0.0, 0.0]));

        state.set_vu(1, [0.5, 0.25]);
        let status = call_with_backends(&state, &backends, "status", json!({})).0;
        assert_eq!(status["result"]["decks"][0]["vu"], json!([0.5, 0.25]));
        // El otro deck permanece en silencio: el VU es por deck.
        assert_eq!(status["result"]["decks"][1]["vu"], json!([0.0, 0.0]));
    }

    #[test]
    fn stems_use_semantic_names_and_accept_aliases_with_intensity() {
        let state = AppState::new();
        let backends = new_backends();
        let (response, push) = call_with_backends(
            &state,
            &backends,
            "stem_set",
            json!({
                "deck": 1,
                "stem": "drums",
                "gain": 1.0,
                "intensity": 0.4,
                "on": true
            }),
        );
        assert_eq!(response["ok"], true, "{}", response["error"]);
        let stems = response["result"]["stems"].as_array().unwrap();
        let names: Vec<&str> = stems.iter().map(|item| item["stem"].as_str().unwrap()).collect();
        assert_eq!(names, vec!["bass", "instruments", "percussion", "voice"]);
        assert!(
            (stems[2]["intensity"].as_f64().unwrap() - 0.4).abs() < 1e-6,
            "el alias drums va a percussion con intensidad 0.4"
        );
        assert_eq!(stems[2]["gain"], 1.0, "gain e intensity son independientes");
        assert!(push.unwrap().contains("stems_changed"));

        let aliases = [
            ("low_mid", "instruments"),
            ("high", "percussion"),
            ("air", "voice"),
            ("vo", "voice"),
            ("voz", "voice"),
            ("bajo", "bass"),
        ];
        for (alias, canonical) in aliases {
            let response = call_with_backends(
                &state,
                &backends,
                "stem_set",
                json!({ "deck": 1, "stem": alias, "gain": 1.0, "on": true }),
            )
            .0;
            assert_eq!(response["ok"], true, "{alias}: {}", response["error"]);
            let items = response["result"]["stems"].as_array().unwrap();
            assert!(
                items.iter().any(|item| item["stem"] == canonical),
                "{alias} debe mapear a {canonical}"
            );
        }

        let bad = call_with_backends(
            &state,
            &backends,
            "stem_set",
            json!({ "deck": 1, "stem": "bass", "gain": 1.0, "intensity": 1.5, "on": true }),
        )
        .0;
        assert_eq!(bad["ok"], false, "intensity fuera de rango debe fallar");
    }

    #[test]
    fn record_start_stop_toggle_the_snapshot() {
        let dir = std::env::temp_dir().join(format!("juicy-unit-record-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        std::env::set_var("JUICY_RECORDINGS_DIR", &dir);
        let state = AppState::with_decks(2);

        let started = call_value(&state, "record_start", json!({}));
        assert_eq!(started["ok"], true, "{}", started["error"]);
        assert_eq!(started["result"]["recording"]["active"], true);
        let path = started["result"]["recording"]["path"].as_str().unwrap();
        assert!(path.ends_with(".wav"));
        assert!(Path::new(path).is_file(), "el WAV debe existir desde el start");
        // El segundo start debe fallar sin cambiar el estado.
        let duplicate = call_value(&state, "record_start", json!({}));
        assert_eq!(duplicate["ok"], false);
        let state_after = call_value(&state, "status", json!({}));
        assert_eq!(state_after["result"]["recording"]["active"], true);

        let stopped = call_value(&state, "record_stop", json!({}));
        assert_eq!(stopped["ok"], true, "{}", stopped["error"]);
        assert_eq!(stopped["result"]["recording"]["active"], false);
        assert_eq!(stopped["result"]["recording"]["path"], path);
        let duplicate_stop = call_value(&state, "record_stop", json!({}));
        assert_eq!(duplicate_stop["ok"], false);
        let _ = fs::remove_dir_all(&dir);
    }
}
