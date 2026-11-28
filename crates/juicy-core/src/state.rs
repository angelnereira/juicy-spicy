//! Estado agregado del producto con mutabilidad interior y eventos.
//!
//! `AppState` es el contrato compartido por los adaptadores (bridge, MCP, TUI):
//! todos comparten el mismo `Arc<Mutex<_>>` y el mismo `EventBus`.

use std::sync::{Arc, Mutex};

use serde::Serialize;

use crate::{Event, EventBus};

/// BPM asignado a un deck recién creado.
pub const DEFAULT_BPM: f64 = 128.0;
/// Límite inferior de BPM, inclusive.
pub const MIN_BPM: f64 = 60.0;
/// Límite superior de BPM, inclusive.
pub const MAX_BPM: f64 = 200.0;

const PRODUCT: &str = "juicy-spicy";
const AUDIO_STOPPED: &str = "stopped";

/// Estado de un deck. Se serializa tal cual al JSON del contrato.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DeckState {
    pub id: u8,
    pub bpm: f64,
    pub playing: bool,
    pub track: Option<String>,
}

impl DeckState {
    /// Crea un deck detenido, sin pista y con `DEFAULT_BPM`.
    pub fn new(id: u8) -> Self {
        Self { id, bpm: DEFAULT_BPM, playing: false, track: None }
    }
}

/// Copia inmutable del estado, lista para serializar.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StateSnapshot {
    pub product: &'static str,
    pub decks: Vec<DeckState>,
    pub audio: String,
}

#[derive(Clone)]
struct Inner {
    decks: Vec<DeckState>,
    audio: String,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            // El contrato expone un snapshot con el deck 1 en 128 BPM.
            decks: vec![DeckState::new(1)],
            audio: AUDIO_STOPPED.to_string(),
        }
    }
}

/// Estado compartido del producto: `Clone` comparte los mismos datos.
#[derive(Clone, Default)]
pub struct AppState {
    inner: Arc<Mutex<Inner>>,
    events: Arc<EventBus>,
}

impl AppState {
    /// Estado inicial: un deck (id 1, 128 BPM) y audio `stopped`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Variante explícita con `count` decks (ids `1..=count`).
    /// `with_decks(1)` es equivalente a `new()`.
    pub fn with_decks(count: u8) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                decks: (1..=count).map(DeckState::new).collect(),
                audio: AUDIO_STOPPED.to_string(),
            })),
            events: Arc::new(EventBus::new()),
        }
    }

    /// Copia consistente del estado actual.
    pub fn snapshot(&self) -> StateSnapshot {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        StateSnapshot {
            product: PRODUCT,
            decks: inner.decks.clone(),
            audio: inner.audio.clone(),
        }
    }

    /// Bus de eventos compartido; `subscribe` recibe los cambios de estado.
    pub fn events(&self) -> &EventBus {
        self.events.as_ref()
    }

    /// Ajusta el BPM en `[60, 200]` de un deck existente.
    pub fn set_bpm(&self, id: u8, bpm: f64) -> Result<(), String> {
        if !bpm.is_finite() || !(MIN_BPM..=MAX_BPM).contains(&bpm) {
            return Err(format!("bpm {bpm} fuera de rango ({MIN_BPM}..={MAX_BPM})"));
        }
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let deck = inner
                .decks
                .iter_mut()
                .find(|d| d.id == id)
                .ok_or_else(|| format!("deck {id} inexistente"))?;
            deck.bpm = bpm;
        }
        self.events.emit(Event::DeckBpmChanged { deck: id, bpm });
        Ok(())
    }

    /// Inicia o detiene la reproducción de un deck existente.
    pub fn set_playing(&self, id: u8, playing: bool) -> Result<(), String> {
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let deck = inner
                .decks
                .iter_mut()
                .find(|d| d.id == id)
                .ok_or_else(|| format!("deck {id} inexistente"))?;
            deck.playing = playing;
        }
        self.events.emit(Event::DeckPlaybackChanged { deck: id, playing });
        Ok(())
    }

    /// Asigna la ruta de la pista de un deck existente.
    pub fn set_track(&self, id: u8, path: String) -> Result<(), String> {
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let deck = inner
                .decks
                .iter_mut()
                .find(|d| d.id == id)
                .ok_or_else(|| format!("deck {id} inexistente"))?;
            deck.track = Some(path.clone());
        }
        self.events.emit(Event::DeckTrackChanged { deck: id, path });
        Ok(())
    }

    /// Fija la representación textual del audio (`"stopped"` o `"running@<hz>"`)
    /// y emite el evento de audio correspondiente.
    pub fn set_audio(&self, audio: String) {
        let sample_rate = audio
            .strip_prefix("running@")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0);
        let stopped = audio == AUDIO_STOPPED;
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.audio = audio;
        }
        if stopped {
            self.events.emit(Event::AudioStopped);
        } else {
            self.events.emit(Event::AudioStarted { sample_rate });
        }
    }

    /// Atajo tipado para audio en ejecución.
    pub fn set_audio_running(&self, sample_rate: u32) {
        self.set_audio(format!("running@{sample_rate}"));
    }

    /// Atajo tipado para audio detenido.
    pub fn set_audio_stopped(&self) {
        self.set_audio(AUDIO_STOPPED.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn snapshot_matches_contract_json() {
        let json = serde_json::to_string(&AppState::new().snapshot()).unwrap();
        assert_eq!(
            json,
            r#"{"product":"juicy-spicy","decks":[{"id":1,"bpm":128.0,"playing":false,"track":null}],"audio":"stopped"}"#
        );
    }

    #[test]
    fn bpm_is_bounded_and_deck_must_exist() {
        let state = AppState::new();
        assert!(state.set_bpm(1, 60.0).is_ok());
        assert!(state.set_bpm(1, 200.0).is_ok());
        assert!(state.set_bpm(1, 59.9).is_err());
        assert!(state.set_bpm(1, 200.1).is_err());
        assert!(state.set_bpm(1, f64::NAN).is_err());
        assert!(state.set_bpm(2, 128.0).is_err());
        assert_eq!(state.snapshot().decks[0].bpm, 200.0);
    }

    #[test]
    fn mutations_are_shared_between_clones_and_emit_events() {
        let state = AppState::new();
        let clone = state.clone();
        let changes = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&changes);
        state.events().subscribe(move |_| {
            sink.fetch_add(1, Ordering::SeqCst);
        });

        clone.set_playing(1, true).unwrap();
        clone.set_track(1, "/tmp/demo.wav".into()).unwrap();
        clone.set_bpm(1, 140.0).unwrap();
        clone.set_audio_running(44_100);

        let snap = state.snapshot();
        assert!(snap.decks[0].playing);
        assert_eq!(snap.decks[0].track.as_deref(), Some("/tmp/demo.wav"));
        assert_eq!(snap.decks[0].bpm, 140.0);
        assert_eq!(snap.audio, "running@44100");
        assert_eq!(changes.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn with_decks_supports_multiple_decks() {
        let state = AppState::with_decks(2);
        assert_eq!(state.snapshot().decks.len(), 2);
        assert!(state.set_bpm(2, 132.5).is_ok());
    }
}
