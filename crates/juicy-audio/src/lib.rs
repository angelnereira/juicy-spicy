//! Audio para juicy-spicy: WAV PCM16 leído con `hound` y salida en tiempo real
//! con `cpal`.
//!
//! El callback de salida no adquiere cerrojos: el WAV se captura en un `Arc`
//! inmutable y el cursor, el estado de reproducción y la ganancia son atómicos.
//! `load` reconstruye el stream cuando hace falta, de modo que el callback
//! nunca necesita bloquear para ver un WAV nuevo.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, Sample, SampleFormat, Stream, StreamConfig};
use hound::{SampleFormat as HoundSampleFormat, WavReader};
use juicy_core::{AudioBackend, AudioConfig};

/// PCM16 estereo típico, datos interleavados y normalizados a `[-1, 1]`.
#[derive(Clone, Debug, PartialEq)]
pub struct WavData {
    pub sample_rate: u32,
    pub channels: u16,
    /// Muestras interleavadas por canal, en `f32`.
    pub samples: Vec<f32>,
}

impl WavData {
    /// Carga un WAV desde disco. Solo acepta PCM entero de 16 bits.
    pub fn from_path(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let file = File::open(path)
            .map_err(|e| format!("no se pudo abrir WAV {}: {e}", path.display()))?;
        Self::from_reader(BufReader::new(file))
    }

    /// Carga un WAV desde cualquier `Read`.
    pub fn from_reader<R: std::io::Read>(reader: R) -> Result<Self, String> {
        let mut reader = WavReader::new(reader).map_err(|e| format!("WAV inválido: {e}"))?;
        let spec = reader.spec();
        if spec.sample_format != HoundSampleFormat::Int || spec.bits_per_sample != 16 {
            return Err(format!(
                "se requiere WAV PCM16; formato={:?}, bits={}",
                spec.sample_format, spec.bits_per_sample
            ));
        }
        if spec.sample_rate == 0 || spec.channels == 0 {
            return Err("WAV con sample_rate o canales inválidos".into());
        }
        let duration = reader.duration();
        let mut samples = Vec::with_capacity(duration as usize * spec.channels as usize);
        for sample in reader.samples::<i16>() {
            let value = sample.map_err(|e| format!("muestra WAV corrupta: {e}"))?;
            samples.push(value as f32 / 32768.0);
        }
        Ok(Self { sample_rate: spec.sample_rate, channels: spec.channels, samples })
    }

    /// Número de cuadros (un cuadro = una muestra por canal).
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1) as usize
    }

    /// Duración en segundos.
    pub fn duration_seconds(&self) -> f64 {
        self.frames() as f64 / self.sample_rate.max(1) as f64
    }
}

/// Estado compartido con el callback: solo `Arc`s y atómicos.
#[derive(Clone)]
struct Playback {
    wav: Arc<WavData>,
    cursor: Arc<AtomicUsize>,
    playing: Arc<AtomicBool>,
    gain_bits: Arc<AtomicU32>,
}

/// Llena `data` con el WAV en bucle. Sin cerrojos; solo atómicos.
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
    let wav = &pb.wav;
    let wav_channels = wav.channels.max(1) as usize;
    let frames = wav.frames();
    if frames == 0 || channels == 0 || wav.sample_rate == 0 || sample_rate == 0 {
        return;
    }
    let gain = f32::from_bits(pb.gain_bits.load(Ordering::Relaxed));
    let ratio = wav.sample_rate as f64 / sample_rate as f64;
    let mut cursor = pb.cursor.load(Ordering::Relaxed);

    for frame in data.chunks_mut(channels) {
        let position = (cursor as f64 * ratio) % frames as f64;
        let first = position as usize;
        let second = (first + 1) % frames;
        let frac = (position - position.floor()) as f32;
        for (channel, out) in frame.iter_mut().enumerate() {
            let source = if wav_channels == 1 { 0 } else { channel.min(wav_channels - 1) };
            let a = wav.samples[first * wav_channels + source];
            let b = wav.samples[second * wav_channels + source];
            *out = S::from_sample((a + (b - a) * frac) * gain);
        }
        cursor = (cursor + 1) % frames;
    }
    pb.cursor.store(cursor, Ordering::Relaxed);
}

fn err_callback(error: cpal::StreamError) {
    eprintln!("juicy-audio: error en el stream de salida: {error}");
}

