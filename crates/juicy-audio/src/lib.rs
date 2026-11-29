//! Audio para juicy-spicy: decodificación genérica con `symphonia` (MP3, WAV,
//! FLAC, OGG y M4A) y salida en tiempo real con `cpal`.
//!
//! `AudioClip::from_path` detecta el formato por contenido (y por extensión como
//! pista) y entrega muestras `f32` interleavadas normalizadas a `[-1, 1]`.
//! `WavData` sigue disponible como alias público por compatibilidad con la API
//! anterior, aunque ya no está limitado a WAV PCM16.
//!
//! El callback de salida no adquiere cerrojos: el clip se captura en un `Arc`
//! inmutable y el cursor, el estado de reproducción y la ganancia son atómicos.
//! `load` reconstruye el stream cuando hace falta, de modo que el callback
//! nunca necesita bloquear para ver un clip nuevo.

use std::fs::File;
use std::io::{Cursor, Read};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, Sample, SampleFormat, Stream, StreamConfig};
use juicy_core::{AudioBackend, AudioConfig};
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;

/// Extensiones que el decodificador acepta (en minúsculas). Coinciden con las
/// que lista el escáner de biblioteca `juicy-library`.
pub const SUPPORTED_EXTENSIONS: [&str; 5] = ["mp3", "wav", "flac", "ogg", "m4a"];

/// Audio decodificado: muestras `f32` normalizadas en orden interleavado
/// (canal 0, canal 1, ..., canal 0 del siguiente cuadro, ...).
#[derive(Clone, Debug, PartialEq)]
pub struct AudioClip {
    pub sample_rate: u32,
    pub channels: u16,
    /// Muestras interleavadas por canal, en `[-1, 1]`.
    pub samples: Vec<f32>,
}

/// Nombre histórico conservado: los llamadores existentes siguen compilando,
/// ahora también para MP3/FLAC/OGG/M4A.
pub type WavData = AudioClip;

impl AudioClip {
    /// Carga audio desde disco. El formato se detecta por contenido; la
    /// extensión solo se usa como pista para el probador de Symphonia.
    pub fn from_path(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let file = File::open(path)
            .map_err(|e| format!("no se pudo abrir el archivo {}: {e}", path.display()))?;
        let mut hint = Hint::new();
        if let Some(extension) = path.extension().and_then(|ext| ext.to_str()) {
            hint.with_extension(extension);
        }
        Self::decode(Box::new(file), hint, &path.display().to_string())
    }

    /// Carga audio desde cualquier `Read`. El contenido se materializa en
    /// memoria porque el probador de formatos necesita rebobinar la fuente.
    pub fn from_reader<R: Read>(reader: R) -> Result<Self, String> {
        let mut bytes = Vec::new();
        let mut reader = reader;
        reader
            .read_to_end(&mut bytes)
            .map_err(|e| format!("no se pudo leer el audio: {e}"))?;
        Self::decode(Box::new(Cursor::new(bytes)), Hint::new(), "audio en memoria")
    }

