//! Integración MIDI base para juicy-spicy sobre ALSA sequencer.
//!
//! Esta crate **solo expone la API**: descubre puertos, escucha eventos MIDI y
//! los traduce a intents propios del proyecto. No se conecta al bridge ni al
//! estado global; el coordinador decide cómo integrarlos.
//!
//! Ejemplo mínimo:
//! ```no_run
//! let ports = juicy_midi::list_ports();
//! let mut listener = juicy_midi::MidiListener::open("DDJ-SB2")?;
//! for event in listener.poll()? {
//!     println!("{event:?} -> {:?}", juicy_midi::map_event(&event));
//! }
//! # Ok::<(), String>(())
//! ```
//!
//! # Incertidumbre del mapping
//!
//! El DDJ-SB2 conectado (`20:0 DDJ-SB2 / DDJ-SB2 MIDI 1`, USB `2b73:0001`)
//! emite mensajes MIDI estándar; con `aseqdump` se observaron `CC 19 = 122` y
//! `CC 51 = 91` en el canal 1 (canal ALSA 0), pero **no se pudo verificar de
//! forma fiable qué control físico corresponde a cada CC/note**. Por eso el
//! mapping por defecto es conservador y todo se puede sustituir con
//! [`Mapping`] + [`map_event_with`]. Ver la documentación de [`Mapping`].
//!
//! No se reutilizó ningún mapping de Mixxx ni código GPL; los intents son
//! propios de juicy-spicy.

pub mod event;
pub mod listener;
pub mod mapping;
pub mod port;

pub use event::{MidiEvent, MidiEventKind};
pub use listener::MidiListener;
pub use mapping::{map_event, map_event_with, ControlIntent, Mapping, DECK_A, DECK_B};
pub use port::{find_port, list_ports, try_list_ports, MidiPort};
