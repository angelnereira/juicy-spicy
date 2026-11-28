//! Descubrimiento de puertos MIDI del ALSA sequencer.

use std::fmt;

use alsa::seq::{ClientIter, PortCap, PortIter, PortType};

/// Puerto MIDI que puede actuar como fuente de eventos (capacidad `READ`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidiPort {
    /// Número de cliente ALSA (p. ej. `20`).
    pub client: i32,
    /// Número de puerto ALSA (p. ej. `0`).
    pub port: i32,
    /// Nombre del cliente (`DDJ-SB2`).
    pub client_name: String,
    /// Nombre del puerto (`DDJ-SB2 MIDI 1`).
    pub name: String,
}

impl MidiPort {
    /// Dirección ALSA en el formato de `aseqdump -l`: `20:0`.
    pub fn addr(&self) -> String {
        format!("{}:{}", self.client, self.port)
    }

    /// Etiqueta legible: `DDJ-SB2 / DDJ-SB2 MIDI 1`.
    pub fn label(&self) -> String {
        format!("{} / {}", self.client_name, self.name)
    }
}

impl fmt::Display for MidiPort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.addr(), self.label())
    }
}

/// Lista puertos MIDI de origen; en caso de error devuelve una lista vacía.
///
/// Usa [`try_list_ports`] si necesitas distinguir "sin puertos" de "ALSA no
/// disponible".
pub fn list_ports() -> Vec<MidiPort> {
    try_list_ports().unwrap_or_default()
}

/// Versión fallible de [`list_ports`].
///
/// Se excluyen relojes, puertos de anuncio y puertos no MIDI (por ejemplo los
/// UMP de PipeWire): solo se devuelven puertos con tipo `MIDI_GENERIC` y
/// capacidad `READ`, que son los que se pueden suscribir como fuente.
pub fn try_list_ports() -> Result<Vec<MidiPort>, String> {
    let seq = alsa::Seq::open(None, Some(alsa::Direction::Capture), true)
        .map_err(|e| format!("no se pudo abrir ALSA sequencer: {e}"))?;
    let mut ports = Vec::new();
    for client in ClientIter::new(&seq) {
        for port in PortIter::new(&seq, client.get_client()) {
            if !port.get_capability().contains(PortCap::READ)
                || !port.get_type().intersects(PortType::MIDI_GENERIC)
            {
                continue;
            }
            ports.push(MidiPort {
                client: port.get_client(),
                port: port.get_port(),
                client_name: client.get_name().unwrap_or("<desconocido>").to_owned(),
                name: port.get_name().unwrap_or("<desconocido>").to_owned(),
            });
        }
    }
    Ok(ports)
}

/// Resuelve un nombre o dirección (`20:0`, `DDJ-SB2`, `DDJ-SB2 MIDI 1`) a un
/// puerto concreto. Si hay ambigüedad, devuelve los candidatos en el error.
pub fn find_port(query: &str) -> Result<MidiPort, String> {
    let ports = try_list_ports()?;
    let needle = query.trim().to_lowercase();
    let lower = |s: &str| s.to_lowercase();

    if let Some(p) = ports.iter().find(|p| p.addr() == needle) {
        return Ok(p.clone());
    }
    let exact: Vec<_> = ports
        .iter()
        .filter(|p| lower(&p.name) == needle || lower(&p.label()) == needle)
        .collect();
    if exact.len() == 1 {
        return Ok(exact[0].clone());
    }
    if exact.len() > 1 {
        return Err(format!(
            "el nombre '{query}' es ambiguo: {}",
            exact
                .iter()
                .map(|p| p.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let partial: Vec<_> = ports
        .iter()
        .filter(|p| {
            lower(&p.name).contains(&needle)
                || lower(&p.client_name).contains(&needle)
                || lower(&p.label()).contains(&needle)
        })
        .collect();
    match partial.as_slice() {
        [p] => Ok((*p).clone()),
        [] => Err(format!(
            "no se encontró el puerto '{query}'. Disponibles: {}",
            ports
                .iter()
                .map(|p| p.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        )),
        many => Err(format!(
            "el nombre '{query}' es ambiguo: {}",
            many.iter()
                .map(|p| p.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_display_matches_aseqdump_format() {
        let port = MidiPort {
            client: 20,
            port: 0,
            client_name: "DDJ-SB2".into(),
            name: "DDJ-SB2 MIDI 1".into(),
        };
        assert_eq!(port.addr(), "20:0");
        assert_eq!(port.to_string(), "20:0 DDJ-SB2 / DDJ-SB2 MIDI 1");
    }

    #[test]
    fn sequencer_can_be_opened_in_this_environment() {
        // La API está disponible en el equipo de desarrollo; no exigimos
        // que haya dispositivos conectados.
        assert!(alsa::Seq::open(None, None, true).is_ok());
    }
}