    /// `true` si la extensión del archivo está entre las soportadas.
    pub fn is_supported(path: impl AsRef<Path>) -> bool {
        path.as_ref()
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                SUPPORTED_EXTENSIONS
                    .iter()
                    .any(|supported| ext.eq_ignore_ascii_case(supported))
            })
    }

    /// Número de cuadros (un cuadro = una muestra por canal).
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1) as usize
    }

    /// Duración en segundos.
    pub fn duration_seconds(&self) -> f64 {
        self.frames() as f64 / self.sample_rate.max(1) as f64
    }

    /// Decodificación común a disco y a `Read`: selecciona la pista de audio,
    /// crea el decodificador y copia cada paquete a `Vec<f32>` interleavado.
    fn decode(source: Box<dyn MediaSource>, hint: Hint, label: &str) -> Result<Self, String> {
        let stream = MediaSourceStream::new(source, Default::default());
        let mut format = symphonia::default::get_probe()
            .probe(&hint, stream, FormatOptions::default(), MetadataOptions::default())
            .map_err(|e| format!("{label}: formato no soportado o corrupto: {e}"))?;

        // Copiamos lo que necesitamos del track: `next_packet` toma `&mut
        // format` y por eso no puede coexistir con un préstamo de `track`.
        let (track_id, params) = {
            let track = format
                .default_track(TrackType::Audio)
                .ok_or_else(|| format!("{label}: sin pista de audio"))?;
            let params = track
                .codec_params
                .as_ref()
                .and_then(|params| params.audio())
                .ok_or_else(|| format!("{label}: parámetros de audio ausentes"))?
                .clone();
            (track.id, params)
        };
        let sample_rate = params
            .sample_rate
            .filter(|rate| *rate > 0)
            .ok_or_else(|| format!("{label}: sample_rate ausente o inválido"))?;
        let raw_channels = params.channels.as_ref().map_or(1, |channels| channels.count());
        if raw_channels == 0 || raw_channels > u16::MAX as usize {
            return Err(format!("{label}: número de canales inválido ({raw_channels})"));
        }
        let channels = raw_channels as u16;

        let mut decoder = symphonia::default::get_codecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default())
            .map_err(|e| format!("{label}: códec no soportado: {e}"))?;

        let mut samples: Vec<f32> = Vec::new();
        loop {
            let packet = match format.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => break,
                Err(SymphoniaError::ResetRequired) => {
                    // Puede pasar al encadenar streams Ogg: el mismo decodificador
                    // se reutiliza después de avisarle del reinicio.
                    decoder.reset();
                    continue;
                }
                Err(e) => return Err(format!("{label}: error leyendo el contenedor: {e}")),
            };
            if packet.track_id != track_id {
                continue;
            }
            match decoder.decode(&packet) {
                Ok(decoded) => {
                    let decoded_channels = decoded.spec().channels().count();
                    if decoded_channels != raw_channels {
                        return Err(format!(
                            "{label}: canales inconsistentes ({} en la pista, {} decodificados)",
                            raw_channels, decoded_channels
                        ));
                    }
                    let start = samples.len();
                    samples.resize(start + decoded.samples_interleaved(), 0.0);
                    decoded.copy_to_slice_interleaved::<f32, _>(&mut samples[start..]);
                    // La conversión de Symphonia normaliza enteros a [-1, 1].
                    // Los formatos de punto flotante pueden exceder el rango:
                    // se acotan y se descartan NaN/Inf para no saturar CPAL.
                    for sample in &mut samples[start..] {
                        *sample = if sample.is_finite() {
                            sample.clamp(-1.0, 1.0)
                        } else {
                            0.0
                        };
                    }
                }
                // Un paquete dañado no invalida toda la pista.
                Err(SymphoniaError::DecodeError(_)) | Err(SymphoniaError::IoError(_)) => continue,
                Err(SymphoniaError::ResetRequired) => decoder.reset(),
                Err(e) => return Err(format!("{label}: error decodificando: {e}")),
            }
        }

        if samples.is_empty() {
            return Err(format!("{label}: el archivo no contiene muestras de audio"));
        }
        Ok(Self { sample_rate, channels, samples })
    }
}

/// Estado compartido con el callback: solo `Arc`s y atómicos.
#[derive(Clone)]
struct Playback {
    clip: Arc<AudioClip>,
    cursor: Arc<AtomicUsize>,
    playing: Arc<AtomicBool>,
    gain_bits: Arc<AtomicU32>,
}

/// Llena `data` con el clip en bucle. Sin cerrojos; solo atómicos.
fn fill<S>(data: &mut [S], playback: &Option<Playback>, channels: usize, sample_rate: u32)
where
    S: Sample + FromSample<f32>,
{
    for sample in data.iter_mut() {
        *sample = S::from_sample(0.0f32);
    }
    let Some(pb) = playback else { return };
    if !pb.playing.load(Ordering::Relaxed) {
        return;
    }
    let clip = &pb.clip;
    let clip_channels = clip.channels.max(1) as usize;
    let frames = clip.frames();
    if frames == 0 || channels == 0 || clip.sample_rate == 0 || sample_rate == 0 {
        return;
    }
    let gain = f32::from_bits(pb.gain_bits.load(Ordering::Relaxed));
    let ratio = clip.sample_rate as f64 / sample_rate as f64;
    let mut cursor = pb.cursor.load(Ordering::Relaxed);

    for frame in data.chunks_mut(channels) {
        let position = (cursor as f64 * ratio) % frames as f64;
        let first = position as usize;
        let second = (first + 1) % frames;
        let frac = (position - position.floor()) as f32;
        for (channel, out) in frame.iter_mut().enumerate() {
            let source = if clip_channels == 1 { 0 } else { channel.min(clip_channels - 1) };
            let a = clip.samples[first * clip_channels + source];
            let b = clip.samples[second * clip_channels + source];
            *out = S::from_sample((a + (b - a) * frac) * gain);
        }
        cursor = (cursor + 1) % frames;
    }
    pb.cursor.store(cursor, Ordering::Relaxed);
}

