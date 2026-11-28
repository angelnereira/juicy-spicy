//! Traducción de eventos MIDI a intents propios de juicy-spicy.
//!
//! No hay mappings copiados de Mixxx (GPL). Los intents son nuestros y la
//! numeración MIDI es parametrizable mediante [`Mapping`].

use crate::event::{MidiEvent, MidiEventKind};

/// Índice de deck expuesto por la API: 0 = deck A, 1 = deck B.
pub const DECK_A: u8 = 0;
pub const DECK_B: u8 = 1;

/// Acción de alto nivel derivada de un evento MIDI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ControlIntent {
    /// NoteOn de PLAY/PAUSE.
    Play { deck: u8 },
    /// NoteOn de CUE.
    Cue { deck: u8 },
    /// NoteOn de SYNC.
    Sync { deck: u8 },
    /// Encoder de tempo: `delta` pasos (+1 / -1) para el deck indicado.
    SetBpm { deck: u8, delta: i32 },
    /// Crossfader normalizado a `[0.0, 1.0]` (0.5 = centro).
    Crossfader { value: f64 },
    /// Jog wheel: `delta` en ticks relativos (positivo = avance).
    Jog { deck: u8, delta: i32 },
    /// Evento recibido pero sin mapping; nunca se envía al dominio.
    Unknown,
}

/// Numeración MIDI configurable. Todos los índices de deck son `0 = A, 1 = B`.
///
/// # Estado de verificación
///
/// Con el DDJ-SB2 conectado se capturaron `CC 19 = 122` y `CC 51 = 91` en
/// canal 1 (ALSA 0) mediante `aseqdump`; **no se pudo confirmar qué control
/// físico representa cada número**, por lo que el mapping por defecto no
/// asigna crossfader ni jog. Los valores de notas por defecto siguen una
/// convención genérica de controladores Pioneer DDJ (misma nota en cada
/// canal: PLAY = 11, CUE = 12, SYNC = 13) y tampoco están verificados contra
/// el dispositivo: trátalos como punto de partida y sustitúyelos por los
/// reales con los campos de esta estructura.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mapping {
    /// Nombre del mapping, solo informativo.
    pub name: &'static str,
    /// Canales MIDI (0-based) que identifican cada deck.
    pub deck_channels: [u8; 2],
    pub play_notes: [Option<u8>; 2],
    pub cue_notes: [Option<u8>; 2],
    pub sync_notes: [Option<u8>; 2],
    pub bpm_plus_notes: [Option<u8>; 2],
    pub bpm_minus_notes: [Option<u8>; 2],
    /// CC global del crossfader; su valor 0..127 se normaliza a 0.0..1.0.
    pub crossfader_cc: Option<u8>,
    /// CC del jog wheel por deck, codificado como valor relativo de 7 bits
    /// (`1..=63` = avance, `65..=127` = retroceso, `64` = sin movimiento).
    pub jog_ccs: [Option<u8>; 2],
}

impl Default for Mapping {
    fn default() -> Self {
        Self::ddj_sb2_conservative()
    }
}

impl Mapping {
    /// Mapping inicial, deliberadamente conservador: transporte tentativo y
    /// crossfader/jog sin asignar hasta verificarlos con el hardware.
    pub fn ddj_sb2_conservative() -> Self {
        Self {
            name: "ddj-sb2-conservative-unverified",
            deck_channels: [0, 1],
            play_notes: [Some(11), Some(11)],
            cue_notes: [Some(12), Some(12)],
            sync_notes: [Some(13), Some(13)],
            bpm_plus_notes: [None, None],
            bpm_minus_notes: [None, None],
            crossfader_cc: None,
            jog_ccs: [None, None],
        }
    }

    /// Mapping vacío: útil para construir uno desde cero y evitar suposiciones.
    pub fn empty() -> Self {
        Self {
            name: "empty",
            deck_channels: [0, 1],
            play_notes: [None, None],
            cue_notes: [None, None],
            sync_notes: [None, None],
            bpm_plus_notes: [None, None],
            bpm_minus_notes: [None, None],
            crossfader_cc: None,
            jog_ccs: [None, None],
        }
    }

    /// Deck asociado a un canal MIDI, o `None` si no está configurado.
    pub fn deck_for_channel(&self, channel: u8) -> Option<u8> {
        self.deck_channels
            .iter()
            .position(|&c| c == channel)
            .map(|idx| idx as u8)
    }
}

/// Traduce un evento usando [`Mapping::default()`].
pub fn map_event(event: &MidiEvent) -> ControlIntent {
    map_event_with(event, &Mapping::default())
}

