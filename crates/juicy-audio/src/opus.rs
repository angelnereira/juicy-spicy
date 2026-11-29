//! Ogg Opus: contenedor y decodificación sin dependencias de sistema.
//!
//! `symphonia` 0.6.1 (última versión publicada en crates.io, verificada el
//! 2026-11-29) no expone un feature `opus`: el contenedor Ogg sí está soportado
//! pero no hay códec Opus registrado. Este módulo hace el demux mínimo de
//! páginas Ogg y entrega los paquetes a `libopus` compilado a Rust puro
//! (`unsafe-libopus`), sin instalar nada ni usar FFI nativa.
//!
//! El códec Opus trabaja internamente a 48 kHz; la salida se entrega en ese
//! sample_rate, interleavada y normalizada a `[-1, 1]`, igual que `AudioClip`.

use crate::AudioClip;

/// Tamaño máximo de un paquete Opus (120 ms a 48 kHz) en muestras por canal.
const MAX_FRAME_SAMPLES: i32 = 5_760;
/// Sample_rate de salida obligatorio de Opus.
const OPUS_RATE: u32 = 48_000;

/// `true` si el búfer parece un Ogg con cabecera `OpusHead`. Solo inspecciona
/// bytes; no decodifica. Sirve para elegir esta ruta antes del `probe` de
/// Symphonia (que no tiene códec Opus).
pub fn is_ogg_opus(bytes: &[u8]) -> bool {
    if !bytes.starts_with(b"OggS") {
        return false;
    }
    // La cabecera de la primera página ocupa 27 bytes; `OpusHead` aparece en
    // los primeros paquetes. 128 bytes cubren la página de cabecera habitual.
    let window = bytes.len().min(128);
    bytes[..window].windows(8).any(|chunk| chunk == b"OpusHead")
}

/// Decodifica un archivo Ogg Opus completo a `AudioClip` estereo/mono.
pub fn decode(bytes: &[u8]) -> Result<AudioClip, String> {
    let packets = ogg_packets(bytes)?;
    let first = packets.first().ok_or_else(|| "Ogg Opus sin paquetes".to_string())?;
    let (channels, pre_skip) = opus_head(first)?;

    // El segundo paquete es OpusTags; los siguientes son audio.
    let audio = packets
        .iter()
        .skip(1)
        .filter(|packet| !packet.starts_with(b"OpusTags"));

    // Guardia de Drop: el puntero se libera incluso si un paquete es inválido.
    struct Decoder(*mut unsafe_libopus::OpusDecoder);
    impl Drop for Decoder {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: el puntero lo creó `opus_decoder_create` y Drop lo
                // libera una sola vez.
                unsafe { unsafe_libopus::opus_decoder_destroy(self.0) };
            }
        }
    }

    let mut error = 0i32;
    // SAFETY: sample_rate y canales son válidos; `error` se inicializa y se
    // comprueba antes de usar el puntero.
    let raw = unsafe {
        unsafe_libopus::opus_decoder_create(OPUS_RATE as i32, i32::from(channels), &mut error)
    };
    if error != 0 || raw.is_null() {
        return Err(format!("no se pudo crear el decodificador Opus (error {error})"));
    }
    let decoder = Decoder(raw);

    let mut samples = Vec::new();
    let mut buffer = vec![0i16; MAX_FRAME_SAMPLES as usize * usize::from(channels)];
    for packet in audio {
        // SAFETY: `buffer` tiene espacio para 120 ms × canales y `packet` es un
        // paquete Opus válido del contenedor; `opus_decode` escribe como máximo
        // `MAX_FRAME_SAMPLES * channels` muestras.
        let written = unsafe {
            unsafe_libopus::opus_decode(
                decoder.0,
                packet.as_ptr(),
                packet.len() as i32,
                buffer.as_mut_ptr(),
                MAX_FRAME_SAMPLES,
                0,
            )
        };
        if written < 0 {
            return Err(format!("paquete Opus inválido (código {written})"));
        }
        let count = written as usize * usize::from(channels);
        for sample in &buffer[..count] {
            samples.push(f32::from(*sample) / 32_768.0);
        }
    }

    // `pre_skip` se cuenta en muestras de 48 kHz por canal y se descarta al
    // inicio de la salida (RFC 7845 §5.2).
    let skip = usize::from(pre_skip).min(samples.len() / usize::from(channels)) * usize::from(channels);
    samples.drain(..skip);

    if samples.is_empty() {
        return Err("Ogg Opus no contiene muestras de audio".to_string());
    }
    Ok(AudioClip { sample_rate: OPUS_RATE, channels, samples })
}

