//! Pruebas de integración del protocolo TCP del puente.
//!
//! Cada prueba arranca un daemon en un puerto efímero (`127.0.0.1:0`) y habla
//! con él por TCP usando exactamente el mismo formato que un cliente real.

use juicy_bridge::serve_listener;
use juicy_core::AppState;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

/// WAV real del repositorio: `load_track` decodifica el archivo y carga audio.
fn demo_path() -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("assets/audio/demo.wav")
        .canonicalize()
        .expect("demo.wav del repositorio")
        .to_string_lossy()
        .into_owned()
}

/// Daemon de prueba con dos decks, igual que `juicy-bridge --demo`.
fn start_daemon() -> String {
    start_daemon_with(AppState::with_decks(2))
}

fn start_daemon_with(state: AppState) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind efímero");
    let addr = listener.local_addr().expect("dirección local");
    std::thread::Builder::new()
        .name("test-bridge".to_string())
        .spawn(move || {
            let _ = serve_listener(listener, state);
        })
        .expect("hilo del daemon de prueba");
    addr.to_string()
}

fn connect(addr: &str) -> BufReader<TcpStream> {
    let stream = TcpStream::connect(addr).expect("conectar al daemon");
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("read timeout");
    BufReader::new(stream)
}

fn send(reader: &mut BufReader<TcpStream>, request: Value) -> Value {
    let mut line = serde_json::to_string(&request).expect("serializar petición");
    line.push('\n');
    reader
        .get_mut()
        .write_all(line.as_bytes())
        .expect("escribir petición");
    reader.get_mut().flush().expect("flush");

    let mut response = String::new();
    let read = reader
        .read_line(&mut response)
        .expect("leer respuesta del daemon");
    assert!(read > 0, "el daemon cerró la conexión sin responder");
    serde_json::from_str(response.trim()).expect("respuesta JSON válida")
}

#[test]
fn status_returns_the_full_snapshot() {
    let addr = start_daemon();
    let mut client = connect(&addr);
    let response = send(
        &mut client,
        json!({ "id": "1", "method": "status", "params": {} }),
    );

    assert_eq!(response["id"], "1");
    assert_eq!(response["ok"], true);
    assert_eq!(response["result"]["product"], "juicy-spicy");
    assert_eq!(response["result"]["audio"], "stopped");
    let decks = response["result"]["decks"].as_array().expect("decks");
    assert_eq!(decks.len(), 2, "el puente debe exponer dos decks");
    assert_eq!(decks[0]["id"], 1);
    assert_eq!(decks[1]["id"], 2);
    assert_eq!(decks[0]["bpm"], 128.0);
    assert_eq!(decks[1]["bpm"], 128.0);
    assert_eq!(decks[0]["gain"], 1.0);
    assert_eq!(decks[0]["eq"]["low"], 1.0);
    assert_eq!(decks[1]["track"], Value::Null);
    assert_eq!(response["result"]["crossfader"], 0.5);
}

#[test]
fn set_bpm_mutates_state_and_is_visible_in_status() {
    let addr = start_daemon();
    let mut client = connect(&addr);

    let response = send(
        &mut client,
        json!({
            "id": "2",
            "method": "set_bpm",
            "params": { "deck": 1, "bpm": 140.0 }
        }),
    );
    assert_eq!(response["ok"], true);
    assert_eq!(response["result"]["decks"][0]["bpm"], 140.0);

    let status = send(&mut client, json!({ "id": "3", "method": "status" }));
    assert_eq!(status["result"]["decks"][0]["bpm"], 140.0);
}

#[test]
fn play_and_pause_toggle_playing() {
    let addr = start_daemon();
    let mut client = connect(&addr);

    let played = send(
        &mut client,
        json!({ "id": "4", "method": "play", "params": { "deck": 1 } }),
    );
    assert_eq!(played["ok"], true);
    assert_eq!(played["result"]["decks"][0]["playing"], true);

    let paused = send(
        &mut client,
        json!({ "id": "5", "method": "pause", "params": { "deck": 1 } }),
    );
    assert_eq!(paused["ok"], true);
    assert_eq!(paused["result"]["decks"][0]["playing"], false);
}

#[test]
fn load_track_decodes_real_audio_and_updates_the_deck() {
    let addr = start_daemon();
    let mut client = connect(&addr);
    let path = demo_path();
    let response = send(
        &mut client,
        json!({
            "id": "6",
            "method": "load_track",
            "params": { "deck": 1, "path": path }
        }),
    );
    assert_eq!(response["ok"], true, "{}", response["error"]);
    assert_eq!(response["result"]["decks"][0]["track"], path);
    assert_eq!(response["result"]["decks"][0]["playing"], juicy_audio::has_output_device());
}

#[test]
fn load_track_rejects_a_missing_mp3_without_faking_playback() {
    let addr = start_daemon();
    let mut client = connect(&addr);
    let response = send(
        &mut client,
        json!({
            "id": "6b",
            "method": "load_track",
            "params": {
                "deck": 1,
                "path": "/tmp/juicy-bridge-archivo-inexistente.mp3"
            }
        }),
    );
    assert_eq!(response["ok"], false);
    assert!(response["error"].as_str().unwrap().contains("no se pudo cargar audio"));

    let status = send(&mut client, json!({ "id": "6c", "method": "status" }));
    assert_eq!(status["result"]["decks"][0]["track"], Value::Null);
    assert_eq!(status["result"]["decks"][0]["playing"], false);
}

