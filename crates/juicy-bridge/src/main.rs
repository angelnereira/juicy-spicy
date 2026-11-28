//! Binario del daemon `juicy-bridge`.
//!
//! Uso:
//!   juicy-bridge [--host 127.0.0.1] [--port 8787] [--demo]
//!
//! `--demo` carga `assets/audio/demo.wav` en el deck 1, lo reproduce con
//! `juicy-audio` y deja el backend vivo mientras el daemon atiende conexiones.

use juicy_audio::{CpalBackend, WavData};
use juicy_bridge::serve;
use juicy_core::{AppState, AudioBackend, AudioConfig};

const DEFAULT_HOST: &str = "127.0.0.1";
const DEFAULT_PORT: u16 = 8787;
const DEMO_WAV: &str =
    "/home/angel-nereira/Github-local-angelnereira/juicy-spicy/assets/audio/demo.wav";

#[derive(Debug)]
struct Cli {
    host: String,
    port: u16,
    demo: bool,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Cli, String> {
    let mut cli = Cli {
        host: DEFAULT_HOST.to_string(),
        port: DEFAULT_PORT,
        demo: false,
    };
    let mut iter = args.into_iter().skip(1);
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--host" => {
                cli.host = iter
                    .next()
                    .ok_or_else(|| "--host requiere un valor".to_string())?;
            }
            "--port" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--port requiere un valor".to_string())?;
                cli.port = raw
                    .parse::<u16>()
                    .map_err(|e| format!("--port inválido ({raw}): {e}"))?;
            }
            "--demo" => cli.demo = true,
            "-h" | "--help" => {
                println!("Uso: juicy-bridge [--host HOST] [--port PORT] [--demo]");
                std::process::exit(0);
            }
            other => return Err(format!("argumento desconocido: {other}")),
        }
    }
    Ok(cli)
}

fn main() {
    if let Err(error) = run() {
        eprintln!("juicy-bridge: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let cli = parse_args(std::env::args())?;
    let state = AppState::new();

    // Se mantiene vivo durante el serve: al caer el backend se detendría la
    // reproducción del demo.
    let _demo_backend = if cli.demo {
        Some(start_demo(&state)?)
    } else {
        None
    };

    let addr = format!("{}:{}", cli.host, cli.port);
    eprintln!("juicy-bridge escuchando en {addr}");
    serve(addr, state)
}

/// Carga el WAV del demo en el deck 1 y lo reproduce con juicy-audio.
fn start_demo(state: &AppState) -> Result<CpalBackend, String> {
    let mut backend = CpalBackend::new();
    backend.open(&AudioConfig::default())?;
    let wav = WavData::from_path(DEMO_WAV)?;
    backend.load(wav)?;
    // `open` ya deja el stream activo; si el dispositivo arrancó pausado,
    // forzamos la reproducción real del WAV cargado.
    if !backend.is_playing() {
        backend.play()?;
    }

    state.set_track(1, DEMO_WAV.to_string())?;
    state.set_playing(1, true)?;
    // Refleja en el snapshot que el motor de audio real está reproduciendo.
    state.set_audio_running(AudioConfig::default().sample_rate);

    eprintln!(
        "juicy-bridge demo: deck 1 = {DEMO_WAV} (is_playing={})",
        backend.is_playing()
    );
    Ok(backend)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_defaults() {
        let cli = parse_args(["juicy-bridge".to_string()]).unwrap();
        assert_eq!(cli.host, "127.0.0.1");
        assert_eq!(cli.port, 8787);
        assert!(!cli.demo);
    }

    #[test]
    fn cli_parses_all_flags() {
        let cli = parse_args([
            "juicy-bridge".to_string(),
            "--host".to_string(),
            "0.0.0.0".to_string(),
            "--port".to_string(),
            "9000".to_string(),
            "--demo".to_string(),
        ])
        .unwrap();
        assert_eq!(cli.host, "0.0.0.0");
        assert_eq!(cli.port, 9000);
        assert!(cli.demo);
    }

    #[test]
    fn cli_rejects_bad_port() {
        assert!(parse_args([
            "juicy-bridge".to_string(),
            "--port".to_string(),
            "abc".to_string(),
        ])
        .is_err());
    }
}