/// Extrae los paquetes de las páginas Ogg de un único stream lógico.
fn ogg_packets(bytes: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    if bytes.len() < 27 || !bytes.starts_with(b"OggS") {
        return Err("no es un archivo Ogg (falta la cabecera 'OggS')".to_string());
    }
    let mut offset = 0usize;
    let mut packets: Vec<Vec<u8>> = Vec::new();
    let mut current: Vec<u8> = Vec::new();

    while offset + 27 <= bytes.len() {
        if &bytes[offset..offset + 4] != b"OggS" {
            break;
        }
        let header_type = bytes[offset + 5];
        let segments = usize::from(bytes[offset + 26]);
        let table = offset + 27;
        if table + segments > bytes.len() {
            return Err("tabla de segmentos Ogg truncada".to_string());
        }
        let lacing = &bytes[table..table + segments];
        let payload_len: usize = lacing.iter().map(|value| usize::from(*value)).sum();
        let payload_start = table + segments;
        let payload_end = payload_start + payload_len;
        if payload_end > bytes.len() {
            return Err("página Ogg truncada".to_string());
        }

        let mut cursor = payload_start;
        for &size in lacing {
            let end = (cursor + usize::from(size)).min(payload_end);
            current.extend_from_slice(&bytes[cursor..end]);
            cursor = end;
            // Un valor de lacing < 255 termina el paquete actual.
            if size < 255 {
                if !current.is_empty() {
                    packets.push(std::mem::take(&mut current));
                }
            }
        }
        offset = payload_end;
        // bit 0x04: última página del stream lógico (0x02 es BOS, no EOS).
        if header_type & 0x04 != 0 {
            break;
        }
    }

    if !current.is_empty() {
        packets.push(current);
    }
    if packets.is_empty() {
        return Err("Ogg Opus sin paquetes".to_string());
    }
    Ok(packets)
}

