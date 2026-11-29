//! Pruebas TCP de M5: VU real, clave, `.mix` local, stems semánticos y
//! búsqueda total. Cada prueba arranca su propio daemon en puerto efímero con
//! `JUICY_DB_PATH` aislado y habla JSON por línea como un cliente real.

use juicy_bridge::serve_listener;
use juicy_core::AppState;
use juicy_db::DB_PATH_ENV;
use juicy_format::{save_mix, MixPlaylist, MixTrack, MIX_FORMAT, MIX_VERSION};
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

static ROOT: OnceLock<PathBuf> = OnceLock::new();

fn root() -> &'static PathBuf {
    ROOT.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("juicy-bridge-m5-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        std::env::set_var(DB_PATH_ENV, dir.join("juicy.db"));
        dir
    })
}

fn start_daemon() -> String {
    let _ = root();
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind efímero");
    let addr = listener.local_addr().unwrap().to_string();
    std::thread::Builder::new()
        .name("test-bridge-m5".to_string())
        .spawn(move || {
            let _ = serve_listener(listener, AppState::with_decks(2));
        })
        .unwrap();
    addr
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

fn demo_path() -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/audio/demo.wav")
        .canonicalize()
        .expect("demo.wav del repositorio")
        .to_string_lossy()
        .into_owned()
}

/// WAV PCM16 mono de 2 s con un tono de 440 Hz (A4), para verificar la clave.
fn write_tone_wav(path: &PathBuf) {
    let rate = 44_100u32;
    let frames = rate * 2;
    let mut bytes = Vec::with_capacity(44 + frames as usize * 2);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + frames * 2).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
    bytes.extend_from_slice(&1u16.to_le_bytes()); // mono
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&(frames * 2).to_le_bytes());
    for frame in 0..frames {
        let phase = std::f64::consts::TAU * 440.0 * frame as f64 / f64::from(rate);
        bytes.extend_from_slice(&((0.5 * phase.sin() * 32_767.0) as i16).to_le_bytes());
    }
    fs::write(path, bytes).unwrap();
}

fn sample_mix(tag: &str, local_path: Option<&str>) -> PathBuf {
    let video_id = local_path.unwrap_or("dQw4w9WgXcQ").to_string();
    let mix = MixPlaylist {
        format: MIX_FORMAT.to_string(),
        version: MIX_VERSION,
        name: format!("M5-{tag}"),
        source_url: format!("https://music.youtube.com/playlist?list=PL{tag}"),
        playlist_id: format!("PL{tag}"),
        tracks: vec![
            MixTrack {
                video_id,
                title: format!("Tema {tag}"),
                artist: "Dancehall Planet".to_string(),
                duration: Some("PT3M27S".to_string()),
                position: 1,
            },
            MixTrack {
                video_id: format!("m5-{tag}-video"),
                title: "Segundo".to_string(),
                artist: "Canal de prueba".to_string(),
                duration: None,
                position: 2,
            },
        ],
    };
    let path = root().join(format!("{tag}.mix"));
    save_mix(&path, &mix).unwrap();
    path
}

#[test]
fn status_and_get_analysis_expose_vu_and_key_over_tcp() {
    let addr = start_daemon();
    let mut client = connect(&addr);
    let status = ok(&send(&mut client, request("s", "status", json!({}))));
    let decks = status["decks"].as_array().unwrap();
    assert_eq!(decks.len(), 2);
    for deck in decks {
        let vu = deck["vu"].as_array().expect("vu es lista de dos canales");
        assert_eq!(vu.len(), 2);
        assert!(vu.iter().all(|value| value.is_number()));
    }

    let analysis = ok(&send(&mut client, request("a", "get_analysis", json!({ "path": demo_path() }))));
    assert_eq!(analysis["analysis"], "ok");
    assert!(analysis["estimated_bpm"].is_number());
    assert!(analysis["energy"].as_f64().unwrap() > 0.0);
    assert!(analysis.get("key").is_some(), "get_analysis debe traer el campo key: {analysis}");

    // Con un tono conocido la clave detectada debe ser A (440 Hz).
    let tone = root().join("a4-m5.wav");
    write_tone_wav(&tone);
    let analysis = ok(&send(
        &mut client,
        request("a2", "get_analysis", json!({ "path": tone.to_string_lossy() })),
    ));
    assert_eq!(analysis["key"], "A", "get_analysis con tono de 440 Hz: {analysis}");
}

