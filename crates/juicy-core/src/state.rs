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

/// Número de hotcues por deck (tipo Mixxx: 8 pads).
pub const HOTCUE_COUNT: usize = 8;

/// Valores por defecto de los campos nuevos, usados al deserializar snapshots
/// antiguos. Funciones (y no `Default`) para no depender del tamaño del array.
fn default_hotcues() -> [Option<u64>; HOTCUE_COUNT] {
    [None; HOTCUE_COUNT]
}

fn default_effects() -> [EffectState; 2] {
    [EffectState::default(), EffectState::default()]
}

/// Modo del filtro one-pole implementado en el callback de CPAL.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FilterMode {
    #[default]
    Lp,
    Hp,
}

impl FilterMode {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "lp" => Ok(Self::Lp),
            "hp" => Ok(Self::Hp),
            other => Err(format!("modo de filtro desconocido: {other} (lp|hp)")),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lp => "lp",
            Self::Hp => "hp",
        }
    }
}

fn default_recording() -> RecordingState {
    RecordingState::default()
}

/// Rango de un loop, en cuadros del sample_rate de configuración.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoopState {
    pub start: u64,
    pub end: u64,
}

/// Efecto disponible en una unidad FX (una por deck).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EffectKind {
    Filter,
    Echo,
    Reverb,
    Flanger,
}

impl EffectKind {
    /// Parsea el nombre del protocolo.
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "filter" => Ok(Self::Filter),
            "echo" => Ok(Self::Echo),
            "reverb" => Ok(Self::Reverb),
            "flanger" => Ok(Self::Flanger),
            other => Err(format!(
                "efecto desconocido: {other} (filter|echo|reverb|flanger)"
            )),
        }
    }

    /// Nombre usado en el protocolo y en el snapshot.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Filter => "filter",
            Self::Echo => "echo",
            Self::Reverb => "reverb",
            Self::Flanger => "flanger",
        }
    }
}

/// Estado de una unidad FX. `value` es el parámetro normalizado `[0, 1]`
/// (cutoff para `filter`, intensidad para el resto).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EffectState {
    #[serde(default)]
    pub effect: Option<EffectKind>,
    #[serde(default)]
    pub on: bool,
    #[serde(default)]
    pub value: Option<f64>,
    /// Modo del filtro one-pole (`"lp"` o `"hp"`); solo aplica a `filter`.
    #[serde(default)]
    pub mode: FilterMode,
}

impl Default for EffectState {
    fn default() -> Self {
        Self { effect: None, on: false, value: None, mode: FilterMode::Lp }
    }
}

/// Estado de la grabación de la salida master.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordingState {
    #[serde(default)]
    pub active: bool,
    /// Ruta del último archivo iniciado; se conserva tras `record_stop`.
    #[serde(default)]
    pub path: Option<String>,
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
    /// 8 pads de hotcue: `None` = libre, `Some(cuadro)` = punto guardado.
    #[serde(default = "default_hotcues")]
    pub hotcues: [Option<u64>; HOTCUE_COUNT],
    /// Loop activo del deck, en cuadros. En JSON se llama `loop` (`loop` es
    /// palabra reservada en Rust, de ahí el nombre interno `loop_range`).
    #[serde(default, rename = "loop")]
    pub loop_range: Option<LoopState>,
    /// Nivel RMS real de la salida por canal, medido por el callback de CPAL
    /// (`[izquierdo, derecho]`). No se deriva del BPM.
    #[serde(default)]
    pub vu: [f32; 2],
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
            hotcues: default_hotcues(),
            loop_range: None,
            vu: [0.0, 0.0],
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
    /// Unidad FX por deck: `effects[0]` → deck 1, `effects[1]` → deck 2.
    #[serde(default = "default_effects")]
    pub effects: [EffectState; 2],
    /// Grabación de la salida master.
    #[serde(default = "default_recording")]
    pub recording: RecordingState,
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
            #[serde(default = "default_effects")]
            effects: [EffectState; 2],
            #[serde(default = "default_recording")]
            recording: RecordingState,
        }

        let wire = Wire::deserialize(deserializer)?;
        Ok(Self {
            product: PRODUCT,
            decks: wire.decks,
            audio: wire.audio,
            crossfader: wire.crossfader,
            settings: wire.settings,
            effects: wire.effects,
            recording: wire.recording,
        })
    }
}

