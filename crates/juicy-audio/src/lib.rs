//! Audio para juicy-spicy: decodificación genérica con `symphonia` (MP3, WAV,
//! FLAC, OGG y M4A) y salida en tiempo real con `cpal`.
//!
//! `AudioClip::from_path` detecta el formato por contenido (y por extensión como
//! pista) y entrega muestras `f32` interleavadas normalizadas a `[-1, 1]`.
//! `WavData` sigue disponible como alias público por compatibilidad con la API
//! anterior, aunque ya no está limitado a WAV PCM16.
//!
//! El callback de salida no adquiere cerrojos: el clip se captura en un `Arc`
//! inmutable y el cursor, el estado de reproducción, la ganancia, el filtro,
//! el loop y el destino de grabación son atómicos. `load` reconstruye el stream
//! cuando hace falta, de modo que el callback nunca necesita bloquear para ver
//! un clip nuevo.
//!
//! Efectos: `filter` es un one-pole LP/HP real aplicado por canal en el
//! callback. `echo`, `reverb` y `flanger` son estado + atenuación simple
//! (alcance M3 documentado): no simulan colas ni modulación, solo atenúan la
//! señal para que el control sea audible y verificable sin DSP adicional.

pub mod recorder;
pub mod stems;

mod opus;

pub use recorder::{MasterRecorder, MAX_SLOTS, RING_FRAMES};
pub use stems::{
    check_demucs, BandSeparator, DemucsSeparator, Stem, StemBank, StemSeparator, StemState,
    BAND_ENGINE, CROSSOVER_HZ, DEMUC_EXECUTABLE,
};

use std::fs::File;
use std::io::{Cursor, Read};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, Sample, SampleFormat, Stream, StreamConfig};
use juicy_core::{AudioBackend, AudioConfig, FilterMode};
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;

/// Extensiones que el decodificador acepta (en minúsculas). `aiff` y `opus`
/// se añaden aquí y en el escáner de `juicy-library`; AAC y ALAC se admiten
/// como códecs dentro del contenedor `.m4a`.
pub const SUPPORTED_EXTENSIONS: [&str; 7] = [
    "mp3", "wav", "flac", "ogg", "opus", "m4a", "aiff",
];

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
        let mut probe = Vec::new();
        File::open(path)
            .map_err(|e| format!("no se pudo abrir el archivo {}: {e}", path.display()))?
            .take(128)
            .read_to_end(&mut probe)
            .map_err(|e| format!("no se pudo leer el archivo {}: {e}", path.display()))?;
        // Symphonia 0.6.1 no tiene códec Opus: se detecta por contenido, no
        // solo por extensión, y se usa el decodificador propio.
        if opus::is_ogg_opus(&probe) {
            let bytes = std::fs::read(path)
                .map_err(|e| format!("no se pudo leer el archivo {}: {e}", path.display()))?;
            return opus::decode(&bytes)
                .map_err(|e| format!("{}: {e}", path.display()));
        }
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
        if opus::is_ogg_opus(&bytes) {
            return opus::decode(&bytes);
        }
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

/// Estado del filtro one-pole compartido con el callback. `mode`: 0 = off,
/// 1 = low-pass, 2 = high-pass. Cada canal guarda su memoria (`y`, `x_prev`).
#[derive(Clone)]
struct FilterState {
    mode: Arc<AtomicU8>,
    alpha_bits: Arc<AtomicU32>,
    y: [Arc<AtomicU32>; 2],
    x_prev: [Arc<AtomicU32>; 2],
}

impl Default for FilterState {
    fn default() -> Self {
        Self {
            mode: Arc::new(AtomicU8::new(0)),
            alpha_bits: Arc::new(AtomicU32::new(1.0f32.to_bits())),
            y: std::array::from_fn(|_| Arc::new(AtomicU32::new(0))),
            x_prev: std::array::from_fn(|_| Arc::new(AtomicU32::new(0))),
        }
    }
}

/// Estado compartido con el callback: solo `Arc`s y atómicos.
#[derive(Clone)]
struct Playback {
    clip: Arc<AudioClip>,
    cursor: Arc<AtomicUsize>,
    playing: Arc<AtomicBool>,
    gain_bits: Arc<AtomicU32>,
    attenuation_bits: Arc<AtomicU32>,
    filter: FilterState,
    loop_on: Arc<AtomicBool>,
    loop_start: Arc<AtomicUsize>,
    loop_end: Arc<AtomicUsize>,
    /// Nivel RMS de la salida por canal, en bits de `f32` (VU real).
    rms_bits: [Arc<AtomicU32>; 2],
    stems: StemBank,
    recorder_ref: Arc<Mutex<Option<(Arc<MasterRecorder>, usize)>>>,
}