#[test]
fn db_import_mix_over_tcp_emits_db_changed_and_is_searchable() {
    let addr = start_daemon();
    let mut origin = connect(&addr);
    let mut observer = connect(&addr);
    let mix_path = sample_mix("tcp", None);

    let result = ok(&send(
        &mut origin,
        request("m1", "db_import_mix", json!({ "path": mix_path.to_string_lossy() })),
    ));
    assert_eq!(result["name"], "M5-tcp");
    assert_eq!(result["playlist_id"], "PLtcp");
    assert_eq!(result["playlist"]["source_url"], "https://music.youtube.com/playlist?list=PLtcp");
    assert_eq!(result["tracks"], 2);
    assert_eq!(result["linked"], 0);
    assert_eq!(result["created"], 2);

    // Push a los demás clientes después de la respuesta (el originante no lo
    // recibe porque ya vio su resultado).
    let mut push = String::new();
    observer.read_line(&mut push).unwrap();
    let push: Value = serde_json::from_str(push.trim()).unwrap();
    assert_eq!(push["event"], "db_changed");

    let rows = ok(&send(
        &mut origin,
        request("q", "db_query", json!({ "filters": { "playlist": "M5-tcp" } })),
    ));
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row["source"] == "youtube"));
    assert!(rows.iter().any(|row| row["path"] == "dQw4w9WgXcQ"));
    assert!(rows.iter().any(|row| row["duration_secs"] == 207.0));

    // Búsqueda total por letra/clave/ruta y filtro por carpeta.
    let by_search = ok(&send(
        &mut origin,
        request("q2", "db_query", json!({ "filters": { "search": "Tema tcp" } })),
    ));
    assert_eq!(by_search.as_array().unwrap().len(), 1);
    let by_source = ok(&send(
        &mut origin,
        request("q3", "db_query", json!({ "filters": { "search": "youtube" } })),
    ));
    assert!(by_source.as_array().unwrap().len() >= 2);
    let folder = ok(&send(&mut origin, request("f", "db_list_folders", json!({}))));
    assert!(folder.as_array().is_some());

    // Reimportar es idempotente y no crea pistas nuevas.
    let again = ok(&send(
        &mut origin,
        request("m2", "db_import_mix", json!({ "path": mix_path.to_string_lossy() })),
    ));
    assert_eq!(again["created"], 0);
    assert_eq!(again["linked"], 2);
    let rows = ok(&send(
        &mut origin,
        request("q4", "db_query", json!({ "filters": { "playlist": "M5-tcp" } })),
    ));
    assert_eq!(rows.as_array().unwrap().len(), 2);

    for (method, params) in [
        ("db_import_mix", json!({})),
        ("db_import_mix", json!({ "path": "" })),
        ("db_import_mix", json!({ "path": "/tmp/juicy-m5-no-existe.mix" })),
    ] {
        let bad = send(&mut origin, request("bad", method, params));
        assert_eq!(bad["ok"], false, "{method} aceptó parámetros inválidos");
    }
}

#[test]
fn stems_semantic_aliases_and_intensity_over_tcp() {
    let addr = start_daemon();
    let mut client = connect(&addr);
    let result = ok(&send(
        &mut client,
        request(
            "st",
            "stem_set",
            json!({ "deck": 1, "stem": "voz", "gain": 1.0, "intensity": 0.3, "on": true }),
        ),
    ));
    let stems = result["stems"].as_array().unwrap();
    let names: Vec<&str> = stems.iter().map(|item| item["stem"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["bass", "instruments", "percussion", "voice"]);
    assert!((stems[3]["intensity"].as_f64().unwrap() - 0.3).abs() < 1e-6);
    assert_eq!(stems[3]["on"], true);
    assert_eq!(stems[0]["intensity"], 1.0, "los decks/stems son independientes");

    let alias = ok(&send(
        &mut client,
        request(
            "st2",
            "stem_set",
            json!({ "deck": 2, "stem": "low_mid", "gain": 1.0, "on": false }),
        ),
    ));
    let items = alias["stems"].as_array().unwrap();
    assert_eq!(items[1]["stem"], "instruments");
    assert_eq!(items[1]["on"], false);

    let bad = send(
        &mut client,
        request(
            "bad",
            "stem_set",
            json!({ "deck": 1, "stem": "bass", "gain": 1.0, "intensity": 2.0, "on": true }),
        ),
    );
    assert_eq!(bad["ok"], false);
}
