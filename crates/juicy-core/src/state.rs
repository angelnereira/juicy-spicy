//! Estado agregado del producto con mutabilidad interior y eventos.
//!
//! `AppState` es el contrato compartido por los adaptadores (bridge, MCP, TUI):
//! todos comparten el mismo `Arc<Mutex<_>>` y el mismo `EventBus`.

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::{Event, EventBus, Settings};

/// BPM asignado a un deck recién creado.
pub const DEFAULT_BPM: f64 = 128.0;
/// Límite inferior de BPM, inclusive.
pub const MIN_BPM: f64 = 60.0;
/// Límite superior de BPM, inclusive.
pub const MAX_BPM: f64 = 200.0;

const PRODUCT: &str = "juicy-spicy";
const AUDIO_STOPPED: &str = "stopped";

/// Valor neutral de ganancia/EQ (senal sin atenuar).
const fn default_unit() -> f64 {
    1.0
}

/// Centro del crossfader: ambos decks a igual volumen.
const fn default_crossfader() -> f64 {
    0.5
}

fn default_audio() -> String {
    AUDIO_STOPPED.to_string()
}

/// Banda de ecualización de un deck, tal como la expone el protocolo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EqBand {
    Low,
    Mid,
    High,
}

impl EqBand {
    /// Parsea la banda del protocolo (`low`, `mid` o `high`).
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "low" => Ok(Self::Low),
            "mid" => Ok(Self::Mid),
            "high" => Ok(Self::High),
            other => Err(format!("banda EQ desconocida: {other} (low|mid|high)")),
        }
    }

    /// Nombre usado en el protocolo y en el JSON del snapshot.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Mid => "mid",
            Self::High => "high",
        }
    }
}

/// Tres bandas de EQ normalizadas a `[0, 1]`; `1.0` es neutral.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EqState {
    #[serde(default = "default_unit")]
    pub low: f64,
    #[serde(default = "default_unit")]
    pub mid: f64,
    #[serde(default = "default_unit")]
    pub high: f64,
}

impl Default for EqState {
    fn default() -> Self {
        Self { low: default_unit(), mid: default_unit(), high: default_unit() }
    }
}

impl EqState {
    fn set(&mut self, band: EqBand, value: f64) {
        match band {
            EqBand::Low => self.low = value,
            EqBand::Mid => self.mid = value,
            EqBand::High => self.high = value,
        }
    }
}

/// Estado de un deck. Se serializa tal cual al JSON del contrato.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeckState {
    pub id: u8,
    pub bpm: f64,
    pub playing: bool,
    pub track: Option<String>,
    /// Ganancia lineal del deck en `[0, 1]` (por defecto `1.0`).
    #[serde(default = "default_unit")]
    pub gain: f64,
    /// EQ de tres bandas en `[0, 1]` (por defecto neutral).
    #[serde(default)]
    pub eq: EqState,
    /// Cursor en cuadros; `cue` lo devuelve a 0.
    #[serde(default)]
    pub position_frames: u64,
}

impl DeckState {
    /// Crea un deck detenido, sin pista y con `DEFAULT_BPM`.
    pub fn new(id: u8) -> Self {
        Self {
            id,
            bpm: DEFAULT_BPM,
            playing: false,
            track: None,
            gain: default_unit(),
            eq: EqState::default(),
            position_frames: 0,
        }
    }
}

/// Copia inmutable del estado, lista para serializar.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StateSnapshot {
    pub product: &'static str,
    pub decks: Vec<DeckState>,
    pub audio: String,
    /// Crossfader global en `[0, 1]` (por defecto `0.5`, centro).
    pub crossfader: f64,
    /// Preferencias persistentes (por defecto si faltan en un snapshot viejo).
    #[serde(default)]
    pub settings: Settings,
}

/// Deserialización compatible con snapshots anteriores: los campos nuevos
/// (`crossfader`, `settings` y los de cada deck) usan su valor por defecto
/// si faltan.
/// `product` es una constante del contrato, no un dato del snapshot.
impl<'de> Deserialize<'de> for StateSnapshot {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct Wire {
            #[serde(default)]
            decks: Vec<DeckState>,
            #[serde(default = "default_audio")]
            audio: String,
            #[serde(default = "default_crossfader")]
            crossfader: f64,
            #[serde(default)]
            settings: Settings,
        }

        let wire = Wire::deserialize(deserializer)?;
        Ok(Self {
            product: PRODUCT,
            decks: wire.decks,
            audio: wire.audio,
            crossfader: wire.crossfader,
            settings: wire.settings,
        })
    }
}