/// Publica un valor RMS en el atómico compartido del canal. `Relaxed` es
/// suficiente: el VU es telemetría y nunca ordena acceso a otros datos.
fn store_rms(pb: &Playback, channel: usize, value: f32) {
    let value = if value.is_finite() { value.max(0.0) } else { 0.0 };
    pb.rms_bits[channel].store(value.to_bits(), Ordering::Relaxed);
}

/// Llena `data` con el clip en bucle. Sin cerrojos; solo atómicos.
/// Aplica filtro, atenuación de FX, loop y envía la mezcla al grabador.
fn fill<S>(data: &mut [S], playback: &Option<Playback>, channels: usize, sample_rate: u32)
where
    S: Sample + FromSample<f32>,
{
    for sample in data.iter_mut() {
        *sample = S::from_sample(0.0f32);
    }
    let Some(pb) = playback else { return };
    if !pb.playing.load(Ordering::Relaxed) {
        // Salida en silencio: el VU debe caer a cero, no conservar el nivel
        // anterior (no se deriva del BPM ni de ningún otro estado).
        store_rms(pb, 0, 0.0);
        store_rms(pb, 1, 0.0);
        return;
    }
    let clip = &pb.clip;
    let clip_channels = clip.channels.max(1) as usize;
    let frames = clip.frames();
    if frames == 0 || channels == 0 || clip.sample_rate == 0 || sample_rate == 0 {
        store_rms(pb, 0, 0.0);
        store_rms(pb, 1, 0.0);
        return;
    }
    let gain = f32::from_bits(pb.gain_bits.load(Ordering::Relaxed))
        * f32::from_bits(pb.attenuation_bits.load(Ordering::Relaxed));
    let ratio = clip.sample_rate as f64 / sample_rate as f64;
    let mut cursor = pb.cursor.load(Ordering::Relaxed);
    let loop_on = pb.loop_on.load(Ordering::Acquire);
    let loop_start = pb.loop_start.load(Ordering::Relaxed);
    let loop_end = pb.loop_end.load(Ordering::Relaxed);
    let loop_valid = loop_on && loop_start < loop_end && loop_end <= frames;
    let mode = pb.filter.mode.load(Ordering::Relaxed);
    let alpha = f32::from_bits(pb.filter.alpha_bits.load(Ordering::Relaxed));
    // Coeficientes del cross-over de stems: una vez por callback, no por muestra.
    let stem_alphas = pb.stems.alphas(sample_rate);
    // Acumuladores del VU: energía de la señal efectivamente escrita en cada
    // canal de salida. Se publica al final del callback, sin cerrojos.
    let mut vu_sum = [0.0f64; 2];
    let mut vu_count = [0usize; 2];

    for frame in data.chunks_mut(channels) {
        let position = (cursor as f64 * ratio) % frames as f64;
        let first = position as usize;
        let second = (first + 1) % frames;
        let frac = (position - position.floor()) as f32;
        let mut master = [0.0f32; 2];
        for (channel, out) in frame.iter_mut().enumerate() {
            let source = if clip_channels == 1 { 0 } else { channel.min(clip_channels - 1) };
            let a = clip.samples[first * clip_channels + source];
            let b = clip.samples[second * clip_channels + source];
            let mut value = a + (b - a) * frac;
            // Filtro one-pole: LP y += a(x-y); HP y = a(y+x-x_prev).
            if channel < 2 && mode != 0 {
                let mut y = f32::from_bits(pb.filter.y[channel].load(Ordering::Relaxed));
                let previous = f32::from_bits(pb.filter.x_prev[channel].load(Ordering::Relaxed));
                y = if mode == 1 {
                    // LP: y += a·(x-y), a = dt/(RC+dt) (pequeño para cutoff bajo).
                    y + alpha * (value - y)
                } else {
                    // HP: y = (1-a)·(y+x-x_prev); (1-a) = RC/(RC+dt).
                    (1.0 - alpha) * (y + value - previous)
                };
                pb.filter.y[channel].store(y.to_bits(), Ordering::Relaxed);
                pb.filter.x_prev[channel].store(value.to_bits(), Ordering::Relaxed);
                value = y;
            }
            // Stems: cuatro bandas con ganancia/mute atómicos por deck.
            value = pb.stems.apply(value, channel, stem_alphas);
            value *= gain;
            if channel < 2 {
                master[channel] = value;
                let squared = f64::from(value) * f64::from(value);
                if squared.is_finite() {
                    vu_sum[channel] += squared;
                    vu_count[channel] += 1;
                }
            }
            *out = S::from_sample(value);
        }
        if channels == 1 {
            // En mono el mismo nivel alimenta ambos canales del VU.
            master[1] = master[0];
            vu_sum[1] = vu_sum[0];
            vu_count[1] = vu_count[0];
        }
        // try_lock: el callback nunca bloquea; si el productor está cambiando
        // el destino en este instante, ese cuadro simplemente no se graba.
        if let Ok(guard) = pb.recorder_ref.try_lock() {
            if let Some((recorder, slot)) = guard.as_ref() {
                recorder.push_frame(*slot, master);
            }
        }
        cursor = (cursor + 1) % frames;
        if loop_valid && cursor >= loop_end {
            cursor = loop_start;
        }
    }
    pb.cursor.store(cursor, Ordering::Relaxed);
    for channel in 0..2 {
        let rms = if vu_count[channel] > 0 {
            (vu_sum[channel] / vu_count[channel] as f64).sqrt() as f32
        } else {
            0.0
        };
        store_rms(pb, channel, rms);
    }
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
    attenuation_bits: Arc<AtomicU32>,
    filter: FilterState,
    loop_on: Arc<AtomicBool>,
    loop_start: Arc<AtomicUsize>,
    loop_end: Arc<AtomicUsize>,
    /// Nivel RMS por canal escrito por el callback (bits de `f32`).
    rms_bits: [Arc<AtomicU32>; 2],
    stems: StemBank,
    recorder_ref: Arc<Mutex<Option<(Arc<MasterRecorder>, usize)>>>,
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
            attenuation_bits: Arc::new(AtomicU32::new(1.0f32.to_bits())),
            filter: FilterState::default(),
            loop_on: Arc::new(AtomicBool::new(false)),
            loop_start: Arc::new(AtomicUsize::new(0)),
            loop_end: Arc::new(AtomicUsize::new(0)),
            rms_bits: std::array::from_fn(|_| Arc::new(AtomicU32::new(0.0f32.to_bits()))),
            stems: StemBank::default(),
            recorder_ref: Arc::new(Mutex::new(None)),
        }
    }

    fn playback_snapshot(&self) -> Option<Playback> {
        self.clip.as_ref().map(|clip| Playback {
            clip: Arc::clone(clip),
            cursor: Arc::clone(&self.cursor),
            playing: Arc::clone(&self.playing),
            gain_bits: Arc::clone(&self.gain_bits),
            attenuation_bits: Arc::clone(&self.attenuation_bits),
            filter: self.filter.clone(),
            loop_on: Arc::clone(&self.loop_on),
            loop_start: Arc::clone(&self.loop_start),
            loop_end: Arc::clone(&self.loop_end),
            rms_bits: self.rms_bits.clone(),
            stems: self.stems.clone(),
            recorder_ref: Arc::clone(&self.recorder_ref),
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

    /// Pausa la reproducción; conserva el cursor y publica VU a cero.
    ///
    /// Al pausar el stream el callback de CPAL deja de ejecutarse, de modo que
    /// `fill()` ya no puede publicar el silencio. Publicamos el cero aquí para
    /// que el snapshot no congele el último nivel medido.
    pub fn stop(&mut self) -> Result<(), String> {
        self.playing.store(false, Ordering::SeqCst);
        if let Some(pb) = self.playback_snapshot() {
            for channel in 0..2 {
                store_rms(&pb, channel, 0.0);
            }
        }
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

    /// Nivel RMS real de la salida por canal (`[izquierdo, derecho]`), medido
    /// por el callback de CPAL sobre las muestras efectivamente enviadas al
    /// dispositivo. No se deriva del BPM ni de otro estado del deck.
    pub fn rms(&self) -> [f32; 2] {
        std::array::from_fn(|channel| {
            let value = f32::from_bits(self.rms_bits[channel].load(Ordering::Relaxed));
            if value.is_finite() { value.max(0.0) } else { 0.0 }
        })
    }

    /// Clip cargado, si lo hay.
    pub fn clip(&self) -> Option<&AudioClip> {
        self.clip.as_deref()
    }

    /// Alias histórico de [`CpalBackend::clip`].
    pub fn wav(&self) -> Option<&WavData> {
        self.clip()
    }

    /// Sample_rate del stream abierto (o el de configuración, o 44100).
    pub fn sample_rate(&self) -> u32 {
        self.stream_config
            .as_ref()
            .map(|config| config.sample_rate.0)
            .or_else(|| self.config.as_ref().map(|config| config.sample_rate))
            .filter(|rate| *rate > 0)
            .unwrap_or(44_100)
    }

    /// Configura el filtro one-pole del deck. `None` lo desactiva y limpia su
    /// memoria; `value` es un cutoff normalizado `[0, 1]` → 20 Hz..20 kHz.
    pub fn set_filter(&self, mode: Option<FilterMode>, value: f64) {
        let (code, alpha) = match mode {
            None => (0u8, 1.0f32),
            Some(filter_mode) => {
                let normalized = if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.5 };
                let cutoff = 20.0 * 1_000.0f64.powf(normalized);
                let rc = 1.0 / (std::f64::consts::TAU * cutoff);
                let dt = 1.0 / f64::from(self.sample_rate().max(1));
                // Guardamos el coeficiente LP; el HP usa su complemento.
                let coefficient = (dt / (rc + dt)) as f32;
                let code = if filter_mode == FilterMode::Lp { 1 } else { 2 };
                (code, coefficient)
            }
        };
        if code != self.filter.mode.load(Ordering::SeqCst) {
            for channel in 0..2 {
                self.filter.y[channel].store(0, Ordering::SeqCst);
                self.filter.x_prev[channel].store(0, Ordering::SeqCst);
            }
        }
        self.filter.alpha_bits.store(alpha.to_bits(), Ordering::SeqCst);
        self.filter.mode.store(code, Ordering::SeqCst);
    }

    /// Atenuación simple usada por `echo`/`reverb`/`flanger` (alcance M3).
    pub fn set_attenuation(&self, value: f64) {
        let attenuation = if value.is_finite() { value.clamp(0.0, 1.0) as f32 } else { 1.0 };
        self.attenuation_bits.store(attenuation.to_bits(), Ordering::SeqCst);
    }

    /// Define el rango de loop en cuadros del dispositivo y lo activa.
    pub fn set_loop(&self, start: usize, end: usize) {
        self.loop_start.store(start, Ordering::SeqCst);
        self.loop_end.store(end, Ordering::SeqCst);
        self.loop_on.store(true, Ordering::Release);
    }

    /// Desactiva el loop sin mover el cursor.
    pub fn clear_loop(&self) {
        self.loop_on.store(false, Ordering::Release);
    }

    /// `true` si el deck tiene un loop activo.
    pub fn loop_active(&self) -> bool {
        self.loop_on.load(Ordering::Acquire)
    }

    /// Fija la ganancia y el mute de un stem de **este** deck.
    ///
    /// El número de deck se resuelve en el puente (`settings`/`stem_set`):
    /// cada `CpalBackend` es un deck y tiene su propio `StemBank`, por lo que
    /// los controles de uno no afectan a los demás.
    pub fn set_stem(&self, stem: Stem, gain: f32, on: bool) {
        self.stems.set(stem, gain, on);
    }

    /// Igual que [`CpalBackend::set_stem`] con intensidad explícita `[0, 1]`.
    pub fn set_stem_with_intensity(&self, stem: Stem, gain: f32, intensity: f32, on: bool) {
        self.stems.set_with_intensity(stem, gain, intensity, on);
    }

    /// Estados de los cuatro stems de este deck (en orden de banda).
    pub fn stems(&self) -> Vec<StemState> {
        self.stems.states()
    }

    /// Banco de stems compartido con el callback (para pruebas/inspección).
    pub fn stem_bank(&self) -> &StemBank {
        &self.stems
    }

    /// Activa o desactiva el procesado de bandas sin perder los controles.
    pub fn set_stems_enabled(&self, enabled: bool) {
        self.stems.set_enabled(enabled);
    }

    /// Motor de separación usado en tiempo real (`bands`).
    pub fn stem_engine(&self) -> &'static str {
        BAND_ENGINE
    }

    /// Asocia este deck a un slot del grabador master (slot = deck - 1).
    /// Reconstruye el stream para que el callback vea el nuevo destino.
    pub fn attach_recorder(
        &mut self,
        recorder: Arc<MasterRecorder>,
        slot: usize,
    ) -> Result<(), String> {
        if slot >= MAX_SLOTS {
            return Err(format!("slot de grabación fuera de rango: {slot}"));
        }
        // Sin rebuild: el callback lee esta referencia con try_lock.
        if let Ok(mut guard) = self.recorder_ref.lock() {
            *guard = Some((recorder, slot));
        }
        Ok(())
    }

    /// Deja de enviar este deck al grabador (no afecta a la salida).
    pub fn detach_recorder(&mut self) -> Result<(), String> {
        if let Ok(mut guard) = self.recorder_ref.lock() {
            *guard = None;
        }
        Ok(())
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
    use std::fs;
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
            attenuation_bits: Arc::new(AtomicU32::new(1.0f32.to_bits())),
            filter: FilterState::default(),
            loop_on: Arc::new(AtomicBool::new(false)),
            loop_start: Arc::new(AtomicUsize::new(0)),
            loop_end: Arc::new(AtomicUsize::new(0)),
            rms_bits: std::array::from_fn(|_| Arc::new(AtomicU32::new(0.0f32.to_bits()))),
            stems: StemBank::default(),
            recorder_ref: Arc::new(Mutex::new(None)),
        }
    }

    #[test]
    fn callback_publishes_real_vu_from_a_synthetic_clip() {
        let mut backend = CpalBackend::new();
        // Clip sintético: izquierda a plena escala, derecha a media escala.
        backend.load(AudioClip {
            sample_rate: 44_100,
            channels: 2,
            samples: vec![1.0, 0.5, -1.0, -0.5],
        })
        .unwrap();
        backend.set_gain(1.0);
        assert_eq!(backend.rms(), [0.0, 0.0], "sin callback no hay nivel");

        let pb = backend.playback_snapshot().unwrap();
        pb.playing.store(true, Ordering::SeqCst);
        let mut buffer = [0.0f32; 8]; // 4 cuadros estereo
        fill(&mut buffer, &Some(pb), 2, 44_100);

        let [left, right] = backend.rms();
        assert!((left - 1.0).abs() < 1e-6, "RMS izquierdo: {left}");
        assert!((right - 0.5).abs() < 1e-6, "RMS derecho: {right}");
    }

    #[test]
    fn vu_tracks_the_gain_and_falls_to_zero_when_stopped() {
        let mut backend = CpalBackend::new();
        backend.load(AudioClip {
            sample_rate: 44_100,
            channels: 2,
            samples: vec![1.0, 1.0],
        })
        .unwrap();
        backend.set_gain(0.25);
        let pb = backend.playback_snapshot().unwrap();
        pb.playing.store(true, Ordering::SeqCst);
        let mut buffer = [0.0f32; 4];
        fill(&mut buffer, &Some(pb.clone()), 2, 44_100);
        assert_eq!(backend.rms(), [0.25, 0.25], "el VU respeta la ganancia real");

        pb.playing.store(false, Ordering::SeqCst);
        fill(&mut buffer, &Some(pb), 2, 44_100);
        assert_eq!(backend.rms(), [0.0, 0.0], "al parar, silencio y VU a cero");
    }

    #[test]
    fn stop_publishes_zero_vu_without_a_callback() {
        let mut backend = CpalBackend::new();
        backend
            .load(AudioClip {
                sample_rate: 44_100,
                channels: 2,
                samples: vec![0.5, 0.5],
            })
            .unwrap();
        let pb = backend.playback_snapshot().unwrap();
        pb.playing.store(true, Ordering::SeqCst);
        let mut buffer = [0.0f32; 4];
        fill(&mut buffer, &Some(pb), 2, 44_100);
        assert!(backend.rms()[0] > 0.0, "debe haber nivel antes de pausar");

        // Sin stream abierto, el callback no corre: stop() debe publicar el
        // cero por su cuenta para que el snapshot no congele el último nivel.
        backend.stop().unwrap();
        assert_eq!(backend.rms(), [0.0, 0.0], "VU debe caer al pausar sin stream");
    }

    #[test]
    fn vu_is_independent_per_backend() {
        let mut first = CpalBackend::new();
        let mut second = CpalBackend::new();
        let clip = AudioClip { sample_rate: 44_100, channels: 1, samples: vec![0.4; 8] };
        first.load(clip.clone()).unwrap();
        second.load(clip).unwrap();
        first.set_gain(1.0);
        second.set_gain(0.5);

        let first_pb = first.playback_snapshot().unwrap();
        first_pb.playing.store(true, Ordering::SeqCst);
        let mut buffer = [0.0f32; 8];
        fill(&mut buffer, &Some(first_pb), 1, 44_100);
        assert!((first.rms()[0] - 0.4).abs() < 1e-6);
        assert_eq!(second.rms(), [0.0, 0.0], "el otro deck no comparte VU");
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
        // Formatos exigidos por el contrato M5 (comprobación explícita).
        for extension in ["opus", "m4a", "ogg", "mp3", "wav", "flac", "aiff"] {
            assert!(
                AudioClip::is_supported(format!("/tmp/pista.{extension}")),
                ".{extension} debe estar soportado"
            );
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

    #[test]
    fn one_pole_filter_reacts_to_the_control_value() {
        let mut backend = CpalBackend::new();
        let clip = AudioClip {
            sample_rate: 44_100,
            channels: 1,
            samples: vec![1.0, -1.0].repeat(64),
        };
        backend.load(clip).unwrap();

        // LP con cutoff mínimo casi elimina una señal alterna (ruido HF).
        backend.set_filter(Some(FilterMode::Lp), 0.0);
        let pb = backend.playback_snapshot().unwrap();
        pb.playing.store(true, Ordering::SeqCst);
        let mut low = vec![0.0f32; 2_048];
        fill(&mut low, &Some(pb), 1, 44_100);
        assert!(low[2_047].abs() < 0.1, "LP debería atenuar HF: {}", low[2_047]);

        // HP con cutoff máximo deja pasar la alterna tras el transitorio.
        backend.set_filter(Some(FilterMode::Hp), 1.0);
        let pb = backend.playback_snapshot().unwrap();
        pb.playing.store(true, Ordering::SeqCst);
        let mut high = vec![0.0f32; 2_048];
        fill(&mut high, &Some(pb), 1, 44_100);
        assert!(high[2_047].abs() > 0.3, "HP debería pasar HF: {}", high[2_047]);

        backend.set_filter(None, 0.0);
        let pb = backend.playback_snapshot().unwrap();
        assert_eq!(pb.filter.mode.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn loop_wraps_the_playback_cursor() {
        let clip = AudioClip {
            sample_rate: 44_100,
            channels: 1,
            samples: vec![0.25, 0.5, 0.75, 1.0],
        };
        let mut backend = CpalBackend::new();
        backend.load(clip).unwrap();
        backend.set_loop(1, 3);

        let pb = backend.playback_snapshot().unwrap();
        pb.playing.store(true, Ordering::SeqCst);
        let mut buffer = [0.0f32; 8];
        fill(&mut buffer, &Some(pb.clone()), 1, 44_100);
        assert_eq!(pb.cursor.load(Ordering::SeqCst), 2, "debe repetir 1→2→1→2");
        assert_eq!(buffer[0], 0.25, "el loop respeta la ganancia del backend");
        backend.clear_loop();
        assert!(!backend.loop_active());
    }

    #[test]
    fn callback_writes_the_master_mix_without_blocking() {
        let dir = std::env::temp_dir().join(format!(
            "juicy-audio-master-{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("master.wav");
        let _ = fs::remove_file(&path);
        let recorder = Arc::new(MasterRecorder::new());
        let started = recorder.start(&path, 44_100, &[1]).unwrap();
        assert_eq!(started, path);

        let mut backend = CpalBackend::new();
        backend.load(AudioClip {
            sample_rate: 44_100,
            channels: 2,
            samples: vec![0.5, -0.5, 0.5, -0.5],
        })
        .unwrap();
        backend.set_gain(1.0);
        backend.attach_recorder(Arc::clone(&recorder), 0).unwrap();
        let pb = backend.playback_snapshot().unwrap();
        pb.playing.store(true, Ordering::SeqCst);
        let mut buffer = [0.0f32; 16]; // 8 cuadros estereo
        fill(&mut buffer, &Some(pb), 2, 44_100);
        let stopped = recorder.stop().unwrap();
        assert_eq!(stopped, path);
        assert_eq!(recorder.dropped_frames(), 0);

        let mut reader = hound::WavReader::open(&stopped).unwrap();
        let samples: Vec<i16> = reader.samples::<i16>().collect::<Result<_, _>>().unwrap();
        assert_eq!(samples.len(), 16);
        assert_eq!(samples[0], 16_384, "0.5 * 32767 redondeado");
        let _ = fs::remove_dir_all(&dir);
    }
}