/// Backend CPAL. Implementa `juicy_core::AudioBackend` y añade control real
/// de reproducción, ganancia y carga de WAV.
pub struct CpalBackend {
    device: Option<Device>,
    stream: Option<Stream>,
    stream_config: Option<StreamConfig>,
    sample_format: Option<SampleFormat>,
    config: Option<AudioConfig>,
    wav: Option<Arc<WavData>>,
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
    /// Crea un backend detenido, con ganancia 1.0 y sin WAV cargado.
    pub fn new() -> Self {
        Self {
            device: None,
            stream: None,
            stream_config: None,
            sample_format: None,
            config: None,
            wav: None,
            cursor: Arc::new(AtomicUsize::new(0)),
            playing: Arc::new(AtomicBool::new(false)),
            gain_bits: Arc::new(AtomicU32::new(1.0f32.to_bits())),
        }
    }

    fn playback_snapshot(&self) -> Option<Playback> {
        self.wav.as_ref().map(|wav| Playback {
            wav: Arc::clone(wav),
            cursor: Arc::clone(&self.cursor),
            playing: Arc::clone(&self.playing),
            gain_bits: Arc::clone(&self.gain_bits),
        })
    }

    /// Reconstruye el stream para reflejar un WAV nuevo. No adquiere cerrojos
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

    /// Carga un WAV y reinicia el cursor. Si ya hay stream, lo reconstruye.
    pub fn load(&mut self, wav: WavData) -> Result<(), String> {
        self.wav = Some(Arc::new(wav));
        self.cursor.store(0, Ordering::SeqCst);
        if self.stream.is_some() {
            self.rebuild()?;
        }
        Ok(())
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

    /// WAV cargado, si lo hay.
    pub fn wav(&self) -> Option<&WavData> {
        self.wav.as_deref()
    }
}

impl AudioBackend for CpalBackend {
    /// Abre el dispositivo de salida por defecto y construye el stream.
    /// El stream queda reproduciéndose (silencio si aún no hay WAV).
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

    fn demo_path() -> String {
        format!("{}/../../assets/audio/demo.wav", env!("CARGO_MANIFEST_DIR"))
    }

    fn playback(wav: WavData) -> Playback {
        Playback {
            wav: Arc::new(wav),
            cursor: Arc::new(AtomicUsize::new(0)),
            playing: Arc::new(AtomicBool::new(true)),
            gain_bits: Arc::new(AtomicU32::new(0.5f32.to_bits())),
        }
    }

    #[test]
    fn loads_pcm16_demo_wav() {
        let wav = WavData::from_path(demo_path()).unwrap();
        assert_eq!(wav.sample_rate, 44_100);
        assert_eq!(wav.channels, 2);
        assert_eq!(wav.frames(), 44_100 * 6);
        assert!((wav.duration_seconds() - 6.0).abs() < 0.01);
    }

    #[test]
    fn fill_loops_and_applies_gain_without_locks() {
        let wav = WavData {
            sample_rate: 44_100,
            channels: 2,
            samples: vec![1.0, 0.5, -1.0, -0.5],
        };
        let pb = playback(wav);
        let mut buffer = [0.0f32; 8];
        fill(&mut buffer, &Some(pb.clone()), 2, 44_100);
        assert_eq!(buffer, [0.5, 0.25, -0.5, -0.25, 0.5, 0.25, -0.5, -0.25]);
        assert_eq!(pb.cursor.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn fill_is_silent_when_stopped_or_without_wav() {
        let wav = WavData { sample_rate: 44_100, channels: 2, samples: vec![1.0, 1.0] };
        let pb = playback(wav);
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
        assert_eq!(backend.gain(), 1.0);
        assert_eq!(backend.cursor(), 0);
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
    /// atómicos y su propio `Arc<WavData>`. Base del demo de dos decks.
    #[test]
    fn two_backends_have_independent_state() {
        let mut first = CpalBackend::new();
        let second = CpalBackend::new();
        first.set_gain(0.25);
        assert_eq!(first.gain(), 0.25);
        assert_eq!(second.gain(), 1.0);

        let wav = WavData::from_path(demo_path()).unwrap();
        first.load(wav).unwrap();
        assert!(first.wav().is_some());
        assert!(second.wav().is_none());
        assert_eq!(second.cursor(), 0);
    }

    /// Verificación en hardware real de que dos streams CPAL pueden coexistir.
    /// Ignorada por defecto para que `cargo test --offline` no dependa de ALSA.
    #[test]
    #[ignore = "requiere dispositivo de salida real; ejecutar con --ignored"]
    fn two_cpal_streams_can_coexist() {
        let wav = WavData::from_path(demo_path()).unwrap();
        let mut first = CpalBackend::new();
        first.open(&AudioConfig::default()).unwrap();
        first.load(wav.clone()).unwrap();
        let mut second = CpalBackend::new();
        second.open(&AudioConfig::default()).unwrap();
        second.load(wav).unwrap();

        assert!(first.is_playing(), "primer stream activo");
        assert!(second.is_playing(), "segundo stream activo");
        first.set_gain(0.5);
        assert_eq!(first.gain(), 0.5);
        assert_eq!(second.gain(), 1.0);
    }
}
