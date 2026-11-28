use std::sync::{Arc, Mutex};

use crate::state::EqBand;

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    DeckBpmChanged { deck: u8, bpm: f64 },
    DeckPlaybackChanged { deck: u8, playing: bool },
    /// Emitido por `AppState::set_track` al cargar/cambiar la pista de un deck.
    DeckTrackChanged { deck: u8, path: String },
    /// Ganancia de un deck, normalizada a `[0, 1]`.
    DeckGainChanged { deck: u8, value: f64 },
    /// Banda de EQ de un deck, normalizada a `[0, 1]`.
    DeckEqChanged { deck: u8, band: EqBand, value: f64 },
    /// Crossfader global, normalizado a `[0, 1]` (0.5 = centro).
    CrossfaderChanged { value: f64 },
    /// `cue`: el cursor vuelve al cuadro 0; `playing` no se modifica.
    DeckCued { deck: u8, position_frames: u64 },
    /// `sync`: el BPM del deck se igualó al del otro deck.
    DeckSynced { deck: u8, bpm: f64 },
    /// Preferencias persistentes actualizadas.
    SettingsChanged { settings: crate::Settings },
    ControllerConnected { name: String },
    ControllerDisconnected { name: String },
    AudioStarted { sample_rate: u32 },
    AudioStopped,
}

type Listener = Box<dyn Fn(&Event) + Send + Sync>;

#[derive(Clone, Default)]
pub struct EventBus {
    listeners: Arc<Mutex<Vec<Listener>>>,
}

impl EventBus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn subscribe<F>(&self, listener: F)
    where
        F: Fn(&Event) + Send + Sync + 'static,
    {
        if let Ok(mut listeners) = self.listeners.lock() {
            listeners.push(Box::new(listener));
        }
    }

    pub fn emit(&self, event: Event) {
        if let Ok(listeners) = self.listeners.lock() {
            for listener in listeners.iter() {
                listener(&event);
            }
        }
    }

    pub fn listener_count(&self) -> usize {
        self.listeners.lock().map(|l| l.len()).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_to_subscribers() {
        let bus = EventBus::new();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        bus.subscribe(move |e| sink.lock().unwrap().push(e.clone()));
        bus.emit(Event::AudioStarted { sample_rate: 44_100 });
        assert_eq!(seen.lock().unwrap().len(), 1);
    }
}
