/// Evento MIDI ya decodificado, independiente del backend (ALSA).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MidiEvent {
    /// Canal MIDI 0-based (`0..15`). `aseqdump` muestra canales 1-based.
    pub channel: u8,
    pub kind: MidiEventKind,
}

/// Tipos de evento MIDI que nos interesan; el resto se descarta al hacer `poll`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MidiEventKind {
    NoteOn { note: u8, velocity: u8 },
    NoteOff { note: u8 },
    ControlChange { control: u8, value: u8 },
}

impl MidiEvent {
    pub fn new(channel: u8, kind: MidiEventKind) -> Self {
        Self { channel, kind }
    }

    /// `NoteOn` con velocity 0 se normaliza a `NoteOff` (convención MIDI).
    pub fn note_on(channel: u8, note: u8, velocity: u8) -> Self {
        let kind = if velocity == 0 {
            MidiEventKind::NoteOff { note }
        } else {
            MidiEventKind::NoteOn { note, velocity }
        };
        Self { channel, kind }
    }

    pub fn note_off(channel: u8, note: u8) -> Self {
        Self {
            channel,
            kind: MidiEventKind::NoteOff { note },
        }
    }

    pub fn control_change(channel: u8, control: u8, value: u8) -> Self {
        Self {
            channel,
            kind: MidiEventKind::ControlChange { control, value },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_on_with_zero_velocity_becomes_note_off() {
        assert_eq!(MidiEvent::note_on(0, 60, 0), MidiEvent::note_off(0, 60));
        assert_eq!(
            MidiEvent::note_on(0, 60, 100),
            MidiEvent::new(
                0,
                MidiEventKind::NoteOn {
                    note: 60,
                    velocity: 100
                }
            )
        );
    }
}
