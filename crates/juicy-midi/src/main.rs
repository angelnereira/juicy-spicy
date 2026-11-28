//! CLI de inspección: `juicy-midi --list` y `juicy-midi --watch`.
//! No imprime secretos ni envía datos a ningún servicio.

use std::thread::sleep;
use std::time::Duration;

use juicy_midi::{map_event, try_list_ports, MidiListener};

fn usage() {
    eprintln!("Uso:");
    eprintln!("  juicy-midi --list");
    eprintln!("  juicy-midi --watch [--port NAME]");
    eprintln!("NAME puede ser una dirección ALSA (20:0) o parte del nombre (DDJ-SB2).");
}

fn list() -> Result<(), String> {
    let ports = try_list_ports()?;
    if ports.is_empty() {
        println!("No se encontraron puertos MIDI de origen (ALSA sequencer).");
    } else {
        println!("Puertos MIDI (formato `aseqdump -l`):");
        for port in ports {
            println!("  {port}");
        }
    }
    Ok(())
}

fn watch(query: Option<&str>) -> Result<(), String> {
    let mut listener = match query {
        Some(name) => MidiListener::open(name)?,
        None => {
            let ports = try_list_ports()?;
            let ddj = ports
                .iter()
                .find(|p| p.name.to_lowercase().contains("ddj"))
                .or_else(|| ports.first())
                .ok_or_else(|| "no hay puertos MIDI disponibles".to_string())?;
            MidiListener::open_addr(ddj)?
        }
    };
    println!(
        "Escuchando {} ({}). Ctrl+C para salir.",
        listener.port(),
        listener.source_addr()
    );
    println!("Mapping por defecto no verificado; usa `Mapping` para ajustarlo.");
    loop {
        match listener.poll() {
            Ok(events) => {
                for event in events {
                    println!(
                        "  ch{} {:?} -> {:?}",
                        event.channel,
                        event.kind,
                        map_event(&event)
                    );
                }
                sleep(Duration::from_millis(20));
            }
            Err(err) => {
                eprintln!("Error al leer MIDI: {err}");
                sleep(Duration::from_millis(200));
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.as_slice() {
        [flag] if flag == "--list" || flag == "-l" => list(),
        [flag] if flag == "--help" || flag == "-h" => {
            usage();
            Ok(())
        }
        [flag] if flag == "--watch" => watch(None),
        [flag, query] if flag == "--watch" => watch(Some(query)),
        [flag, option, query] if flag == "--watch" && option == "--port" => watch(Some(query)),
        _ => {
            usage();
            std::process::exit(2);
        }
    };
    if let Err(err) = result {
        eprintln!("Error: {err}");
        std::process::exit(1);
    }
}