/// Valida `OpusHead` y devuelve `(canales, pre_skip)`.
fn opus_head(packet: &[u8]) -> Result<(u16, u16), String> {
    if packet.len() < 19 || &packet[..8] != b"OpusHead" {
        return Err("falta la cabecera OpusHead".to_string());
    }
    if packet[8] != 1 {
        return Err(format!("versión OpusHead no soportada: {}", packet[8]));
    }
    let channels = u16::from(packet[9]);
    if !(1..=8).contains(&channels) {
        return Err(format!("canales Opus inválidos: {channels}"));
    }
    let pre_skip = u16::from_le_bytes([packet[10], packet[11]]);
    Ok((channels, pre_skip))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_opus_and_truncated_headers() {
        assert!(!is_ogg_opus(b"no soy audio"));
        assert!(!is_ogg_opus(b"OggS\x00\x02 mucho texto pero sin opushead"));
        assert!(decode(b"no soy audio").is_err());
        assert!(ogg_packets(b"OggS").is_err());
        assert!(opus_head(b"OpusHead").is_err());
    }

    /// Genera un `.opus` real en memoria con el codificador de libopus y lo
    /// decodifica por la misma ruta que `AudioClip::from_path`. Así se valida
    /// el demux Ogg completo (no solo la detección por extensión).
    #[test]
    fn decodes_a_generated_ogg_opus_stream() {
        fn append_page(out: &mut Vec<u8>, packet: &[u8], header_type: u8, sequence: u32) {
            let mut lacing = Vec::new();
            let mut remaining = packet.len();
            while remaining >= 255 {
                lacing.push(255);
                remaining -= 255;
            }
            lacing.push(remaining as u8);
            out.extend_from_slice(b"OggS");
            out.push(0); // versión
            out.push(header_type);
            out.extend_from_slice(&0u64.to_le_bytes()); // granule position
            out.extend_from_slice(&1u32.to_le_bytes()); // serial
            out.extend_from_slice(&sequence.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes()); // CRC (no se valida aquí)
            out.push(lacing.len() as u8);
            out.extend_from_slice(&lacing);
            out.extend_from_slice(packet);
        }

        // Codificador mono a 48 kHz con Application::Audio.
        let mut error = 0i32;
        let encoder = unsafe {
            unsafe_libopus::opus_encoder_create(
                48_000,
                1,
                unsafe_libopus::OPUS_APPLICATION_AUDIO,
                &mut error,
            )
        };
        assert!(error == 0 && !encoder.is_null());

        let mut pcm = Vec::new();
        for frame in 0..960 * 20 {
            let phase = std::f64::consts::TAU * 440.0 * frame as f64 / 48_000.0;
            pcm.push((0.5 * phase.sin() * 32_767.0) as i16);
        }
        let mut audio_packets = Vec::new();
        for frame in pcm.chunks(960) {
            let mut packet = vec![0u8; 4_000];
            let written = unsafe {
                unsafe_libopus::opus_encode(
                    encoder,
                    frame.as_ptr(),
                    960,
                    packet.as_mut_ptr(),
                    packet.len() as i32,
                )
            };
            assert!(written > 0, "el codificador devolvió {written}");
            packet.truncate(written as usize);
            audio_packets.push(packet);
        }
        unsafe { unsafe_libopus::opus_encoder_destroy(encoder) };

        let mut head = b"OpusHead".to_vec();
        head.extend_from_slice(&[1, 1]); // versión, canales
        head.extend_from_slice(&312u16.to_le_bytes()); // pre_skip
        head.extend_from_slice(&48_000u32.to_le_bytes());
        head.extend_from_slice(&0i16.to_le_bytes()); // output gain
        head.push(0); // mapping family
        let mut tags = b"OpusTags".to_vec();
        tags.extend_from_slice(&4u32.to_le_bytes());
        tags.extend_from_slice(b"test");
        tags.extend_from_slice(&0u32.to_le_bytes());

        let mut ogg = Vec::new();
        append_page(&mut ogg, &head, 0x02, 0);
        append_page(&mut ogg, &tags, 0x00, 1);
        let last = audio_packets.len() - 1;
        for (index, packet) in audio_packets.iter().enumerate() {
            let kind = if index == last { 0x04 } else { 0 };
            append_page(&mut ogg, packet, kind, index as u32 + 2);
        }

        assert!(is_ogg_opus(&ogg));
        let clip = decode(&ogg).expect("decodificar Ogg Opus generado");
        assert_eq!(clip.sample_rate, 48_000);
        assert_eq!(clip.channels, 1);
        // 20 paquetes × 960 muestras − 312 de pre_skip.
        assert_eq!(clip.samples.len(), 20 * 960 - 312);
        assert!(clip.samples.iter().any(|sample| sample.abs() > 0.01));
        assert!(clip.samples.iter().all(|sample| sample.is_finite()));
    }

    #[test]
    fn parses_a_minimal_opus_head() {
        let mut head = Vec::new();
        head.extend_from_slice(b"OpusHead");
        head.push(1); // versión
        head.push(2); // canales
        head.extend_from_slice(&312u16.to_le_bytes()); // pre_skip
        head.extend_from_slice(&48_000u32.to_le_bytes());
        head.extend_from_slice(&0i16.to_le_bytes());
        head.push(0); // mapping family
        assert_eq!(opus_head(&head).unwrap(), (2, 312));
    }
}
