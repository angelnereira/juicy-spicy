pub mod audio;
pub mod controller;
pub mod event;

pub use audio::{AudioBackend, AudioConfig, AudioEngine, AudioStatus};
pub use controller::{ControlAction, ControllerMapping, MidiMessage, MinimalMapping};
pub use event::{Event, EventBus};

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
