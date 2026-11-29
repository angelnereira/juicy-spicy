//! Binario del daemon `juicy-bridge`.
//!
//! Uso:
//!   juicy-bridge [--host 127.0.0.1] [--port 8787] [--demo]
//!
//! `--demo` arranca el estado con dos decks (`AppState::with_decks(2)`), carga
//! `assets/audio/demo.wav` en ambos y mantiene los backends vivos mientras el
//! daemon atiende conexiones. El deck 1 queda a 128 BPM y el deck 2 a 124 BPM
//! para que la UItipo Mixxx vea dos decks con estado distinto.

use juicy_audio::{AudioClip, CpalBackend, WavData};
use juicy_bridge::serve_with_backends;
use juicy_bridge::DeckBackends;
use juicy_core::{AppState, AudioBackend, AudioConfig, Settings};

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
    // Dos decks reales en runtime: el snapshot de `status` devuelve siempre
    // los decks con ids 1 y 2, incluso sin `--demo`.
    let state = AppState::with_decks(2);
    match Settings::load() {
        Ok(settings) => state.set_settings(settings)?,
        Err(error) => eprintln!(
            "juicy-bridge: no se pudo cargar la configuración ({error}); se usan los valores por defecto"
        ),
    }

    // El gestor se comparte con `dispatch`: los streams del demo siguen vivos
    // y las peticiones `load_track`/`play`/`cue` actúan sobre esos mismos
    // backends, no solo sobre el estado.
    let backends: DeckBackends = juicy_bridge::new_backends();
    if cli.demo {
        start_demo(&state, &backends)?;
    }

    let addr = format!("{}:{}", cli.host, cli.port);
    eprintln!("juicy-bridge escuchando en {addr}");
    serve_with_backends(addr, state, backends)
}

/// Abre un backend CPAL independiente y le carga una copia del WAV del demo.
fn open_demo_deck(wav: &WavData) -> Result<CpalBackend, String> {
    let mut backend = CpalBackend::new();
    backend.open(&AudioConfig::default())?;
    backend.load(wav.clone())?;
    // `open` ya deja el stream activo; si el dispositivo arrancó pausado,
    // forzamos la reproducción real del WAV cargado.
    if !backend.is_playing() {
        backend.play()?;
    }
    Ok(backend)
}

/// Carga el WAV del demo en los dos decks y registra sus backends en el
/// gestor compartido con `dispatch`, que los mantiene vivos durante el serve.
///
/// Seguridad de los dos streams: cada `CpalBackend` posee su propio `Stream`,
/// su propio `Arc<AudioClip>` y sus atómicos (`cursor`, `playing`, `gain`); no
/// comparten memoria mutable ni cerrojos en los callbacks, y CPAL mezcla los
/// streams en el dispositivo de salida. Por eso es seguro abrir dos backends
/// y cargar la demo también en el deck 2 (128 BPM en el deck 1, 124 en el 2).
/// El BPM es metadato del estado: el demo no hace time-stretch del clip, así
/// que ambos suenan a la velocidad nativa sin artefactos de remuestreo.
///
/// Si el dispositivo rechaza el segundo stream (p. ej. un backend ALSA sin
/// `dmix`), el deck 2 se deja parado y sin pista en lugar de derribar el
/// daemon: el estado sigue teniendo dos decks y la UI puede cargarlo después.
fn start_demo(state: &AppState, backends: &DeckBackends) -> Result<usize, String> {
    let wav = AudioClip::from_path(DEMO_WAV)?;
    let first = open_demo_deck(&wav)?;
    backends
        .lock()
        .map_err(|_| "el gestor de backends está envenenado".to_string())?
        .insert(1, first);

    state.set_track(1, DEMO_WAV.to_string())?;
    state.set_playing(1, true)?;

    let mut active = 1usize;
    match open_demo_deck(&wav) {
        Ok(second) => {
            backends
                .lock()
                .map_err(|_| "el gestor de backends está envenenado".to_string())?
                .insert(2, second);
            state.set_track(2, DEMO_WAV.to_string())?;
            state.set_playing(2, true)?;
            state.set_bpm(2, 124.0)?;
            active += 1;
        }
        Err(error) => {
            eprintln!(
                "juicy-bridge demo: segundo stream no disponible ({error}); \
                 deck 2 queda parado, sin pista y a 128 BPM"
            );
        }
    }

    // Refleja en el snapshot que el motor de audio real está reproduciendo.
    state.set_audio_running(AudioConfig::default().sample_rate);

    eprintln!("juicy-bridge demo: {active} streams activos, deck 1 = {DEMO_WAV}");
    Ok(active)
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