#[derive(Clone)]
struct Inner {
    decks: Vec<DeckState>,
    audio: String,
    crossfader: f64,
    settings: Settings,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            // El contrato expone un snapshot con el deck 1 en 128 BPM.
            decks: vec![DeckState::new(1)],
            audio: AUDIO_STOPPED.to_string(),
            crossfader: default_crossfader(),
            // El daemon carga el archivo al arrancar; aquí no hay E/S.
            settings: Settings::default(),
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
                crossfader: default_crossfader(),
                settings: Settings::default(),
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
            crossfader: inner.crossfader,
            settings: inner.settings.clone(),
        }
    }

    /// Bus de eventos compartido; `subscribe` recibe los cambios de estado.
    pub fn events(&self) -> &EventBus {
        self.events.as_ref()
    }

    /// Valida un control normalizado en `[0, 1]`.
    fn validate_unit(value: f64, name: &str) -> Result<(), String> {
        if !value.is_finite() || !(0.0..=1.0).contains(&value) {
            return Err(format!("{name} {value} fuera de rango (0..=1)"));
        }
        Ok(())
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

    /// Ganancia del deck en `[0, 1]`.
    pub fn set_gain(&self, id: u8, value: f64) -> Result<(), String> {
        Self::validate_unit(value, "gain")?;
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let deck = inner
                .decks
                .iter_mut()
                .find(|d| d.id == id)
                .ok_or_else(|| format!("deck {id} inexistente"))?;
            deck.gain = value;
        }
        self.events.emit(Event::DeckGainChanged { deck: id, value });
        Ok(())
    }

    /// Banda de EQ del deck en `[0, 1]`.
    pub fn set_eq(&self, id: u8, band: EqBand, value: f64) -> Result<(), String> {
        Self::validate_unit(value, "eq")?;
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let deck = inner
                .decks
                .iter_mut()
                .find(|d| d.id == id)
                .ok_or_else(|| format!("deck {id} inexistente"))?;
            deck.eq.set(band, value);
        }
        self.events.emit(Event::DeckEqChanged { deck: id, band, value });
        Ok(())
    }

    /// Crossfader global en `[0, 1]`; `0.5` es el centro.
    pub fn set_crossfader(&self, value: f64) -> Result<(), String> {
        Self::validate_unit(value, "crossfader")?;
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.crossfader = value;
        }
        self.events.emit(Event::CrossfaderChanged { value });
        Ok(())
    }

    /// Copia de las preferencias persistentes actuales.
    pub fn settings(&self) -> Settings {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings
            .clone()
    }

    /// Reemplaza las preferencias en memoria y emite `SettingsChanged`.
    /// La persistencia en disco la hace quien llama (`Settings::save`).
    pub fn set_settings(&self, settings: Settings) -> Result<(), String> {
        settings.validate()?;
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.settings = settings.clone();
        }
        self.events.emit(Event::SettingsChanged { settings });
        Ok(())
    }

    /// Vuelve al inicio de la pista (`position_frames = 0`).
    ///
    /// Elección documentada: NO cambia `playing`. En Mixxx, `cue` mientras se
    /// reproduce salta al punto de cue y la reproducción continúa; el cliente
    /// puede enviar `pause` por separado si quiere detener el deck.
    pub fn cue(&self, id: u8) -> Result<(), String> {
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let deck = inner
                .decks
                .iter_mut()
                .find(|d| d.id == id)
                .ok_or_else(|| format!("deck {id} inexistente"))?;
            deck.position_frames = 0;
        }
        self.events.emit(Event::DeckCued { deck: id, position_frames: 0 });
        Ok(())
    }

    /// Iguala el BPM del deck al del otro deck (en un par de 2 decks, a su
    /// contraparte; con más decks, al primero que no sea él mismo).
    pub fn sync(&self, id: u8) -> Result<(), String> {
        let bpm = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let target = inner
                .decks
                .iter()
                .find(|d| d.id == id)
                .ok_or_else(|| format!("deck {id} inexistente"))?;
            let other = inner
                .decks
                .iter()
                .find(|d| d.id != target.id)
                .ok_or_else(|| "sync requiere al menos dos decks".to_string())?;
            other.bpm
        };
        // `set_bpm` valida el rango y emite `DeckBpmChanged`.
        self.set_bpm(id, bpm)?;
        self.events.emit(Event::DeckSynced { deck: id, bpm });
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
            r#"{"product":"juicy-spicy","decks":[{"id":1,"bpm":128.0,"playing":false,"track":null,"gain":1.0,"eq":{"low":1.0,"mid":1.0,"high":1.0},"position_frames":0}],"audio":"stopped","crossfader":0.5,"settings":{"bridge_host":"127.0.0.1","bridge_port":8787,"audio_latency_ms":20,"theme_seed":null,"last_project":null,"quantize":true,"autoplay":false,"vinyl_mode":false}}"#
        );
    }

    #[test]
    fn old_snapshots_deserialize_with_defaults() {
        let old = r#"{"product":"juicy-spicy","decks":[{"id":1,"bpm":128.0,"playing":false,"track":null}],"audio":"stopped"}"#;
        let snapshot: StateSnapshot = serde_json::from_str(old).unwrap();
        assert_eq!(snapshot.crossfader, 0.5);
        assert_eq!(snapshot.decks[0].gain, 1.0);
        assert_eq!(snapshot.decks[0].eq, EqState::default());
        assert_eq!(snapshot.decks[0].position_frames, 0);

        // Un snapshot sin `decks`/`audio` tampoco rompe.
        let minimal: StateSnapshot = serde_json::from_str("{}").unwrap();
        assert!(minimal.decks.is_empty());
        assert_eq!(minimal.audio, "stopped");
        assert_eq!(minimal.settings, Settings::default());
    }

    #[test]
    fn settings_are_shared_and_emitted() {
        let state = AppState::with_decks(2);
        let clone = state.clone();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        state.events().subscribe(move |event| sink.lock().unwrap().push(event.clone()));

        let mut settings = Settings::default();
        settings.bridge_port = 9001;
        settings.last_project = Some("projects/demo.jsmx".to_string());
        clone.set_settings(settings.clone()).unwrap();

        assert_eq!(state.settings(), settings);
        assert_eq!(state.snapshot().settings, settings);
        assert_eq!(
            seen.lock().unwrap().as_slice(),
            &[Event::SettingsChanged { settings: settings.clone() }]
        );

        settings.bridge_port = 0;
        assert!(state.set_settings(settings).is_err());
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
        let snap = state.snapshot();
        assert_eq!(snap.decks.len(), 2);
        assert_eq!(snap.decks[0].id, 1);
        assert_eq!(snap.decks[1].id, 2);
        assert!(state.set_bpm(2, 132.5).is_ok());
    }

    #[test]
    fn mixxx_controls_validate_and_emit_events() {
        let state = AppState::with_decks(2);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        state.events().subscribe(move |event| sink.lock().unwrap().push(event.clone()));

        state.set_gain(1, 0.75).unwrap();
        state.set_eq(1, EqBand::Low, 0.25).unwrap();
        state.set_eq(1, EqBand::Mid, 0.5).unwrap();
        state.set_eq(1, EqBand::High, 1.0).unwrap();
        state.set_crossfader(0.4).unwrap();

        let snap = state.snapshot();
        assert_eq!(snap.decks[0].gain, 0.75);
        assert_eq!(snap.decks[0].eq.low, 0.25);
        assert_eq!(snap.decks[0].eq.mid, 0.5);
        assert_eq!(snap.decks[0].eq.high, 1.0);
        // Cada deck conserva sus propios controles.
        assert_eq!(snap.decks[1].gain, 1.0);
        assert_eq!(snap.decks[1].eq, EqState::default());
        assert_eq!(snap.crossfader, 0.4);

        let events = seen.lock().unwrap();
        assert_eq!(events.len(), 5);
        assert_eq!(events[0], Event::DeckGainChanged { deck: 1, value: 0.75 });
        assert_eq!(events[1], Event::DeckEqChanged { deck: 1, band: EqBand::Low, value: 0.25 });
        assert_eq!(events[4], Event::CrossfaderChanged { value: 0.4 });
    }

    #[test]
    fn unit_controls_reject_out_of_range_and_bad_deck() {
        let state = AppState::new();
        assert!(state.set_gain(1, -0.01).is_err());
        assert!(state.set_gain(1, 1.01).is_err());
        assert!(state.set_gain(1, f64::NAN).is_err());
        assert!(state.set_gain(2, 0.5).is_err());
        assert!(state.set_eq(1, EqBand::High, 2.0).is_err());
        assert!(state.set_crossfader(-1.0).is_err());
        assert!(state.set_crossfader(f64::INFINITY).is_err());
        assert_eq!(EqBand::parse("bass").unwrap_err(), "banda EQ desconocida: bass (low|mid|high)");
        assert_eq!(EqBand::Mid.as_str(), "mid");
    }

    #[test]
    fn cue_resets_position_without_stopping_playback() {
        let state = AppState::new();
        state.set_playing(1, true).unwrap();
        state.inner.lock().unwrap().decks[0].position_frames = 1_234;

        state.cue(1).unwrap();
        let snap = state.snapshot();
        assert_eq!(snap.decks[0].position_frames, 0);
        assert!(snap.decks[0].playing, "cue no debe cambiar `playing`");
        assert!(state.cue(9).is_err());
    }

    #[test]
    fn sync_copies_the_other_decks_bpm() {
        let state = AppState::with_decks(2);
        state.set_bpm(2, 124.0).unwrap();
        state.sync(1).unwrap();
        assert_eq!(state.snapshot().decks[0].bpm, 124.0);
        assert_eq!(state.snapshot().decks[1].bpm, 124.0);

        state.set_bpm(1, 132.0).unwrap();
        state.sync(2).unwrap();
        assert_eq!(state.snapshot().decks[1].bpm, 132.0);

        let single = AppState::new();
        assert!(single.sync(1).unwrap_err().contains("al menos dos decks"));
        assert!(state.sync(3).is_err());
    }
}