/// Traduce un evento con un mapping explícito (verificación de hardware).
pub fn map_event_with(event: &MidiEvent, mapping: &Mapping) -> ControlIntent {
    match event.kind {
        MidiEventKind::NoteOn { note, velocity } => {
            if velocity == 0 {
                return ControlIntent::Unknown; // normalizado a NoteOff por el productor
            }
            let deck = match mapping.deck_for_channel(event.channel) {
                Some(deck) => deck as usize,
                None => return ControlIntent::Unknown,
            };
            let table = |slots: [Option<u8>; 2]| slots[deck] == Some(note);
            if table(mapping.play_notes) {
                ControlIntent::Play { deck: deck as u8 }
            } else if table(mapping.cue_notes) {
                ControlIntent::Cue { deck: deck as u8 }
            } else if table(mapping.sync_notes) {
                ControlIntent::Sync { deck: deck as u8 }
            } else if table(mapping.bpm_plus_notes) {
                ControlIntent::SetBpm {
                    deck: deck as u8,
                    delta: 1,
                }
            } else if table(mapping.bpm_minus_notes) {
                ControlIntent::SetBpm {
                    deck: deck as u8,
                    delta: -1,
                }
            } else {
                ControlIntent::Unknown
            }
        }
        // Los botones de transporte son momentáneos: la acción ocurre al pulsar.
        MidiEventKind::NoteOff { .. } => ControlIntent::Unknown,
        MidiEventKind::ControlChange { control, value } => {
            if mapping.crossfader_cc == Some(control) {
                return ControlIntent::Crossfader {
                    value: f64::from(value) / 127.0,
                };
            }
            let deck = match mapping.deck_for_channel(event.channel) {
                Some(deck) => deck as usize,
                None => return ControlIntent::Unknown,
            };
            if mapping.jog_ccs[deck] == Some(control) {
                // Valor relativo de 7 bits: 64 = sin movimiento, 65..=127
                // codifica negativos en complemento a dos (0x7f = -1).
                let delta = match value {
                    64 => 0,
                    65..=127 => i32::from(value) - 128,
                    _ => i32::from(value),
                };
                ControlIntent::Jog {
                    deck: deck as u8,
                    delta,
                }
            } else {
                ControlIntent::Unknown
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::MidiEvent;

    #[test]
    fn default_mapping_plays_on_each_deck_channel() {
        assert_eq!(
            map_event(&MidiEvent::note_on(0, 11, 127)),
            ControlIntent::Play { deck: DECK_A }
        );
        assert_eq!(
            map_event(&MidiEvent::note_on(1, 11, 100)),
            ControlIntent::Play { deck: DECK_B }
        );
    }

    #[test]
    fn maps_cue_and_sync_by_channel() {
        assert_eq!(
            map_event(&MidiEvent::note_on(0, 12, 127)),
            ControlIntent::Cue { deck: DECK_A }
        );
        assert_eq!(
            map_event(&MidiEvent::note_on(1, 13, 127)),
            ControlIntent::Sync { deck: DECK_B }
        );
    }

    #[test]
    fn custom_mapping_maps_bpm_encoder() {
        let mut mapping = Mapping::empty();
        mapping.bpm_plus_notes = [Some(20), None];
        mapping.bpm_minus_notes = [Some(21), None];
        assert_eq!(
            map_event_with(&MidiEvent::note_on(0, 20, 127), &mapping),
            ControlIntent::SetBpm {
                deck: DECK_A,
                delta: 1
            }
        );
        assert_eq!(
            map_event_with(&MidiEvent::note_on(0, 21, 127), &mapping),
            ControlIntent::SetBpm {
                deck: DECK_A,
                delta: -1
            }
        );
    }

    #[test]
    fn crossfader_is_normalized_and_channel_independent() {
        let mut mapping = Mapping::empty();
        mapping.crossfader_cc = Some(19); // CC observado en el dispositivo
        assert_eq!(
            map_event_with(&MidiEvent::control_change(3, 19, 0), &mapping),
            ControlIntent::Crossfader { value: 0.0 }
        );
        assert_eq!(
            map_event_with(&MidiEvent::control_change(0, 19, 64), &mapping),
            ControlIntent::Crossfader {
                value: 64.0 / 127.0
            }
        );
        assert_eq!(
            map_event_with(&MidiEvent::control_change(0, 19, 127), &mapping),
            ControlIntent::Crossfader { value: 1.0 }
        );
    }

    #[test]
    fn jog_uses_signed_relative_values() {
        let mut mapping = Mapping::empty();
        mapping.jog_ccs = [Some(51), Some(52)]; // CC 51 observado en el dispositivo
        assert_eq!(
            map_event_with(&MidiEvent::control_change(0, 51, 5), &mapping),
            ControlIntent::Jog {
                deck: DECK_A,
                delta: 5
            }
        );
        assert_eq!(
            map_event_with(&MidiEvent::control_change(0, 51, 127), &mapping),
            ControlIntent::Jog {
                deck: DECK_A,
                delta: -1
            }
        );
        assert_eq!(
            map_event_with(&MidiEvent::control_change(1, 52, 64), &mapping),
            ControlIntent::Jog {
                deck: DECK_B,
                delta: 0
            }
        );
    }

    #[test]
    fn unmapped_and_wrong_channel_events_are_unknown() {
        let event = MidiEvent::note_on(0, 60, 127);
        assert_eq!(map_event(&event), ControlIntent::Unknown);
        assert_eq!(
            map_event(&MidiEvent::note_on(9, 11, 127)),
            ControlIntent::Unknown
        );
        assert_eq!(
            map_event(&MidiEvent::note_on(0, 11, 0)),
            ControlIntent::Unknown
        );
        assert_eq!(
            map_event(&MidiEvent::note_off(0, 11)),
            ControlIntent::Unknown
        );
        assert_eq!(
            map_event(&MidiEvent::control_change(0, 19, 122)),
            ControlIntent::Unknown,
            "el CC 19 observado no se asigna sin verificación"
        );
    }
}