#[test]
fn errors_are_tagged_and_keep_the_id() {
    let addr = start_daemon();
    let mut client = connect(&addr);

    let unknown = send(&mut client, json!({ "id": "e1", "method": "nope" }));
    assert_eq!(unknown["id"], "e1");
    assert_eq!(unknown["ok"], false);
    assert!(unknown["error"].as_str().unwrap().contains("desconocido"));

    let missing = send(
        &mut client,
        json!({ "id": "e2", "method": "set_bpm", "params": { "deck": 1 } }),
    );
    assert_eq!(missing["id"], "e2");
    assert_eq!(missing["ok"], false);
    assert!(missing["error"].as_str().unwrap().contains("bpm"));
}

#[test]
fn mutations_push_state_changed_to_other_clients() {
    let addr = start_daemon();

    // Este cliente solo escucha: al conectarse ya queda registrado.
    let mut observer = connect(&addr);
    send(&mut observer, json!({ "id": "obs", "method": "status" }));

    let mut controller = connect(&addr);
    let response = send(
        &mut controller,
        json!({
            "id": "7",
            "method": "set_bpm",
            "params": { "deck": 1, "bpm": 155.0 }
        }),
    );
    assert_eq!(response["ok"], true);

    let mut pushed = String::new();
    observer
        .read_line(&mut pushed)
        .expect("leer push state_changed");
    let push: Value = serde_json::from_str(pushed.trim()).expect("push JSON válido");
    assert_eq!(push["event"], "state_changed");
    assert_eq!(push["state"]["decks"].as_array().unwrap().len(), 2);
    assert_eq!(push["state"]["decks"][0]["id"], 1);
    assert_eq!(push["state"]["decks"][0]["bpm"], 155.0);
    assert_eq!(push["state"]["decks"][1]["id"], 2);
    assert_eq!(push["state"]["crossfader"], 0.5);
}

#[test]
fn mixxx_controls_are_visible_in_status() {
    let addr = start_daemon();
    let mut client = connect(&addr);

    for (method, params) in [
        ("set_gain", json!({ "deck": 1, "value": 0.8 })),
        ("set_volume", json!({ "deck": 2, "volume": 0.6 })),
        ("set_eq", json!({ "deck": 1, "band": "mid", "value": 0.4 })),
        ("set_eq", json!({ "deck": 2, "band": "high", "value": 0.2 })),
        ("set_crossfader", json!({ "value": 0.3 })),
    ] {
        let response = send(
            &mut client,
            json!({ "id": "m", "method": method, "params": params }),
        );
        assert_eq!(response["ok"], true, "método {method} falló");
    }

    let status = send(&mut client, json!({ "id": "s", "method": "status" }));
    assert_eq!(status["result"]["decks"][0]["gain"], 0.8);
    assert_eq!(status["result"]["decks"][0]["eq"]["mid"], 0.4);
    assert_eq!(status["result"]["decks"][1]["eq"]["high"], 0.2);
    assert_eq!(status["result"]["decks"][1]["gain"], 0.6);
    assert_eq!(status["result"]["crossfader"], 0.3);
}

#[test]
fn cue_keeps_playing_and_sync_copies_the_other_bpm() {
    let addr = start_daemon();
    let mut client = connect(&addr);

    let played = send(
        &mut client,
        json!({ "id": "p", "method": "play", "params": { "deck": 1 } }),
    );
    assert_eq!(played["result"]["decks"][0]["playing"], true);

    let cued = send(
        &mut client,
        json!({ "id": "c", "method": "cue", "params": { "deck": 1 } }),
    );
    assert_eq!(cued["ok"], true);
    assert_eq!(cued["result"]["decks"][0]["position_frames"], 0);
    assert_eq!(cued["result"]["decks"][0]["playing"], true, "cue no detiene");

    let bpm = send(
        &mut client,
        json!({ "id": "b", "method": "set_bpm", "params": { "deck": 2, "bpm": 124.0 } }),
    );
    assert_eq!(bpm["result"]["decks"][1]["bpm"], 124.0);

    let synced = send(
        &mut client,
        json!({ "id": "y", "method": "sync", "params": { "deck": 1 } }),
    );
    assert_eq!(synced["ok"], true);
    assert_eq!(synced["result"]["decks"][0]["bpm"], 124.0);
    assert_eq!(synced["result"]["decks"][1]["bpm"], 124.0);
}

#[test]
fn new_methods_validate_their_params() {
    let addr = start_daemon();
    let mut client = connect(&addr);

    let cases = [
        ("set_gain", json!({ "deck": 1, "value": 1.1 })),
        ("set_gain", json!({ "deck": 1 })),
        ("set_volume", json!({ "deck": 1, "volume": -0.2 })),
        ("set_eq", json!({ "deck": 1, "band": "bass", "value": 0.5 })),
        ("set_eq", json!({ "deck": 1, "band": "low", "value": -0.1 })),
        ("set_crossfader", json!({ "value": 9.0 })),
        ("cue", json!({ "deck": 5 })),
    ];
    for (method, params) in cases {
        let response = send(
            &mut client,
            json!({ "id": "bad", "method": method, "params": params }),
        );
        assert_eq!(response["ok"], false, "{method} aceptó parámetros inválidos");
        assert!(response["error"].is_string());
    }

    let status = send(&mut client, json!({ "id": "s", "method": "status" }));
    assert_eq!(status["result"]["decks"][0]["gain"], 1.0);
    assert_eq!(status["result"]["crossfader"], 0.5);
}

#[test]
fn sync_needs_a_second_deck() {
    let addr = start_daemon_with(AppState::new());
    let mut client = connect(&addr);
    let response = send(
        &mut client,
        json!({ "id": "one", "method": "sync", "params": { "deck": 1 } }),
    );
    assert_eq!(response["ok"], false);
    assert!(response["error"].as_str().unwrap().contains("al menos dos decks"));
}
