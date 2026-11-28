#[derive(Clone, Debug, PartialEq)]
pub struct MidiMessage {
    pub channel: u8,
    pub note_or_control: u8,
    pub value: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ControlAction {
    Play { deck: u8 },
    Cue { deck: u8 },
    SetBpm { deck: u8, bpm: f64 },
    Unknown,
}

/// Un mapping traduce mensajes MIDI a acciones del dominio.
/// Se inspira en la idea de los mappings de Mixxx, sin reutilizar su código.
pub trait ControllerMapping {
    fn name(&self) -> &str;
    fn translate(&self, message: &MidiMessage) -> ControlAction;
}

pub struct MinimalMapping;

impl ControllerMapping for MinimalMapping {
    fn name(&self) -> &str {
        "juicy-minimal"
    }

    fn translate(&self, message: &MidiMessage) -> ControlAction {
        match (message.channel, message.note_or_control) {
            (0, 0x0A) if message.value > 0 => ControlAction::Play { deck: 1 },
            (0, 0x0B) if message.value > 0 => ControlAction::Cue { deck: 1 },
            _ => ControlAction::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_play() {
        let mapping = MinimalMapping;
        let msg = MidiMessage { channel: 0, note_or_control: 0x0A, value: 127 };
        assert_eq!(mapping.translate(&msg), ControlAction::Play { deck: 1 });
    }
}
