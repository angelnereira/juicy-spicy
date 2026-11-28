//! Pruebas de integración del protocolo TCP del puente.
//!
//! Cada prueba arranca un daemon en un puerto efímero (`127.0.0.1:0`) y habla
//! con él por TCP usando exactamente el mismo formato que un cliente real.

use juicy_bridge::serve_listener;
use juicy_core::AppState;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

fn start_daemon() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind efímero");
    let addr = listener.local_addr().expect("dirección local");
    std::thread::Builder::new()
        .name("test-bridge".to_string())
        .spawn(move || {
            let _ = serve_listener(listener, AppState::new());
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
    assert_eq!(response["result"]["decks"][0]["id"], 1);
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
fn load_track_updates_the_deck() {
    let addr = start_daemon();
    let mut client = connect(&addr);
    let response = send(
        &mut client,
        json!({
            "id": "6",
            "method": "load_track",
            "params": { "deck": 1, "path": "/tmp/demo.wav" }
        }),
    );
    assert_eq!(response["ok"], true);
    assert_eq!(response["result"]["decks"][0]["track"], "/tmp/demo.wav");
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
    assert_eq!(push["state"]["decks"][0]["id"], 1);
    assert_eq!(push["state"]["decks"][0]["bpm"], 155.0);
}