#[derive(Clone)]
struct Inner {
    decks: Vec<DeckState>,
    audio: String,
    crossfader: f64,
    settings: Settings,
    effects: [EffectState; 2],
    recording: RecordingState,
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
            effects: default_effects(),
            recording: RecordingState::default(),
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
                effects: default_effects(),
                recording: RecordingState::default(),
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
            effects: inner.effects,
            recording: inner.recording.clone(),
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

    /// Sample_rate de configuración del motor (`running@44100` → 44100).
    /// Sin motor en marcha se usa el de `AudioConfig::default()` (44100).
    pub fn sample_rate(&self) -> u32 {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner
            .audio
            .strip_prefix("running@")
            .and_then(|raw| raw.parse::<u32>().ok())
            .filter(|rate| *rate > 0)
            .unwrap_or(44_100)
    }

    /// Cuadros que dura un beat a un BPM y sample_rate dados.
    pub fn frames_per_beat(bpm: f64, sample_rate: u32) -> Option<u64> {
        if !bpm.is_finite() || !(MIN_BPM..=MAX_BPM).contains(&bpm) || sample_rate == 0 {
            return None;
        }
        Some((sample_rate as f64 * 60.0 / bpm).round().max(1.0) as u64)
    }

    /// Redondea una posición al beat más cercano (quantize de Mixxx).
    pub fn quantize_frames(frames: u64, bpm: f64, sample_rate: u32) -> u64 {
        match Self::frames_per_beat(bpm, sample_rate) {
            Some(beat) => ((frames as f64 / beat as f64).round() as u64).saturating_mul(beat),
            None => frames,
        }
    }

    /// Posición ya cuantizada según el ajuste `quantize` vigente.
    fn quantized_position(&self, frames: u64, bpm: f64) -> u64 {
        let quantize = self.inner.lock().unwrap_or_else(|e| e.into_inner()).settings.quantize;
        if quantize {
            Self::quantize_frames(frames, bpm, self.sample_rate())
        } else {
            frames
        }
    }

