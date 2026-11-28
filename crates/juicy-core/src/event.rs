use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    DeckBpmChanged { deck: u8, bpm: f64 },
    DeckPlaybackChanged { deck: u8, playing: bool },
    /// Emitido por `AppState::set_track` al cargar/cambiar la pista de un deck.
    DeckTrackChanged { deck: u8, path: String },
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
