//! Pruebas TCP de los métodos añadidos en M2: settings y biblioteca local.
//!
//! Arrancan un daemon real en un puerto efímero y hablan JSON por línea.

use juicy_bridge::serve_listener;
use juicy_core::{AppState, Settings};
use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex, OnceLock,
};
use std::time::Duration;

static CONFIG_DIR: OnceLock<PathBuf> = OnceLock::new();
/// Serializa las pruebas que comparten el archivo de configuración.
static SETTINGS_LOCK: Mutex<()> = Mutex::new(());

/// Un único directorio de configuración por proceso de test, para no tocar
/// `~/.config/juicy-spicy` ni permitir carreras entre pruebas.
fn config_dir() -> &'static Path {
    CONFIG_DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("juicy-bridge-m2-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        std::env::set_var("JUICY_CONFIG_DIR", &dir);
        dir
    })
}

fn start_daemon() -> String {
    config_dir();
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind efímero");
    let addr = listener.local_addr().unwrap();
    std::thread::Builder::new()
        .name("test-bridge-m2".to_string())
        .spawn(move || {
            let _ = serve_listener(listener, AppState::with_decks(2));
        })
        .unwrap();
    addr.to_string()
}

fn connect(addr: &str) -> BufReader<TcpStream> {
    let stream = TcpStream::connect(addr).expect("conectar al daemon");
    stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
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

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir()
            .join(format!("juicy-bridge-library-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sample_library_dir() -> TempDir {
    let dir = TempDir::new();
    let demo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("assets/audio/demo.wav")
        .canonicalize()
        .expect("demo.wav del repositorio");
    fs::copy(&demo, dir.0.join("a.wav")).unwrap();
    fs::copy(&demo, dir.0.join("b.wav")).unwrap();

    // 50 MiB + 1: debe listarse sin decodificarse.
    let huge = File::create(dir.0.join("zzz-grande.wav")).unwrap();
    huge.set_len(50 * 1024 * 1024 + 1).unwrap();
    fs::write(dir.0.join("notas.txt"), "ignorar").unwrap();
    dir
}

#[test]
fn settings_get_returns_the_persistent_shape() {
    let _guard = SETTINGS_LOCK.lock().unwrap();
    let addr = start_daemon();
    let mut client = connect(&addr);
    let response = send(&mut client, request("1", "settings_get", json!({})));
    assert_eq!(response["id"], "1");
    assert_eq!(response["ok"], true);
    assert_eq!(response["result"]["bridge_host"], "127.0.0.1");
    assert_eq!(response["result"]["bridge_port"], 8787);
    assert_eq!(response["result"]["audio_latency_ms"], 20);
    assert_eq!(response["result"]["theme_seed"], Value::Null);
    assert_eq!(response["result"]["last_project"], Value::Null);
    // QA S2: settings_get debe exponer al menos un booleano.
    assert_eq!(response["result"]["quantize"], true);
    assert_eq!(response["result"]["autoplay"], false);
    assert_eq!(response["result"]["vinyl_mode"], false);

    // El snapshot expone la misma configuración.
    let status = send(&mut client, request("2", "status", json!({})));
    assert_eq!(status["result"]["settings"], response["result"]);

    for (key, value) in [
        ("desconocido", json!("x")),
        ("bridge_port", json!("no-entero")),
        ("last_project", json!(42)),
        ("quantize", json!("sí")),
    ] {
        let bad = send(
            &mut client,
            request("bad", "settings_set", json!({ "key": key, "value": value })),
        );
        assert_eq!(bad["ok"], false, "{key} aceptó un valor inválido");
    }
}

#[test]
fn settings_set_persists_and_pushes_after_the_response() {
    let _guard = SETTINGS_LOCK.lock().unwrap();
    let addr = start_daemon();
    let mut observer = connect(&addr);
    send(&mut observer, request("obs", "status", json!({})));

    let mut controller = connect(&addr);
    let response = send(
        &mut controller,
        request("s1", "settings_set", json!({ "key": "bridge_port", "value": 9999 })),
    );
    assert_eq!(response["id"], "s1");
    assert_eq!(response["ok"], true);
    assert_eq!(response["result"]["bridge_port"], 9999);

    // El originante recibe la respuesta primero: no hay push extra en su socket.
    controller.get_mut().set_read_timeout(Some(Duration::from_millis(200))).unwrap();
    let mut unexpected = String::new();
    assert!(
        controller.read_line(&mut unexpected).is_err(),
        "el originante recibió un push antes/NDG de la respuesta: {unexpected}"
    );
    controller.get_mut().set_read_timeout(Some(Duration::from_secs(3))).unwrap();

    let mut pushed = String::new();
    observer.read_line(&mut pushed).expect("leer push");
    let push: Value = serde_json::from_str(pushed.trim()).unwrap();
    assert_eq!(push["event"], "state_changed");
    assert_eq!(push["state"]["settings"]["bridge_port"], 9999);

    // Persistencia real en disco (bajo JUICY_CONFIG_DIR, nunca HOME real).
    let loaded = Settings::load().expect("cargar settings guardados");
    assert_eq!(loaded.bridge_port, 9999);
    assert_eq!(loaded.bridge_host, "127.0.0.1");

    // Forma que usa la UI: todos los campos a la vez, con alias.
    let bulk = send(
        &mut controller,
        request("s2", "settings_set", json!({
            "host": "localhost",
            "port": 9010,
            "audio_latency_ms": 33,
            "last_project": "projects/demo.jsmx"
        })),
    );
    assert_eq!(bulk["ok"], true);
    assert_eq!(bulk["result"]["bridge_host"], "localhost");
    assert_eq!(bulk["result"]["bridge_port"], 9010);
    assert_eq!(bulk["result"]["audio_latency_ms"], 33);
    assert_eq!(bulk["result"]["last_project"], "projects/demo.jsmx");

    let cleared = send(
        &mut controller,
        request("s3", "settings_set", json!({ "key": "last_project", "value": null })),
    );
    assert_eq!(cleared["ok"], true);
    assert_eq!(cleared["result"]["last_project"], Value::Null);

    // Los tres flags booleanos se envían como key/value y se persisten.
    for (key, value) in [
        ("quantize", json!(false)),
        ("autoplay", json!(true)),
        ("vinyl_mode", json!(true)),
    ] {
        let flag = send(
            &mut controller,
            request("flag", "settings_set", json!({ "key": key, "value": value })),
        );
        assert_eq!(flag["ok"], true, "{key} rechazado");
        assert_eq!(flag["result"][key], value);
    }
    let loaded_flags = Settings::load().unwrap();
    assert!(!loaded_flags.quantize);
    assert!(loaded_flags.autoplay);
    assert!(loaded_flags.vinyl_mode);

    // Deja el archivo como estaba para la prueba de valores por defecto.
    Settings::default().save().unwrap();
}

#[test]
fn library_scan_respects_limit_and_skips_large_files() {
    let dir = sample_library_dir();
    let addr = start_daemon();
    let mut client = connect(&addr);

    let limited = send(
        &mut client,
        request("l1", "library_scan", json!({ "path": dir.0.to_str().unwrap(), "limit": 2 })),
    );
    assert_eq!(limited["ok"], true);
    let tracks = limited["result"].as_array().expect("result es lista");
    assert_eq!(tracks.len(), 2, "limit acota las entradas");
    assert!(tracks[0]["path"].as_str().unwrap().ends_with("a.wav"));

    let all = send(
        &mut client,
        request("l2", "library_scan", json!({ "path": dir.0.to_str().unwrap() })),
    );
    assert_eq!(all["ok"], true);
    let tracks = all["result"].as_array().unwrap();
    assert_eq!(tracks.len(), 3, "dos WAV pequeños y uno grande");
    assert!(tracks.iter().all(|track| track["path"].as_str().unwrap().ends_with(".wav")));

    let small = &tracks[0];
    assert_eq!(small["analysis"], "ok");
    assert!(small["estimated_bpm"].is_number());
    let huge = &tracks[2];
    assert_eq!(huge["analysis"], "skipped_large_file");
    assert_eq!(huge["estimated_bpm"], Value::Null);
    assert_eq!(huge["energy"], 0.0);

    let invalid = send(
        &mut client,
        request("l3", "library_scan", json!({ "path": dir.0.to_str().unwrap(), "limit": 0 })),
    );
    assert_eq!(invalid["ok"], false);

    let missing = send(&mut client, request("l4", "library_scan", json!({})));
    assert_eq!(missing["ok"], false);
    assert!(missing["error"].as_str().unwrap().contains("path"));
}

#[test]
fn library_load_is_an_alias_of_load_track_and_pushes() {
    let dir = sample_library_dir();
    let addr = start_daemon();
    let mut observer = connect(&addr);
    send(&mut observer, request("obs", "status", json!({})));

    let mut controller = connect(&addr);
    let path = dir.0.join("a.wav");
    let response = send(
        &mut controller,
        request("d1", "library_load", json!({
            "deck": 2,
            "path": path.to_str().unwrap()
        })),
    );
    assert_eq!(response["ok"], true, "{}", response["error"]);
    assert_eq!(response["result"]["decks"][1]["track"], path.to_str().unwrap());
    assert_eq!(response["result"]["decks"].as_array().unwrap().len(), 2);
    // El WAV temporal se decodificó y se entregó al backend real del deck 2:
    // si hay dispositivo CPAL suena; si no, el estado NO finge que suena.
    assert_eq!(
        response["result"]["decks"][1]["playing"],
        juicy_audio::has_output_device()
    );

    let mut pushed = String::new();
    observer.read_line(&mut pushed).expect("leer push");
    let push: Value = serde_json::from_str(pushed.trim()).unwrap();
    assert_eq!(push["event"], "state_changed");
    assert_eq!(push["state"]["decks"][1]["track"], path.to_str().unwrap());
}