fn err_callback(error: cpal::StreamError) {
    eprintln!("juicy-audio: error en el stream de salida: {error}");
}

/// `true` si CPAL ve un dispositivo de salida por defecto. Permite al puente
/// degradar con elegancia en entornos sin tarjeta de sonido sin fingir que la
/// pista está sonando.
pub fn has_output_device() -> bool {
    cpal::default_host().default_output_device().is_some()
}

/// Backend CPAL. Implementa `juicy_core::AudioBackend` y añade control real
/// de reproducción, ganancia y carga de clips (WAV, MP3, FLAC, OGG, M4A).
pub struct CpalBackend {
    device: Option<Device>,
    stream: Option<Stream>,
    stream_config: Option<StreamConfig>,
    sample_format: Option<SampleFormat>,
    config: Option<AudioConfig>,
    clip: Option<Arc<AudioClip>>,
    cursor: Arc<AtomicUsize>,
    playing: Arc<AtomicBool>,
    gain_bits: Arc<AtomicU32>,
}

impl Default for CpalBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl CpalBackend {
    /// Crea un backend detenido, con ganancia 1.0 y sin clip cargado.
    pub fn new() -> Self {
        Self {
            device: None,
            stream: None,
            stream_config: None,
            sample_format: None,
            config: None,
            clip: None,
            cursor: Arc::new(AtomicUsize::new(0)),
            playing: Arc::new(AtomicBool::new(false)),
            gain_bits: Arc::new(AtomicU32::new(1.0f32.to_bits())),
        }
    }

    fn playback_snapshot(&self) -> Option<Playback> {
        self.clip.as_ref().map(|clip| Playback {
            clip: Arc::clone(clip),
            cursor: Arc::clone(&self.cursor),
            playing: Arc::clone(&self.playing),
            gain_bits: Arc::clone(&self.gain_bits),
        })
    }

    /// Reconstruye el stream para reflejar un clip nuevo. No adquiere cerrojos
    /// en el callback: el stream anterior se pausa y se descarta primero.
    fn rebuild(&mut self) -> Result<(), String> {
        let was_playing = self.playing.load(Ordering::SeqCst);
        if let Some(stream) = self.stream.take() {
            let _ = stream.pause();
            drop(stream);
        }
        let device = self.device.as_ref().ok_or_else(|| "sin dispositivo de salida".to_string())?;
        let config = self.stream_config.as_ref().ok_or_else(|| "sin configuración de stream".to_string())?;
        let channels = config.channels.max(1) as usize;
        let sample_rate = config.sample_rate.0;
        let pb = self.playback_snapshot();

        let stream = match self.sample_format.unwrap_or(SampleFormat::F32) {
            SampleFormat::F32 => device.build_output_stream::<f32, _, _>(
                config,
                move |data, _| fill(data, &pb, channels, sample_rate),
                err_callback,
                None,
            ),
            SampleFormat::I16 => device.build_output_stream::<i16, _, _>(
                config,
                move |data, _| fill(data, &pb, channels, sample_rate),
                err_callback,
                None,
            ),
            SampleFormat::U16 => device.build_output_stream::<u16, _, _>(
                config,
                move |data, _| fill(data, &pb, channels, sample_rate),
                err_callback,
                None,
            ),
            other => return Err(format!("formato de salida no soportado: {other}")),
        }
        .map_err(|e| format!("no se pudo crear el stream de audio: {e}"))?;

        self.stream = Some(stream);
        if was_playing {
            self.stream
                .as_ref()
                .expect("stream recién creado")
                .play()
                .map_err(|e| format!("no se pudo iniciar el stream: {e}"))?;
        }
        Ok(())
    }

