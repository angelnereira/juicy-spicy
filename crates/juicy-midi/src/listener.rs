//! Escucha de eventos MIDI mediante suscripción al ALSA sequencer.

use std::ffi::CString;

use alsa::seq::{Addr, EvCtrl, EvNote, EventType, PortCap, PortSubscribe, PortType};

use crate::event::MidiEvent;
use crate::port::find_port;

/// Suscripción a un puerto MIDI de origen. No bloquea: [`Self::poll`] devuelve
/// inmediatamente los eventos disponibles.
pub struct MidiListener {
    seq: alsa::Seq,
    source: Addr,
    dest: Addr,
    port: String,
}

impl MidiListener {
    /// Abre el puerto por dirección (`20:0`) o por nombre (`DDJ-SB2`).
    pub fn open(port_name: &str) -> Result<Self, String> {
        let port = find_port(port_name)?;
        Self::open_addr(&port)
    }

    /// Abre un puerto ya resuelto.
    pub fn open_addr(port: &crate::port::MidiPort) -> Result<Self, String> {
        let client_name = CString::new(format!("juicy-midi-{}", std::process::id()))
            .map_err(|e| format!("nombre de cliente inválido: {e}"))?;
        // `Seq::open` recibe el nombre del *sequencer* ("default"), no el del
        // cliente: el nombre propio se asigna después con `set_client_name`.
        let seq = alsa::Seq::open(None, None, true)
            .map_err(|e| format!("no se pudo abrir ALSA sequencer: {e}"))?;
        seq.set_client_name(&client_name)
            .map_err(|e| format!("no se pudo asignar el nombre del cliente: {e}"))?;

        // Puerto propio con permisos de escritura/suscripción: recibimos los
        // eventos que el dispositivo publica.
        let port_label = CString::new("juicy-midi input")
            .map_err(|e| format!("nombre de puerto inválido: {e}"))?;
        let own_port = seq
            .create_simple_port(
                &port_label,
                PortCap::WRITE | PortCap::SUBS_WRITE,
                PortType::MIDI_GENERIC,
            )
            .map_err(|e| format!("no se pudo crear el puerto de entrada: {e}"))?;

        let source = Addr {
            client: port.client,
            port: port.port,
        };
        let dest = Addr {
            client: seq.client_id().map_err(|e| e.to_string())?,
            port: own_port,
        };
        let sub =
            PortSubscribe::empty().map_err(|e| format!("no se pudo crear la suscripción: {e}"))?;
        sub.set_sender(source);
        sub.set_dest(dest);
        sub.set_queue(0); // cola directa por defecto
        seq.subscribe_port(&sub)
            .map_err(|e| format!("no se pudo suscribir a {}: {e}", port.addr()))?;

        Ok(Self {
            seq,
            source,
            dest,
            port: port.label(),
        })
    }

    /// Etiqueta del puerto al que estamos suscritos.
    pub fn port(&self) -> &str {
        &self.port
    }

    /// Dirección ALSA del dispositivo (`20:0`).
    pub fn source_addr(&self) -> String {
        format!("{}:{}", self.source.client, self.source.port)
    }

    /// Devuelve todos los eventos MIDI disponibles en este instante.
    /// Solo se informan NoteOn, NoteOff y ControlChange; el resto se ignoran.
    pub fn poll(&mut self) -> Result<Vec<MidiEvent>, String> {
        let mut input = self.seq.input();
        let pending = input
            .event_input_pending(true)
            .map_err(|e| format!("error consultando eventos: {e}"))?;
        let mut events = Vec::new();
        for _ in 0..pending {
            let event = input
                .event_input()
                .map_err(|e| format!("error leyendo evento: {e}"))?;
            if let Some(event) = decode(&event) {
                events.push(event);
            }
        }
        Ok(events)
    }
}

impl Drop for MidiListener {
    fn drop(&mut self) {
        let _ = self.seq.unsubscribe_port(self.source, self.dest);
    }
}

