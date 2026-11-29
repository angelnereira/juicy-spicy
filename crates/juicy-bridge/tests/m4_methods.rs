//! Pruebas TCP de los métodos M4: base relacional/semántica y stems.
//! Arrancan un daemon real en puerto efímero con `JUICY_DB_PATH` aislado y
//! hablan JSON por línea, igual que un cliente de la UI.

use juicy_bridge::serve_listener;
use juicy_core::AppState;
use juicy_db::DB_PATH_ENV;
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

static ROOT: OnceLock<PathBuf> = OnceLock::new();
static ADDR: OnceLock<String> = OnceLock::new();

/// Un único directorio y daemon por binario de tests. Cada prueba usa
/// subcarpetas distintas para que las importaciones no se solapen.
fn root() -> &'static PathBuf {
    ROOT.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("juicy-bridge-m4-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        std::env::set_var(DB_PATH_ENV, dir.join("juicy.db"));
        dir
    })
}

fn addr() -> &'static str {
    ADDR.get_or_init(|| {
        let _ = root();
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind efímero");
        let addr = listener.local_addr().unwrap().to_string();
        std::thread::Builder::new()
            .name("test-bridge-m4".to_string())
            .spawn(move || {
                let _ = serve_listener(listener, AppState::with_decks(2));
            })
            .unwrap();
        addr
    })
}

fn connect() -> BufReader<TcpStream> {
    let stream = TcpStream::connect(addr()).expect("conectar al daemon");
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    BufReader::new(stream)
}

fn send(client: &mut BufReader<TcpStream>, request: Value) -> Value {
    let mut line = serde_json::to_string(&request).unwrap();
    line.push('\n');
    client.get_mut().write_all(line.as_bytes()).unwrap();
    client.get_mut().flush().unwrap();
    // Otros tests pueden emitir `stems_changed`; los eventos no son respuestas.
    loop {
        let mut response = String::new();
        let read = client.read_line(&mut response).expect("leer respuesta");
        assert!(read > 0, "el daemon cerró la conexión");
        let value: Value = serde_json::from_str(response.trim()).expect("respuesta JSON válida");
        if value.get("event").is_none() {
            return value;
        }
    }
}

fn request(id: &str, method: &str, params: Value) -> Value {
    json!({ "id": id, "method": method, "params": params })
}

fn ok(response: &Value) -> Value {
    assert_eq!(response["ok"], true, "respuesta: {response}");
    response["result"].clone()
}

/// Copia el WAV del repo a un directorio propio de la prueba e importa esa
/// carpeta. Devuelve la ruta canónica de la pista y el resumen de importación.
fn import_unique_folder(tag: &str) -> (String, Value) {
    let dir = root().join(format!("assets-{tag}"));
    fs::create_dir_all(&dir).unwrap();
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/audio/demo.wav")
        .canonicalize()
        .expect("demo.wav del repositorio");
    let wav = dir.join("demo.wav");
    if !wav.exists() {
        fs::copy(&demo, &wav).unwrap();
    }
    let path = wav.to_string_lossy().into_owned();
    let mut client = connect();
    let response = send(&mut client, request("i", "db_import_folder", json!({ "path": dir })));
    (path, ok(&response).clone())
}

#[test]
fn import_query_folders_and_stats_over_tcp() {
    let (track_path, summary) = import_unique_folder("query");
    assert_eq!(summary["scanned"], 1);
    assert!(summary["inserted"].as_u64().unwrap() + summary["updated"].as_u64().unwrap() >= 1);
    assert_eq!(summary["tracks"][0]["title"], "demo");
    assert!(summary["tracks"][0]["bpm"].is_number());
    assert!(summary["tracks"][0]["date_added"].as_str().unwrap().contains('T'));

    // Reimportar es idempotente: no crea pistas nuevas.
    let mut client = connect();
    let again = send(&mut client, request("i2", "db_import_folder", json!({ "path": summary["folder"]["path"] })));
    assert_eq!(ok(&again)["inserted"], 0);

    let by_path = send(&mut client, request("q1", "db_query", json!({ "filters": { "path": "demo.wav" } })));
    let by_path = ok(&by_path);
    let rows = by_path.as_array().unwrap();
    assert!(rows.iter().any(|row| row["path"] == track_path));

    let no_rows = send(&mut client, request("q2", "db_query", json!({ "filters": { "bpm_min": 10_000 } })));
    assert!(ok(&no_rows).as_array().unwrap().is_empty());

    let ordered = send(&mut client, request("q3", "db_query", json!({ "filters": { "order_by": "bpm", "desc": true, "limit": 1 } })));
    assert_eq!(ok(&ordered).as_array().unwrap().len(), 1);

    let folders = send(&mut client, request("f", "db_list_folders", json!({})));
    let folders = ok(&folders);
    let folders = folders.as_array().unwrap();
    assert!(folders.iter().any(|folder| !folder["path"].as_str().unwrap().is_empty()));

    let stats = ok(&send(&mut client, request("s", "db_stats", json!({}))));
    assert_eq!(stats["schema_version"], 2);
    assert!(stats["tracks"].as_u64().unwrap() >= 1);
    assert!(stats["folders"].as_u64().unwrap() >= 1);
    assert!(stats["db_path"].as_str().unwrap().contains("juicy.db"));
}