    /// Carga un clip y reinicia el cursor. Si ya hay stream, lo reconstruye.
    /// Con stream cerrado, el clip queda listo para el próximo `start`/`open`.
    pub fn load(&mut self, clip: WavData) -> Result<(), String> {
        self.clip = Some(Arc::new(clip));
        self.cursor.store(0, Ordering::SeqCst);
        if self.stream.is_some() {
            self.rebuild()?;
        }
        Ok(())
    }

    /// `true` cuando existe un stream de CPAL abierto.
    pub fn is_open(&self) -> bool {
        self.stream.is_some()
    }

    /// `true` mientras el stream esté reproduciendo.
    pub fn is_playing(&self) -> bool {
        self.playing.load(Ordering::SeqCst)
    }

    /// Inicia (o reanuda) la reproducción. Abre el dispositivo por defecto si
    /// todavía no se ha llamado a `open`.
    pub fn start(&mut self) -> Result<(), String> {
        if self.stream.is_none() {
            let config = self.config.clone().unwrap_or_default();
            return self.open(&config);
        }
        self.playing.store(true, Ordering::SeqCst);
        self.stream
            .as_ref()
            .expect("stream presente")
            .play()
            .map_err(|e| format!("no se pudo iniciar el stream: {e}"))?;
        Ok(())
    }

    /// Pausa la reproducción; conserva el cursor.
    pub fn stop(&mut self) -> Result<(), String> {
        self.playing.store(false, Ordering::SeqCst);
        if let Some(stream) = self.stream.as_ref() {
            stream.pause().map_err(|e| format!("no se pudo pausar el stream: {e}"))?;
        }
        Ok(())
    }

    /// Vuelve al inicio del clip (`cue` del protocolo), sin detener la salida.
    pub fn cue(&mut self) {
        self.cursor.store(0, Ordering::SeqCst);
    }

    /// Coloca el cursor en un cuadro concreto (usado por `sync`).
    pub fn set_cursor(&mut self, frames: usize) {
        self.cursor.store(frames, Ordering::SeqCst);
    }

    /// Ganancia lineal, limitada a `[0, 4]`; atómica, segura en el callback.
    pub fn set_gain(&self, gain: f32) {
        let value = if gain.is_finite() { gain.clamp(0.0, 4.0) } else { 1.0 };
        self.gain_bits.store(value.to_bits(), Ordering::SeqCst);
    }

    /// Ganancia actual.
    pub fn gain(&self) -> f32 {
        f32::from_bits(self.gain_bits.load(Ordering::SeqCst))
    }

    /// Cuadro actual del cursor (se reinicia con `load`).
    pub fn cursor(&self) -> usize {
        self.cursor.load(Ordering::SeqCst)
    }

    /// Clip cargado, si lo hay.
    pub fn clip(&self) -> Option<&AudioClip> {
        self.clip.as_deref()
    }

    /// Alias histórico de [`CpalBackend::clip`].
    pub fn wav(&self) -> Option<&WavData> {
        self.clip()
    }
}

impl AudioBackend for CpalBackend {
    /// Abre el dispositivo de salida por defecto y construye el stream.
    /// El stream queda reproduciéndose (silencio si aún no hay clip).
    fn open(&mut self, config: &AudioConfig) -> Result<(), String> {
        config.validate().map_err(str::to_string)?;
        let device = cpal::default_host()
            .default_output_device()
            .ok_or_else(|| "no hay dispositivo de salida por defecto".to_string())?;
        let supported = device
            .default_output_config()
            .map_err(|e| format!("configuración de salida no disponible: {e}"))?;
        let sample_format = supported.sample_format();
        let mut stream_config = supported.config();
        stream_config.channels = config.channels.max(1);
        stream_config.sample_rate = cpal::SampleRate(config.sample_rate);

        self.device = Some(device);
        self.stream_config = Some(stream_config);
        self.sample_format = Some(sample_format);
        self.config = Some(config.clone());
        self.playing.store(true, Ordering::SeqCst);
        if let Err(error) = self.rebuild() {
            self.playing.store(false, Ordering::SeqCst);
            return Err(error);
        }
        Ok(())
    }

