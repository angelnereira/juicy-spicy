pub mod audio;
pub mod controller;
pub mod event;
pub mod recording;
pub mod settings;
pub mod state;

pub use audio::{AudioBackend, AudioConfig, AudioEngine, AudioStatus};
pub use controller::{ControlAction, ControllerMapping, MidiMessage, MinimalMapping};
pub use event::{Event, EventBus};
pub use recording::{recording_path, recordings_dir, RECORDINGS_DIR_ENV};
pub use settings::Settings;
pub use state::{
    AppState, DeckState, EffectKind, EffectState, EqBand, EqState, FilterMode, LoopState,
    RecordingState, StateSnapshot, DEFAULT_BPM, HOTCUE_COUNT, MAX_BPM, MIN_BPM,
};

/// Estado agregado del producto, expuesto también al servidor MCP.
#[derive(Clone, Debug, PartialEq)]
pub struct JuicyState {
    pub product: &'static str,
    pub decks: u8,
    pub audio: AudioStatus,
}

impl Default for JuicyState {
    fn default() -> Self {
        Self {
            product: "juicy-spicy",
            decks: 2,
            audio: AudioStatus::Stopped,
        }
    }
}