#[test]
fn playlists_track_update_and_validation_over_tcp() {
    let (track_path, _) = import_unique_folder("playlist");
    let mut client = connect();
    let name = format!("M4-{}", std::process::id());
    let created = ok(&send(&mut client, request(
        "p1",
        "db_playlist_create",
        json!({ "name": name, "source_url": "file:///tmp", "playlist_id": "local:m4" }),
    ))).clone();
    assert!(created["id"].as_u64().unwrap() >= 1);
    assert_eq!(created["source_url"], "file:///tmp");

    let added = ok(&send(&mut client, request(
        "p2",
        "db_playlist_add",
        json!({ "playlist": created["id"], "track_path": track_path, "position": 1 }),
    )));
    assert_eq!(added["position"], 1);

    let in_playlist = ok(&send(&mut client, request(
        "q",
        "db_query",
        json!({ "filters": { "playlist": name } }),
    )));
    assert!(in_playlist.as_array().unwrap().iter().any(|row| row["path"] == track_path));

    let updated = ok(&send(&mut client, request(
        "u",
        "db_track_update",
        json!({ "path": track_path, "changes": { "title": "M4 edit", "bpm": 133.5 } }),
    )));
    assert_eq!(updated["title"], "M4 edit");
    assert_eq!(updated["bpm"], 133.5);

    for (method, params) in [
        ("db_query", json!({ "filters": [] })),
        ("db_import_folder", json!({})),
        ("db_playlist_create", json!({})),
        ("db_playlist_add", json!({ "playlist": name })),
        ("db_track_update", json!({ "path": track_path })),
        ("db_query", json!({ "filters": { "limit": 0 } })),
    ] {
        let response = send(&mut client, request("bad", method, params));
        assert_eq!(response["ok"], false, "{method} debería rechazar parámetros inválidos");
        assert!(response["error"].is_string());
    }
}

#[test]
fn stem_set_and_stems_get_push_to_other_clients() {
    let mut origin = connect();
    let mut observer = connect();

    let set = send(&mut origin, request(
        "st1",
        "stem_set",
        json!({ "deck": 1, "stem": "bass", "gain": 1.5, "on": true }),
    ));
    let result = ok(&set);
    assert_eq!(result["engine"], "bands");
    assert_eq!(result["deck"], 1);
    let stems = result["stems"].as_array().unwrap();
    assert_eq!(stems.len(), 4);
    assert_eq!(stems[0]["stem"], "bass");
    assert_eq!(stems[0]["gain"], 1.5);
    assert_eq!(stems[0]["intensity"], 1.0, "intensity por defecto");
    assert_eq!(stems[0]["on"], true);

    // Push a otros: el originante recibió su respuesta, no un push. Otros
    // tests del mismo daemon pueden emitir `db_changed`; se ignoran hasta
    // llegar al `stems_changed` que corresponde a esta petición.
    let push = loop {
        let mut line = String::new();
        observer.read_line(&mut line).unwrap();
        let event: Value = serde_json::from_str(line.trim()).unwrap();
        if event["event"] == "stems_changed" {
            break event;
        }
    };
    assert_eq!(push["event"], "stems_changed");
    assert_eq!(push["deck"], 1);
    assert_eq!(push["stems"][0]["gain"], 1.5);

    let get = ok(&send(&mut origin, request("st2", "stems_get", json!({ "deck": 1 }))));
    assert_eq!(get["stems"][0]["gain"], 1.5);
    assert_eq!(get["stems"][1]["stem"], "instruments");
    assert_eq!(get["stems"][2]["stem"], "percussion");
    assert_eq!(get["stems"][3]["stem"], "voice");

    let muted = ok(&send(&mut origin, request(
        "st3",
        "stem_set",
        json!({ "deck": 2, "stem": "vocals", "gain": 0.25, "on": false }),
    )));
    assert_eq!(muted["deck"], 2);
    assert_eq!(muted["stems"][3]["stem"], "voice");
    assert_eq!(muted["stems"][3]["on"], false);
    assert_eq!(muted["stems"][0]["gain"], 1.0, "los decks son independientes");

    for (method, params) in [
        ("stem_set", json!({ "deck": 1, "stem": "sub-grave", "gain": 1.0, "on": true })),
        ("stem_set", json!({ "deck": 1, "stem": "bass", "on": true })),
        ("stem_set", json!({ "deck": 1, "stem": "bass", "gain": 1.0 })),
        ("stems_get", json!({})),
    ] {
        let response = send(&mut origin, request("bad", method, params));
        assert_eq!(response["ok"], false, "{method} debería rechazar parámetros inválidos");
    }

    // `status` sigue siendo el snapshot clásico: los stems se leen aparte.
    let status = ok(&send(&mut origin, request("status", "status", json!({}))));
    assert_eq!(status["decks"].as_array().unwrap().len(), 2);
    assert!(status.get("stems").is_none());
}