    /// Pausa y descarta el stream; se puede volver a `open`.
    fn close(&mut self) -> Result<(), String> {
        self.stop()?;
        self.stream = None;
        Ok(())
    }

    fn play(&mut self) -> Result<(), String> {
        self.start()
    }

    fn pause(&mut self) -> Result<(), String> {
        self.stop()
    }

    fn is_playing(&self) -> bool {
        self.is_playing()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn demo_path() -> String {
        format!("{}/../../assets/audio/demo.wav", env!("CARGO_MANIFEST_DIR"))
    }

    fn playback(clip: AudioClip) -> Playback {
        Playback {
            clip: Arc::new(clip),
            cursor: Arc::new(AtomicUsize::new(0)),
            playing: Arc::new(AtomicBool::new(true)),
            gain_bits: Arc::new(AtomicU32::new(0.5f32.to_bits())),
        }
    }

    #[test]
    fn loads_demo_wav_with_symphonia() {
        let clip = AudioClip::from_path(demo_path()).unwrap();
        assert_eq!(clip.sample_rate, 44_100);
        assert_eq!(clip.channels, 2);
        assert_eq!(clip.frames(), 44_100 * 6);
        assert!((clip.duration_seconds() - 6.0).abs() < 0.01);
        assert!(clip.samples.iter().all(|sample| sample.is_finite()));
        assert!(clip.samples.iter().all(|sample| (-1.0..=1.0).contains(sample)));
    }

    #[test]
    fn from_reader_decodes_wav_bytes() {
        let bytes = std::fs::read(demo_path()).unwrap();
        let from_file = AudioClip::from_path(demo_path()).unwrap();
        let from_reader = AudioClip::from_reader(Cursor::new(bytes)).unwrap();
        assert_eq!(from_reader.sample_rate, from_file.sample_rate);
        assert_eq!(from_reader.channels, from_file.channels);
        assert_eq!(from_reader.samples, from_file.samples);
    }

    #[test]
    fn supported_extensions_cover_dj_formats_but_reject_others() {
        for extension in SUPPORTED_EXTENSIONS {
            assert!(AudioClip::is_supported(format!("/tmp/demo.{extension}")));
            assert!(AudioClip::is_supported(format!("/tmp/DEMO.{}", extension.to_uppercase())));
        }
        assert!(!AudioClip::is_supported("/tmp/notas.txt"));
        assert!(!AudioClip::is_supported("/tmp/sin_extension"));
    }

    #[test]
    fn rejects_missing_or_non_audio_files_without_panicking() {
        assert!(AudioClip::from_path("/tmp/juicy-audio-archivo-inexistente.mp3").is_err());
        let error = AudioClip::from_reader(Cursor::new(b"no soy audio".to_vec())).unwrap_err();
        assert!(error.contains("formato"), "{error}");
    }

    #[test]
    fn fill_loops_and_applies_gain_without_locks() {
        let clip = AudioClip {
            sample_rate: 44_100,
            channels: 2,
            samples: vec![1.0, 0.5, -1.0, -0.5],
        };
        let pb = playback(clip);
        let mut buffer = [0.0f32; 8];
        fill(&mut buffer, &Some(pb.clone()), 2, 44_100);
        assert_eq!(buffer, [0.5, 0.25, -0.5, -0.25, 0.5, 0.25, -0.5, -0.25]);
        assert_eq!(pb.cursor.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn fill_is_silent_when_stopped_or_without_clip() {
        let clip = AudioClip { sample_rate: 44_100, channels: 2, samples: vec![1.0, 1.0] };
        let pb = playback(clip);
        pb.playing.store(false, Ordering::SeqCst);
        let mut buffer = [1.0f32; 4];
        fill(&mut buffer, &Some(pb), 2, 44_100);
        assert_eq!(buffer, [0.0; 4]);

        let mut buffer = [1.0f32; 4];
        fill(&mut buffer, &None, 2, 44_100);
        assert_eq!(buffer, [0.0; 4]);
    }

    #[test]
    fn backend_starts_stopped_with_unit_gain() {
        let backend = CpalBackend::new();
        assert!(!backend.is_playing());
        assert!(!backend.is_open());
        assert_eq!(backend.gain(), 1.0);
        assert_eq!(backend.cursor(), 0);
        assert!(backend.clip().is_none());
        assert!(backend.wav().is_none());
        assert!(!AudioBackend::is_playing(&backend));
    }

    #[test]
    fn gain_is_clamped() {
        let backend = CpalBackend::new();
        backend.set_gain(-1.0);
        assert_eq!(backend.gain(), 0.0);
        backend.set_gain(99.0);
        assert_eq!(backend.gain(), 4.0);
        backend.set_gain(f32::NAN);
        assert_eq!(backend.gain(), 1.0);
    }

    /// Dos backends no comparten estado mutable: cada uno tiene sus propios
    /// atómicos y su propio `Arc<AudioClip>`. Base del demo de dos decks.
    #[test]
    fn two_backends_have_independent_state() {
        let mut first = CpalBackend::new();
        let second = CpalBackend::new();
        first.set_gain(0.25);
        assert_eq!(first.gain(), 0.25);
        assert_eq!(second.gain(), 1.0);

        let clip = AudioClip::from_path(demo_path()).unwrap();
        first.load(clip).unwrap();
        assert!(first.clip().is_some());
        assert!(second.clip().is_none());
        assert_eq!(second.cursor(), 0);
    }

    #[test]
    fn cue_and_cursor_control_the_shared_atomic() {
        let mut backend = CpalBackend::new();
        backend.set_cursor(1234);
        assert_eq!(backend.cursor(), 1234);
        backend.cue();
        assert_eq!(backend.cursor(), 0);
    }

    /// Verificación en hardware real de que dos streams CPAL pueden coexistir.
    /// Ignorada por defecto para que `cargo test --offline` no dependa de ALSA.
    #[test]
    #[ignore = "requiere dispositivo de salida real; ejecutar con --ignored"]
    fn two_cpal_streams_can_coexist() {
        let clip = AudioClip::from_path(demo_path()).unwrap();
        let mut first = CpalBackend::new();
        first.open(&AudioConfig::default()).unwrap();
        first.load(clip.clone()).unwrap();
        let mut second = CpalBackend::new();
        second.open(&AudioConfig::default()).unwrap();
        second.load(clip).unwrap();

        assert!(first.is_playing(), "primer stream activo");
        assert!(second.is_playing(), "segundo stream activo");
        first.set_gain(0.5);
        assert_eq!(first.gain(), 0.5);
        assert_eq!(second.gain(), 1.0);
    }

    /// MP3 real del usuario: se ejecuta solo si existe. Por defecto se busca
    /// `JUICY_TEST_MP3` y, si no está, el primer `.mp3` de `~/Music`.
    #[test]
    #[ignore = "requiere un MP3 real; JUICY_TEST_MP3 o ~/Music/*.mp3"]
    fn decodes_real_mp3_when_available() {
        let path = std::env::var_os("JUICY_TEST_MP3")
            .map(PathBuf::from)
            .or_else(|| {
                let home = std::env::var_os("HOME")?;
                std::fs::read_dir(Path::new(&home).join("Music")).ok()?.flatten().find_map(|entry| {
                    let candidate = entry.path();
                    let is_mp3 = candidate
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("mp3"));
                    (AudioClip::is_supported(&candidate) && is_mp3).then_some(candidate)
                })
            });
        let Some(path) = path else {
            eprintln!("sin MP3 real: define JUICY_TEST_MP3 o coloca uno en ~/Music");
            return;
        };
        assert!(AudioClip::is_supported(&path), "{path:?} no parece MP3");
        let clip = AudioClip::from_path(&path).expect("decodificar MP3 real");
        assert!(clip.sample_rate > 0, "{path:?}");
        assert!(clip.channels >= 1, "{path:?}");
        assert!(!clip.samples.is_empty(), "{path:?}");
        assert!(clip.duration_seconds() > 0.0, "{path:?}");
    }
}