/// Convierte un evento del ALSA sequencer a nuestro tipo público.
fn decode(event: &alsa::seq::Event<'_>) -> Option<MidiEvent> {
    match event.get_type() {
        EventType::Noteon => {
            let note: EvNote = event.get_data()?;
            Some(MidiEvent::note_on(note.channel, note.note, note.velocity))
        }
        EventType::Noteoff => {
            let note: EvNote = event.get_data()?;
            Some(MidiEvent::note_off(note.channel, note.note))
        }
        EventType::Controller => {
            let control: EvCtrl = event.get_data()?;
            Some(MidiEvent::control_change(
                control.channel,
                control.param as u8,
                control.value.clamp(0, 127) as u8,
            ))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alsa::seq::Event;
    use std::ffi::CString;
    use std::time::Duration;

    #[test]
    fn decode_note_on_off_and_controller() {
        let note = EvNote {
            channel: 1,
            note: 60,
            velocity: 100,
            ..Default::default()
        };
        let event = Event::new(EventType::Noteon, &note);
        assert_eq!(decode(&event), Some(MidiEvent::note_on(1, 60, 100)));

        let control = EvCtrl {
            channel: 0,
            param: 19,
            value: 122,
        };
        let event = Event::new(EventType::Controller, &control);
        assert_eq!(decode(&event), Some(MidiEvent::control_change(0, 19, 122)));
    }

    #[test]
    fn decode_ignores_system_events() {
        let event = Event::new(EventType::Sensing, &());
        assert_eq!(decode(&event), None);
    }

    #[test]
    fn opening_unknown_port_is_an_error_with_candidates() {
        let err = match MidiListener::open("puerto-que-no-existe-xyz") {
            Ok(_) => panic!("un puerto inexistente no debería abrirse"),
            Err(err) => err,
        };
        assert!(err.contains("puerto-que-no-existe-xyz"), "{err}");
    }

    /// Comprobación extremo a extremo: inyecta una nota sintética en el puerto
    /// del listener y verifica que `poll()` la entrega. Ignorada por defecto
    /// porque depende de que ALSA sequencer esté disponible.
    #[test]
    #[ignore = "requiere ALSA sequencer"]
    fn poll_receives_injected_note() {
        let mut listener = MidiListener::open("14:0").expect("Midi Through disponible");

        let inspect = alsa::Seq::open(None, None, true).unwrap();
        let dest = alsa::seq::ClientIter::new(&inspect)
            .filter(|c| c.get_name().unwrap_or("").starts_with("juicy-midi-"))
            .flat_map(|c| alsa::seq::PortIter::new(&inspect, c.get_client()))
            .find(|p| p.get_name().unwrap_or("") == "juicy-midi input")
            .map(|p| p.addr())
            .expect("puerto de entrada del listener");

        let sender = alsa::Seq::open(None, None, false).unwrap();
        let sender_port = sender
            .create_simple_port(
                &CString::new("juicy-midi-test-src").unwrap(),
                PortCap::DUPLEX | PortCap::SUBS_READ | PortCap::SUBS_WRITE,
                PortType::MIDI_GENERIC,
            )
            .unwrap();
        let sender_addr = Addr {
            client: sender.client_id().unwrap(),
            port: sender_port,
        };
        let sub = PortSubscribe::empty().unwrap();
        sub.set_sender(sender_addr);
        sub.set_dest(dest);
        sender.subscribe_port(&sub).unwrap();

        let note = EvNote {
            channel: 0,
            note: 60,
            velocity: 100,
            ..Default::default()
        };
        let mut event = Event::new(EventType::Noteon, &note);
        event.set_source(sender_port);
        event.set_dest(dest);
        event.set_direct();
        sender.event_output(&mut event).unwrap();
        sender.drain_output().unwrap();
        std::thread::sleep(Duration::from_millis(50));

        let events = listener.poll().unwrap();
        assert!(
            events.contains(&MidiEvent::note_on(0, 60, 100)),
            "{events:?}"
        );
    }
}
