//! Pruebas TCP de los métodos añadidos en M3: hotcues, loops, FX, grabación
//! del master y análisis por archivo. Arrancan un daemon real en puerto
//! efímero y hablan JSON por línea, igual que un cliente de la UI.

use juicy_bridge::serve_listener;
use juicy_core::{AppState, RecordingState, RECORDINGS_DIR_ENV};
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

static RECORDINGS: OnceLock<PathBuf> = OnceLock::new();

/// Directorio de grabaciones aislado: nunca se toca `~/.local/share`.
fn recordings_dir() -> &'static PathBuf {
    RECORDINGS.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("juicy-bridge-m3-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        std::env::set_var(RECORDINGS_DIR_ENV, &dir);
        dir
    })
}

fn demo_path() -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("assets/audio/demo.wav")
        .canonicalize()
        .expect("demo.wav del repositorio")
        .to_string_lossy()
        .into_owned()
}

fn start_daemon() -> String {
    recordings_dir();
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind efímero");
    let addr = listener.local_addr().unwrap();
    std::thread::Builder::new()
        .name("test-bridge-m3".to_string())
        .spawn(move || {
            let _ = serve_listener(listener, AppState::with_decks(2));
        })
        .unwrap();
    addr.to_string()
}

fn connect(addr: &str) -> BufReader<TcpStream> {
    let stream = TcpStream::connect(addr).expect("conectar al daemon");
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    BufReader::new(stream)
}

fn send(client: &mut BufReader<TcpStream>, request: Value) -> Value {
    let mut line = serde_json::to_string(&request).unwrap();
    line.push('\n');
    client.get_mut().write_all(line.as_bytes()).unwrap();
    client.get_mut().flush().unwrap();
    let mut response = String::new();
    let read = client.read_line(&mut response).expect("leer respuesta");
    assert!(read > 0, "el daemon cerró la conexión");
    serde_json::from_str(response.trim()).expect("respuesta JSON válida")
}

fn request(id: &str, method: &str, params: Value) -> Value {
    json!({ "id": id, "method": method, "params": params })
}

#[test]
fn snapshot_exposes_hotcues_loops_effects_and_recording() {
    let addr = start_daemon();
    let mut client = connect(&addr);
    let status = send(&mut client, request("s", "status", json!({})));
    let snapshot = &status["result"];
    assert_eq!(snapshot["decks"][0]["hotcues"].as_array().unwrap().len(), 8);
    assert_eq!(snapshot["decks"][0]["hotcues"][0], Value::Null);
    assert_eq!(snapshot["decks"][0]["loop"], Value::Null);
    assert_eq!(snapshot["effects"].as_array().unwrap().len(), 2);
    assert_eq!(snapshot["effects"][0]["effect"], Value::Null);
    assert_eq!(snapshot["settings"]["quantize"], true);
    assert_eq!(snapshot["recording"]["active"], false);
    assert_eq!(snapshot["recording"]["path"], Value::Null);
}