    /// Mueve el cursor del estado a `frames` (el puente mueve además el cursor
    /// real del backend). Devuelve la posición aplicada.
    pub fn set_position_frames(&self, id: u8, frames: u64) -> Result<u64, String> {
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let deck = inner
                .decks
                .iter_mut()
                .find(|d| d.id == id)
                .ok_or_else(|| format!("deck {id} inexistente"))?;
            deck.position_frames = frames;
        }
        self.events.emit(Event::DeckPositionChanged { deck: id, position_frames: frames });
        Ok(frames)
    }

    /// Hotcue: guarda la posición actual si el pad está libre; si ya tiene
    /// posición, salta a ella. Devuelve la posición guardada/o destino.
    pub fn hotcue(&self, id: u8, n: u8) -> Result<u64, String> {
        Self::validate_hotcue(n)?;
        let (position, bpm) = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let deck = inner
                .decks
                .iter()
                .find(|d| d.id == id)
                .ok_or_else(|| format!("deck {id} inexistente"))?;
            (deck.position_frames, deck.bpm)
        };
        let position = self.quantized_position(position, bpm);
        let (applied, jumped) = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let deck = inner
                .decks
                .iter_mut()
                .find(|d| d.id == id)
                .ok_or_else(|| format!("deck {id} inexistente"))?;
            match deck.hotcues[usize::from(n) - 1] {
                Some(saved) => {
                    deck.position_frames = saved;
                    (saved, true)
                }
                None => {
                    deck.hotcues[usize::from(n) - 1] = Some(position);
                    (position, false)
                }
            }
        };
        self.events.emit(Event::HotcueChanged { deck: id, n, position: Some(applied) });
        if jumped {
            self.events.emit(Event::DeckPositionChanged { deck: id, position_frames: applied });
        }
        Ok(applied)
    }

    /// Libera un pad de hotcue.
    pub fn hotcue_clear(&self, id: u8, n: u8) -> Result<(), String> {
        Self::validate_hotcue(n)?;
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let deck = inner
                .decks
                .iter_mut()
                .find(|d| d.id == id)
                .ok_or_else(|| format!("deck {id} inexistente"))?;
            deck.hotcues[usize::from(n) - 1] = None;
        }
        self.events.emit(Event::HotcueChanged { deck: id, n, position: None });
        Ok(())
    }

    fn validate_hotcue(n: u8) -> Result<(), String> {
        if n == 0 || usize::from(n) > HOTCUE_COUNT {
            Err(format!("hotcue n fuera de rango ({n}, permitido 1..={HOTCUE_COUNT})"))
        } else {
            Ok(())
        }
    }

    /// Crea un loop de 1, 2, 4 u 8 beats desde la posición actual. El inicio
    /// se cuantiza si `settings.quantize` está activo.
    pub fn set_loop(&self, id: u8, beats: u64) -> Result<LoopState, String> {
        if !matches!(beats, 1 | 2 | 4 | 8) {
            return Err(format!("beats de loop inválido: {beats} (1|2|4|8)"));
        }
        let (position, bpm) = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let deck = inner
                .decks
                .iter()
                .find(|d| d.id == id)
                .ok_or_else(|| format!("deck {id} inexistente"))?;
            (deck.position_frames, deck.bpm)
        };
        let start = self.quantized_position(position, bpm);
        let beat = Self::frames_per_beat(bpm, self.sample_rate())
            .ok_or_else(|| format!("bpm {bpm} no permite calcular el loop"))?;
        let span = beat.saturating_mul(beats);
        let loop_state = LoopState { start, end: start.saturating_add(span) };
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let deck = inner
                .decks
                .iter_mut()
                .find(|d| d.id == id)
                .ok_or_else(|| format!("deck {id} inexistente"))?;
            deck.loop_range = Some(loop_state);
            deck.position_frames = start;
        }
        self.events.emit(Event::LoopChanged { deck: id, loop_range: Some(loop_state) });
        self.events.emit(Event::DeckPositionChanged { deck: id, position_frames: start });
        Ok(loop_state)
    }

    /// Desactiva el loop del deck sin mover el cursor.
    pub fn loop_exit(&self, id: u8) -> Result<(), String> {
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let deck = inner
                .decks
                .iter_mut()
                .find(|d| d.id == id)
                .ok_or_else(|| format!("deck {id} inexistente"))?;
            deck.loop_range = None;
        }
        self.events.emit(Event::LoopChanged { deck: id, loop_range: None });
        Ok(())
    }

    /// Reloop: vuelve al inicio del loop y lo reactiva. Devuelve ese inicio.
    pub fn reloop(&self, id: u8) -> Result<u64, String> {
        let loop_state = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let deck = inner
                .decks
                .iter()
                .find(|d| d.id == id)
                .ok_or_else(|| format!("deck {id} inexistente"))?;
            deck.loop_range.ok_or_else(|| format!("deck {id} no tiene loop activo"))?
        };
        self.set_position_frames(id, loop_state.start)?;
        self.events.emit(Event::LoopChanged { deck: id, loop_range: Some(loop_state) });
        Ok(loop_state.start)
    }

    /// Configura una unidad FX (`1` → deck 1, `2` → deck 2).
    pub fn set_effect(
        &self,
        unit: u8,
        effect: Option<EffectKind>,
        on: bool,
        value: Option<f64>,
        mode: Option<&str>,
    ) -> Result<EffectState, String> {
        Self::validate_fx_unit(unit)?;
        if let Some(value) = value {
            Self::validate_unit_value(value, "value")?;
        }
        let mode = match mode {
            Some(raw) => FilterMode::parse(raw)?,
            None => FilterMode::Lp,
        };
        let state = EffectState { effect, on: on && effect.is_some(), value, mode };
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.effects[usize::from(unit) - 1] = state;
        }
        self.events.emit(Event::EffectChanged { unit, state });
        Ok(state)
    }

    /// Deja una unidad FX en su estado neutral.
    pub fn clear_effect(&self, unit: u8) -> Result<(), String> {
        Self::validate_fx_unit(unit)?;
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.effects[usize::from(unit) - 1] = EffectState::default();
        }
        self.events.emit(Event::EffectChanged { unit, state: EffectState::default() });
        Ok(())
    }

    fn validate_fx_unit(unit: u8) -> Result<(), String> {
        if !(1..=2).contains(&unit) {
            Err(format!("unidad FX fuera de rango: {unit} (1|2)"))
        } else {
            Ok(())
        }
    }

    fn validate_unit_value(value: f64, name: &str) -> Result<(), String> {
        if !value.is_finite() || !(0.0..=1.0).contains(&value) {
            return Err(format!("{name} {value} fuera de rango (0..=1)"));
        }
        Ok(())
    }

    /// Refleja el estado de la grabación del master en el snapshot.
    pub fn set_recording(&self, active: bool, path: Option<String>) {
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.recording = RecordingState { active, path: path.clone() };
        }
        self.events.emit(Event::RecordingChanged { active, path });
    }

    /// Refleja el nivel RMS medido por el backend CPAL en el snapshot, sin
    /// emitir eventos: el VU cambia en cada callback y no debe generar un push
    /// por sí mismo. Los valores no finitos se convierten en silencio.
    pub fn set_vu(&self, id: u8, vu: [f32; 2]) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(deck) = inner.decks.iter_mut().find(|deck| deck.id == id) {
            deck.vu = vu.map(|value| if value.is_finite() { value.max(0.0) } else { 0.0 });
        }
    }

    /// Iguala el BPM del deck al del otro deck (en un par de 2 decks, a su
    /// contraparte; con más decks, al primero que no sea él mismo) y devuelve
    /// la posición de fase destino (cuantizada si `quantize` está activo).
    pub fn sync(&self, id: u8) -> Result<u64, String> {
        let (bpm, position) = {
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
            (other.bpm, other.position_frames)
        };
        // `set_bpm` valida el rango y emite `DeckBpmChanged`.
        self.set_bpm(id, bpm)?;
        let position = self.quantized_position(position, bpm);
        self.events.emit(Event::DeckSynced { deck: id, bpm });
        Ok(position)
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
            r#"{"product":"juicy-spicy","decks":[{"id":1,"bpm":128.0,"playing":false,"track":null,"gain":1.0,"eq":{"low":1.0,"mid":1.0,"high":1.0},"position_frames":0,"hotcues":[null,null,null,null,null,null,null,null],"loop":null,"vu":[0.0,0.0]}],"audio":"stopped","crossfader":0.5,"settings":{"bridge_host":"127.0.0.1","bridge_port":8787,"audio_latency_ms":20,"theme_seed":null,"last_project":null,"quantize":true,"autoplay":false,"vinyl_mode":false},"effects":[{"effect":null,"on":false,"value":null,"mode":"lp"},{"effect":null,"on":false,"value":null,"mode":"lp"}],"recording":{"active":false,"path":null}}"#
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
        assert_eq!(snapshot.decks[0].hotcues, default_hotcues());
        assert_eq!(snapshot.decks[0].loop_range, None);
        assert_eq!(snapshot.decks[0].vu, [0.0, 0.0]);
        assert_eq!(snapshot.effects, default_effects());
        assert_eq!(snapshot.recording, RecordingState::default());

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

    #[test]
    fn quantize_rounds_to_the_nearest_beat() {
        // 128 BPM a 44.1 kHz → 20 671.875 ≈ 20 672 cuadros por beat.
        let beat = AppState::frames_per_beat(128.0, 44_100).unwrap();
        assert_eq!(beat, 20_672);
        assert_eq!(AppState::quantize_frames(beat + 10, 128.0, 44_100), beat);
        assert_eq!(AppState::quantize_frames(beat * 3 - 10, 128.0, 44_100), beat * 3);
        assert_eq!(AppState::quantize_frames(999, 0.0, 44_100), 999);
    }

    #[test]
    fn hotcues_store_jump_and_clear() {
        let state = AppState::new();
        let mut settings = Settings::default();
        settings.quantize = false;
        state.set_settings(settings).unwrap();
        state.set_position_frames(1, 12_345).unwrap();

        assert_eq!(state.hotcue(1, 3).unwrap(), 12_345);
        assert_eq!(state.snapshot().decks[0].hotcues[2], Some(12_345));

        state.set_position_frames(1, 99).unwrap();
        assert_eq!(state.hotcue(1, 3).unwrap(), 12_345);
        assert_eq!(state.snapshot().decks[0].position_frames, 12_345);

        state.hotcue_clear(1, 3).unwrap();
        assert_eq!(state.snapshot().decks[0].hotcues[2], None);
        assert!(state.hotcue(1, 0).is_err());
        assert!(state.hotcue(1, 9).is_err());
        assert!(state.hotcue(9, 1).is_err());
        assert!(state.hotcue_clear(1, 9).is_err());
    }

    #[test]
    fn loops_are_measured_in_beats_and_can_exit_and_reloop() {
        let state = AppState::new();
        let mut settings = Settings::default();
        settings.quantize = false;
        state.set_settings(settings).unwrap();
        state.set_bpm(1, 120.0).unwrap(); // 22 050 cuadros por beat

        let four = state.set_loop(1, 4).unwrap();
        assert_eq!(four.start, 0);
        assert_eq!(four.end, 22_050 * 4);
        assert_eq!(state.snapshot().decks[0].loop_range, Some(four));

        state.set_position_frames(1, 1_000).unwrap();
        assert_eq!(state.reloop(1).unwrap(), 0);
        assert_eq!(state.snapshot().decks[0].position_frames, 0);

        state.loop_exit(1).unwrap();
        assert_eq!(state.snapshot().decks[0].loop_range, None);
        assert!(state.reloop(1).is_err());
        for invalid in [0, 3, 5, 16] {
            assert!(state.set_loop(1, invalid).is_err());
        }
        assert_eq!(state.set_loop(1, 8).unwrap().end, 22_050 * 8);
    }

    #[test]
    fn effects_are_per_unit_and_validate_their_params() {
        let state = AppState::new();
        let fx = state
            .set_effect(1, Some(EffectKind::Filter), true, Some(0.25), Some("hp"))
            .unwrap();
        assert_eq!(fx.effect, Some(EffectKind::Filter));
        assert!(fx.on);
        assert_eq!(fx.value, Some(0.25));
        assert_eq!(fx.mode, FilterMode::Hp);
        assert_eq!(state.snapshot().effects[0], fx);
        assert_eq!(state.snapshot().effects[1], EffectState::default());

        // `effect: null` nunca deja una unidad encendida.
        let off = state.set_effect(1, None, true, None, None).unwrap();
        assert!(!off.on);
        state.clear_effect(1).unwrap();
        assert_eq!(state.snapshot().effects[0], EffectState::default());
        assert_eq!(EffectKind::parse("flanger").unwrap(), EffectKind::Flanger);
        assert!(EffectKind::parse("bass").is_err());
        assert!(state.set_effect(3, None, false, None, None).is_err());
        assert!(state.set_effect(1, None, false, Some(1.5), None).is_err());
        assert!(state.set_effect(1, None, false, None, Some("bandpass")).is_err());
        assert!(state.clear_effect(0).is_err());
    }

    #[test]
    fn recording_state_is_serialized() {
        let state = AppState::new();
        state.set_recording(true, Some("/tmp/juicy-spicy-20261129T000000.wav".into()));
        let snap = state.snapshot();
        assert!(snap.recording.active);
        assert_eq!(
            snap.recording.path.as_deref(),
            Some("/tmp/juicy-spicy-20261129T000000.wav")
        );
        let json = serde_json::to_value(&snap).unwrap();
        assert_eq!(json["recording"]["active"], true);
        assert!(json["recording"]["path"].as_str().unwrap().ends_with(".wav"));
    }

    #[test]
    fn vu_is_per_deck_sanitized_and_does_not_emit_events() {
        let state = AppState::with_decks(2);
        let seen = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&seen);
        state.events().subscribe(move |_| {
            sink.fetch_add(1, Ordering::SeqCst);
        });

        state.set_vu(1, [0.5, 0.25]);
        state.set_vu(2, [f32::NAN, -1.0]);
        state.set_vu(9, [1.0, 1.0]); // deck inexistente: se ignora

        let snap = state.snapshot();
        assert_eq!(snap.decks[0].vu, [0.5, 0.25]);
        assert_eq!(snap.decks[1].vu, [0.0, 0.0]);
        assert_eq!(seen.load(Ordering::SeqCst), 0, "el VU no genera eventos");
        let json = serde_json::to_value(&snap).unwrap();
        assert_eq!(json["decks"][0]["vu"][1], 0.25);
    }

    #[test]
    fn sync_aligns_phase_quantized_when_requested() {
        let state = AppState::with_decks(2);
        state.set_bpm(2, 120.0).unwrap(); // 22 050 cuadros por beat
        state.set_position_frames(2, 22_100).unwrap(); // a 50 del beat 1

        // Con quantize (por defecto) la fase destino cae en el beat.
        assert_eq!(state.sync(1).unwrap(), 22_050);
        assert_eq!(state.snapshot().decks[0].bpm, 120.0);

        let mut settings = state.settings();
        settings.quantize = false;
        state.set_settings(settings).unwrap();
        assert_eq!(state.sync(1).unwrap(), 22_100);
    }
}