#[test]
fn hotcues_loops_and_effects_mutate_and_push_after_the_response() {
    let addr = start_daemon();
    let mut observer = connect(&addr);
    send(&mut observer, request("obs", "status", json!({})));
    let mut client = connect(&addr);

    let loaded = send(
        &mut client,
        request("load", "load_track", json!({ "deck": 1, "path": demo_path() })),
    );
    assert_eq!(loaded["ok"], true, "{}", loaded["error"]);
    let mut pushed = String::new();
    observer.read_line(&mut pushed).expect("push de load_track");
    pushed.clear();

    // Con quantize activo el hotcue cae en el beat más cercano (128 BPM).
    let cue = send(&mut client, request("h1", "hotcue", json!({ "deck": 1, "n": 1 })));
    assert_eq!(cue["id"], "h1");
    assert_eq!(cue["ok"], true, "{}", cue["error"]);
    let saved = cue["result"]["decks"][0]["hotcues"][0].as_u64().unwrap();
    assert_eq!(saved % 20_672, 0, "hotcue cuantizado al beat");
    assert_eq!(cue["result"]["decks"][0]["position_frames"], saved);

    // El originante no recibe push: respuesta primero, push a los demás.
    client.get_mut().set_read_timeout(Some(Duration::from_millis(200))).unwrap();
    let mut unexpected = String::new();
    assert!(client.read_line(&mut unexpected).is_err(), "push inesperado al originante");
    client.get_mut().set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    observer.read_line(&mut pushed).expect("push de hotcue");
    let push: Value = serde_json::from_str(pushed.trim()).unwrap();
    assert_eq!(push["event"], "state_changed");
    assert_eq!(push["state"]["decks"][0]["hotcues"][0], saved);

    let looped = send(&mut client, request("l1", "loop", json!({ "deck": 2, "beats": 2 })));
    assert_eq!(looped["ok"], true, "{}", looped["error"]);
    let range = &looped["result"]["decks"][1]["loop"];
    assert_eq!(range["start"].as_u64().unwrap(), 0);
    assert_eq!(range["end"].as_u64().unwrap(), 20_672 * 2);
    let relooped = send(&mut client, request("r1", "reloop", json!({ "deck": 2 })));
    assert_eq!(relooped["ok"], true);
    assert_eq!(relooped["result"]["decks"][1]["position_frames"], 0);

    let effect = send(
        &mut client,
        request(
            "f1",
            "set_effect",
            json!({ "unit": 1, "effect": "filter", "on": true, "value": 0.5, "mode": "lp" }),
        ),
    );
    assert_eq!(effect["ok"], true, "{}", effect["error"]);
    assert_eq!(effect["result"]["effects"][0]["effect"], "filter");
    assert_eq!(effect["result"]["effects"][0]["mode"], "lp");
    let cleared = send(&mut client, request("f2", "clear_effect", json!({ "unit": 1 })));
    assert_eq!(cleared["result"]["effects"][0]["on"], false);
    let exited = send(&mut client, request("l2", "loop_exit", json!({ "deck": 2 })));
    assert_eq!(exited["result"]["decks"][1]["loop"], Value::Null);

    for bad in [
        request("b1", "hotcue", json!({ "deck": 1, "n": 9 })),
        request("b2", "loop", json!({ "deck": 1, "beats": 7 })),
        request("b3", "set_effect", json!({ "unit": 3, "effect": null, "on": false })),
    ] {
        let response = send(&mut client, bad);
        assert_eq!(response["ok"], false);
    }
}

#[test]
fn record_start_stop_creates_a_private_wav_and_pushes() {
    let addr = start_daemon();
    let mut observer = connect(&addr);
    send(&mut observer, request("obs", "status", json!({})));
    let mut client = connect(&addr);

    let started = send(&mut client, request("rec1", "record_start", json!({})));
    assert_eq!(started["ok"], true, "{}", started["error"]);
    assert_eq!(started["result"]["recording"]["active"], true);
    let path = PathBuf::from(started["result"]["recording"]["path"].as_str().unwrap());
    assert!(path.is_file(), "el WAV se crea al iniciar: {}", path.display());
    assert!(path.starts_with(recordings_dir()), "grabación fuera del directorio aislado");
    assert_eq!(path.extension().unwrap(), "wav");

    let mut pushed = String::new();
    observer.read_line(&mut pushed).expect("push de record_start");
    let push: Value = serde_json::from_str(pushed.trim()).unwrap();
    assert_eq!(push["event"], "state_changed");
    assert_eq!(push["state"]["recording"]["active"], true);

    let stopped = send(&mut client, request("rec2", "record_stop", json!({})));
    assert_eq!(stopped["ok"], true, "{}", stopped["error"]);
    assert_eq!(stopped["result"]["recording"]["active"], false);
    assert_eq!(stopped["result"]["recording"]["path"], path.to_string_lossy().as_ref());
    let file = fs::read(&path).expect("leer WAV grabado");
    assert!(file.len() >= 44, "el WAV debe tener cabecera PCM16");
    assert_eq!(&file[0..4], b"RIFF");
    assert_eq!(&file[8..12], b"WAVE");
}

#[test]
fn get_analysis_returns_bpm_and_energy_over_tcp() {
    let addr = start_daemon();
    let mut client = connect(&addr);
    let response = send(
        &mut client,
        request("a1", "get_analysis", json!({ "path": demo_path() })),
    );
    assert_eq!(response["ok"], true, "{}", response["error"]);
    assert_eq!(response["result"]["analysis"], "ok");
    assert!(response["result"]["estimated_bpm"].is_number());
    assert!(response["result"]["energy"].as_f64().unwrap() > 0.0);

    let missing = send(
        &mut client,
        request("a2", "get_analysis", json!({ "path": "/tmp/juicy-m3-no-existe.wav" })),
    );
    assert_eq!(missing["ok"], false);
    // `status` sigue exponiendo exactamente la forma documentada.
    let status = send(&mut client, request("a3", "status", json!({})));
    assert!(serde_json::from_value::<RecordingState>(status["result"]["recording"].clone()).is_ok());
}
