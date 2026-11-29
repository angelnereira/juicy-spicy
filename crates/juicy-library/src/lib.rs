//! Biblioteca local de audio de juicy-spicy.
//!
//! Escanea una carpeta (de forma recursiva) en busca de archivos de audio,
//! lee sus etiquetas con `lofty`, calcula la duración real de los WAV con
//! `hound` y estima el BPM mediante detección de picos de energía.
//!
//! Ejemplo:
//!
//! ```no_run
//! use juicy_library::ToMixPlaylist;
//! let tracks = juicy_library::scan_directory("/music")?;
//! let mix = tracks.to_mix_playlist("Mi biblioteca");
//! # Ok::<(), String>(())
//! ```

#![forbid(unsafe_code)]

use juicy_format::{MixPlaylist, MixTrack, MIX_FORMAT, MIX_VERSION};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Extensiones de audio reconocidas por el escáner (en minúsculas).
pub const SUPPORTED_EXTENSIONS: [&str; 5] = ["mp3", "wav", "flac", "ogg", "m4a"];

/// Tamaño de la ventana de análisis de energía, en muestras.
pub const ENERGY_WINDOW: usize = 1024;

/// BPM mínimo/máximo aceptado por el estimador.
pub const MIN_BPM: f64 = 60.0;
pub const MAX_BPM: f64 = 200.0;

/// Número máximo de entradas devueltas por un escaneo por defecto.
///
/// Un directorio con decenas de miles de pistas no puede analizarse entero
/// en una sola petición: `library_scan` limita el resultado a 200 entradas
/// y solo analiza el BPM de esas primeras entradas que quepan en
/// [`DEFAULT_MAX_ANALYSIS_BYTES`].
pub const DEFAULT_SCAN_LIMIT: usize = 200;

/// Tamaño máximo por archivo (50 MiB) para decodificarlo y estimar el BPM.
///
/// Los archivos más grandes se listan igualmente, pero con
/// `estimated_bpm: null` y `analysis: "skipped_large_file"`.
pub const DEFAULT_MAX_ANALYSIS_BYTES: u64 = 50 * 1024 * 1024;

/// Valor usado cuando una etiqueta no está presente en el archivo.
const UNKNOWN_TAG: &str = "Desconocido";

/// Estado del análisis de audio de una pista.
///
/// - `"ok"`: WAV decodificado; `estimated_bpm`/`energy` calculados.
/// - `"metadata_only"`: formato sin decodificador local; solo etiquetas.
/// - `"skipped_large_file"`: supera `max_bytes`; no se decodifica.
/// - `"unavailable"`: el archivo no se pudo leer/analizar.
pub const ANALYSIS_OK: &str = "ok";
pub const ANALYSIS_METADATA_ONLY: &str = "metadata_only";
pub const ANALYSIS_SKIPPED_LARGE_FILE: &str = "skipped_large_file";
pub const ANALYSIS_UNAVAILABLE: &str = "unavailable";

/// Pista local ya analizada. Es el tipo que expone `library_scan` en el puente.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScannedTrack {
    /// Ruta local del archivo (tal como se pasó al escáner).
    pub path: String,
    /// Título de la etiqueta, o nombre del archivo sin extensión.
    pub title: String,
    /// Artista de la etiqueta, o `Desconocido`.
    pub artist: String,
    /// Álbum de la etiqueta, o `Desconocido`.
    pub album: String,
    /// Duración en segundos (`0.0` si no se pudo determinar).
    pub duration_secs: f64,
    /// BPM estimado; `None` si no hay suficientes picos de energía.
    pub estimated_bpm: Option<f64>,
    /// Energía media (RMS normalizado a `[0, 1]`) de la pista.
    pub energy: f64,
    /// Estado del análisis; ver las constantes `ANALYSIS_*`.
    pub analysis: String,
}

/// Límites aplicados durante un escaneo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanOptions {
    /// Máximo de entradas devueltas (las primeras, en orden de ruta).
    pub limit: usize,
    /// Los archivos más grandes que esto no se decodifican para BPM.
    pub max_bytes: u64,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            limit: DEFAULT_SCAN_LIMIT,
            max_bytes: DEFAULT_MAX_ANALYSIS_BYTES,
        }
    }
}

/// Resultado del análisis de audio de un archivo WAV.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AudioAnalysis {
    pub estimated_bpm: Option<f64>,
    pub energy: f64,
}

impl AudioAnalysis {
    /// Analiza un WAV con `hound`: energía RMS y BPM por picos de energía.
    pub fn from_wav(path: impl AsRef<Path>) -> Result<Self, String> {
        analyze_wav(path.as_ref())
    }
}

/// Etiquetas semánticas que no entran en [`ScannedTrack`] para no romper la
/// API pública (y el JSON de `library_scan`). Todas son opcionales.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtraMetadata {
    /// Año del tag `Year`/`RecordingDate`/`ReleaseDate` (primeros 4 dígitos).
    pub year: Option<i64>,
    /// Fecha de lanzamiento completa (`YYYY-MM-DD` si el tag la trae).
    pub release_date: Option<String>,
    /// Clave musical del tag `InitialKey` (p. ej. `Am`, `8B`).
    pub key: Option<String>,
    /// Procedencia declarada en el tag (`EncodedBy`/`Publisher`), si existe.
    pub source: Option<String>,
}

/// Lee las etiquetas semánticas de un archivo sin decodificar el audio.
/// Un archivo sin etiquetas (o ilegible) devuelve campos `None`, nunca error.
pub fn read_extra_metadata(path: impl AsRef<Path>) -> ExtraMetadata {
    use lofty::file::TaggedFileExt;
    use lofty::tag::{ItemKey, Tag};

    let Ok(tagged) = lofty::read_from_path(path.as_ref()) else {
        return ExtraMetadata::default();
    };
    let Some(tag): Option<&Tag> = tagged.primary_tag().or_else(|| tagged.first_tag()) else {
        return ExtraMetadata::default();
    };

    let mut year = None;
    let mut release_date = None;
    for key in [
        ItemKey::Year,
        ItemKey::RecordingDate,
        ItemKey::ReleaseDate,
        ItemKey::OriginalReleaseDate,
    ] {
        let Some(raw) = tag.get_string(key).filter(|raw| !raw.trim().is_empty()) else {
            continue;
        };
        let trimmed = raw.trim();
        if release_date.is_none() && trimmed.len() >= 7 {
            // `YYYY-MM-DD`, `YYYY-MM` o fecha ISO con hora: se conserva la
            // parte de fecha para que la columna sea comparable como texto.
            release_date = Some(trimmed.chars().take(10).collect());
        }
        if year.is_none() {
            let digits: String = trimmed.chars().take_while(char::is_ascii_digit).collect();
            if digits.len() >= 4 {
                if let Ok(parsed) = digits[..4].parse::<i64>() {
                    if (1900..=2100).contains(&parsed) {
                        year = Some(parsed);
                    }
                }
            }
        }
    }

    ExtraMetadata {
        year,
        release_date,
        key: tag
            .get_string(ItemKey::InitialKey)
            .filter(|value| !value.trim().is_empty())
            .map(|value| value.trim().to_string()),
        source: tag
            .get_string(ItemKey::EncodedBy)
            .or_else(|| tag.get_string(ItemKey::Publisher))
            .filter(|value| !value.trim().is_empty())
            .map(|value| value.trim().to_string()),
    }
}

/// Analiza un WAV: energía RMS y BPM estimado a partir de ventanas de
/// `ENERGY_WINDOW` muestras y los intervalos entre picos de energía.
pub fn analyze_wav(path: &Path) -> Result<AudioAnalysis, String> {
    let mut reader = hound::WavReader::open(path)
        .map_err(|e| format!("no se pudo abrir WAV {}: {e}", path.display()))?;
    let spec = reader.spec();
    let sample_rate = f64::from(spec.sample_rate);
    if sample_rate <= 0.0 {
        return Err(format!("sample_rate inválido en {}: {sample_rate}", path.display()));
    }

    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader
            .samples::<f32>()
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("no se pudieron leer muestras de {}: {e}", path.display()))?,
        hound::SampleFormat::Int => {
            let divisor = 2f32.powi(i32::from(spec.bits_per_sample).saturating_sub(1));
            reader
                .samples::<i32>()
                .map(|sample| {
                    sample
                        .map(|value| value as f32 / divisor)
                        .map_err(|e| format!("no se pudieron leer muestras de {}: {e}", path.display()))
                })
                .collect::<Result<Vec<_>, _>>()?
        }
    };

    let mono = downmix(&samples, usize::from(spec.channels).max(1));
    Ok(AudioAnalysis {
        estimated_bpm: estimate_bpm(&mono, sample_rate),
        energy: rms(&mono),
    })
}

/// Escanea `path` de forma recursiva y devuelve **como máximo 200 entradas**
/// (las primeras en orden de ruta), con análisis de BPM solo para los archivos
/// que no superen los 50 MiB. Equivale a
/// `scan_directory_with_options(path, ScanOptions::default())`.
///
/// Las extensiones aceptadas son `mp3`, `wav`, `flac`, `ogg` y `m4a`
/// (sin distinción de mayúsculas). Un archivo que no se puede analizar se
/// conserva como pista con metadatos mínimos en lugar de abortar el escaneo.
/// Para bibliotecas grandes usa [`scan_directory_with_options`] con otro
/// `limit`: el análisis de BPM es secuencial y caro.
pub fn scan_directory(path: impl AsRef<Path>) -> Result<Vec<ScannedTrack>, String> {
    scan_directory_with_options(path, ScanOptions::default())
}

/// Versión configurable de [`scan_directory`].
///
/// `limit` acota el número de pistas devueltas (y por tanto cuántas se
/// analizan). `max_bytes` evita decodificar archivos enormes: se listan con
/// `estimated_bpm: null` y `analysis: "skipped_large_file"`. Los formatos sin
/// decodificador local se devuelven con `analysis: "metadata_only"`.
pub fn scan_directory_with_options(
    path: impl AsRef<Path>,
    options: ScanOptions,
) -> Result<Vec<ScannedTrack>, String> {
    let root = path.as_ref();
    if !root.is_dir() {
        return Err(format!("la ruta no es un directorio: {}", root.display()));
    }

    let mut files = Vec::new();
    collect_audio_files(root, &mut files)?;
    files.sort();
    files.truncate(options.limit);

    Ok(files
        .iter()
        .map(|path| scan_file(path, options.max_bytes))
        .collect())
}

/// Convierte un conjunto de pistas escaneadas en una playlist `.mix` de
/// `juicy-format` (solo metadatos, sin audio).
pub fn to_mix_playlist(tracks: &[ScannedTrack], name: impl Into<String>) -> MixPlaylist {
    let name = name.into();
    let source_url = tracks
        .first()
        .and_then(|track| Path::new(&track.path).parent())
        .map(|parent| format!("file://{}", parent.display()))
        .unwrap_or_default();

    MixPlaylist {
        format: MIX_FORMAT.to_string(),
        version: MIX_VERSION,
        name: name.clone(),
        source_url,
        playlist_id: format!("local:{name}"),
        tracks: tracks
            .iter()
            .enumerate()
            .map(|(index, track)| MixTrack {
                video_id: track.path.clone(),
                title: track.title.clone(),
                artist: track.artist.clone(),
                duration: iso_duration(track.duration_secs),
                position: index as u64 + 1,
            })
            .collect(),
    }
}

/// Permite escribir `tracks.to_mix_playlist("Mi biblioteca")` sobre un
/// `Vec<ScannedTrack>` o un `[ScannedTrack]`.
pub trait ToMixPlaylist {
    fn to_mix_playlist(&self, name: impl Into<String>) -> MixPlaylist;
}

impl ToMixPlaylist for [ScannedTrack] {
    fn to_mix_playlist(&self, name: impl Into<String>) -> MixPlaylist {
        to_mix_playlist(self, name)
    }
}

fn collect_audio_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("no se pudo leer el directorio {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry
            .map_err(|e| format!("no se pudo leer una entrada de {}: {e}", dir.display()))?;
        let file_type = entry
            .file_type()
            .map_err(|e| format!("no se pudo inspeccionar {}: {e}", entry.path().display()))?;
        if file_type.is_dir() {
            collect_audio_files(&entry.path(), out)?;
        } else if file_type.is_file() && is_audio(&entry.path()) {
            out.push(entry.path());
        }
    }
    Ok(())
}

fn is_audio(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    SUPPORTED_EXTENSIONS.contains(&ext.as_str())
}

fn scan_file(path: &Path, max_bytes: u64) -> ScannedTrack {
    let fallback_title = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("pista")
        .to_string();
    let mut title = fallback_title;
    let mut artist = UNKNOWN_TAG.to_string();
    let mut album = UNKNOWN_TAG.to_string();
    let mut duration_secs = 0.0;

    // `lofty` lee etiquetas y propiedades sin decodificar el audio; funciona
    // también con archivos grandes (solo lee el cabezal y los tags).
    let mut metadata_ok = false;
    if let Ok(tagged) = lofty::read_from_path(path) {
        use lofty::file::{AudioFile, TaggedFileExt};
        use lofty::tag::Accessor;

        let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
        if let Some(tag_title) = tag.and_then(|tag| tag.title()).filter(|v| !v.trim().is_empty()) {
            title = tag_title.to_string();
        }
        if let Some(tag_artist) = tag.and_then(|tag| tag.artist()).filter(|v| !v.trim().is_empty()) {
            artist = tag_artist.to_string();
        }
        if let Some(tag_album) = tag.and_then(|tag| tag.album()).filter(|v| !v.trim().is_empty()) {
            album = tag_album.to_string();
        }
        duration_secs = tagged.properties().duration().as_secs_f64();
        metadata_ok = true;
    }

    // Límite duro: nunca decodificamos archivos por encima de `max_bytes`.
    let too_large = fs::metadata(path)
        .map(|metadata| metadata.len() > max_bytes)
        .unwrap_or(false);
    let (analysis, estimated_bpm, energy) = if too_large {
        (ANALYSIS_SKIPPED_LARGE_FILE, None, 0.0)
    } else if is_wav(path) {
        match analyze_wav(path) {
            Ok(result) => {
                if duration_secs <= 0.0 {
                    duration_secs = wav_duration(path).unwrap_or(0.0);
                }
                (ANALYSIS_OK, result.estimated_bpm, result.energy)
            }
            Err(_) => (ANALYSIS_UNAVAILABLE, None, 0.0),
        }
    } else if metadata_ok {
        // MP3/FLAC/OGG/M4A: etiquetas sí, BPM no (no hay decodificador aquí).
        (ANALYSIS_METADATA_ONLY, None, 0.0)
    } else {
        (ANALYSIS_UNAVAILABLE, None, 0.0)
    };

    ScannedTrack {
        path: path.to_string_lossy().into_owned(),
        title,
        artist,
        album,
        duration_secs,
        estimated_bpm,
        energy,
        analysis: analysis.to_string(),
    }
}

fn is_wav(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"))
}

fn wav_duration(path: &Path) -> Option<f64> {
    let reader = hound::WavReader::open(path).ok()?;
    let spec = reader.spec();
    if spec.sample_rate == 0 {
        return None;
    }
    Some(reader.duration() as f64 / f64::from(spec.sample_rate))
}

/// Mezcla los canales a mono y normaliza la muestra a `[-1, 1]`.
fn downmix(samples: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return samples.to_vec();
    }
    samples
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32)
        .collect()
}

/// Energía RMS de una señal normalizada.
fn rms(samples: &[f32]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum = samples.iter().map(|sample| f64::from(*sample) * f64::from(*sample)).sum::<f64>();
    (sum / samples.len() as f64).sqrt()
}

/// Estima el BPM buscando picos en la envolvente de energía y tomando la
/// mediana de los intervalos entre picos. Si no hay suficientes picos, usa
/// autocorrelación de la envolvente.
fn estimate_bpm(samples: &[f32], sample_rate: f64) -> Option<f64> {
    if samples.len() < ENERGY_WINDOW * 4 || sample_rate <= 0.0 {
        return None;
    }

    let envelope: Vec<f64> = samples
        .chunks(ENERGY_WINDOW)
        .map(|window| {
            let sum = window.iter().map(|s| f64::from(*s) * f64::from(*s)).sum::<f64>();
            (sum / window.len() as f64).sqrt()
        })
        .collect();
    let peak_energy = envelope.iter().copied().fold(0.0f64, f64::max);
    if peak_energy <= 0.0 {
        return None;
    }
    let mean_energy = envelope.iter().sum::<f64>() / envelope.len() as f64;
    let threshold = mean_energy + 0.35 * (peak_energy - mean_energy);

    let mut peaks: Vec<usize> = Vec::new();
    for index in 1..envelope.len().saturating_sub(1) {
        if envelope[index] >= threshold
            && envelope[index] >= envelope[index - 1]
            && envelope[index] > envelope[index + 1]
        {
            let start = index * ENERGY_WINDOW;
            let end = (start + ENERGY_WINDOW).min(samples.len());
            let offset = samples[start..end]
                .iter()
                .enumerate()
                .max_by(|(_, a), (_, b)| a.abs().total_cmp(&b.abs()))
                .map(|(offset, _)| offset)
                .unwrap_or(0);
            peaks.push(start + offset);
        }
    }

    // Un mismo golpe puede repartirse entre dos ventanas: se conserva solo
    // el primer pico de cada grupo (separación mínima de 0.25 s = 240 BPM).
    let min_gap = (sample_rate * 0.25) as usize;
    let mut deduped: Vec<usize> = Vec::new();
    for peak in peaks {
        if deduped.last().is_none_or(|last| peak.saturating_sub(*last) >= min_gap) {
            deduped.push(peak);
        }
    }

    let mut intervals: Vec<f64> = deduped
        .windows(2)
        .map(|pair| (pair[1] - pair[0]) as f64 / sample_rate)
        .filter(|seconds| (0.3..=1.0).contains(seconds)) // 60..200 BPM
        .collect();
    if !intervals.is_empty() {
        intervals.sort_by(|a, b| a.total_cmp(b));
        let median = intervals[intervals.len() / 2];
        return Some(clamp_bpm(60.0 / median));
    }

    autocorrelate_bpm(&envelope, sample_rate)
}

/// Autocorrelación de la envolvente para señales sin picos aislados.
fn autocorrelate_bpm(envelope: &[f64], sample_rate: f64) -> Option<f64> {
    let mean = envelope.iter().sum::<f64>() / envelope.len() as f64;
    let centered: Vec<f64> = envelope.iter().map(|energy| energy - mean).collect();
    let windows_per_second = sample_rate / ENERGY_WINDOW as f64;
    let min_lag = (windows_per_second * 0.3).ceil() as usize; // 200 BPM
    let max_lag = (windows_per_second).floor() as usize; // 60 BPM
    if min_lag < 1 || max_lag <= min_lag || envelope.len() < max_lag * 2 {
        return None;
    }

    let mut best_lag = 0usize;
    let mut best_score = f64::NEG_INFINITY;
    for lag in min_lag..=max_lag {
        let score: f64 = centered[lag..]
            .iter()
            .zip(centered[..centered.len() - lag].iter())
            .map(|(a, b)| a * b)
            .sum();
        if score > best_score {
            best_score = score;
            best_lag = lag;
        }
    }
    if best_lag == 0 || best_score <= 0.0 {
        return None;
    }

    // Interpolación parabólica para no quedar limitado a la resolución de
    // la ventana (≈23 ms a 44.1 kHz).
    let refined = parabolic_peak(&centered, best_lag);
    let seconds = refined * ENERGY_WINDOW as f64 / sample_rate;
    if seconds <= 0.0 {
        return None;
    }
    Some(clamp_bpm(60.0 / seconds))
}

fn parabolic_peak(values: &[f64], index: usize) -> f64 {
    if index == 0 || index + 1 >= values.len() {
        return index as f64;
    }
    let left = values[index - 1];
    let center = values[index];
    let right = values[index + 1];
    let denominator = left - 2.0 * center + right;
    if denominator.abs() < f64::EPSILON {
        return index as f64;
    }
    index as f64 + 0.5 * (left - right) / denominator
}

fn clamp_bpm(bpm: f64) -> f64 {
    if !bpm.is_finite() {
        return MIN_BPM;
    }
    (bpm.clamp(MIN_BPM, MAX_BPM) * 10.0).round() / 10.0
}

/// Duración en formato ISO-8601 (`PT3M27S`), como la de YouTube Data API.
fn iso_duration(seconds: f64) -> Option<String> {
    if !seconds.is_finite() || seconds <= 0.0 {
        return None;
    }
    let total = seconds.round() as u64;
    let minutes = total / 60;
    let secs = total % 60;
    match (minutes, secs) {
        (0, 0) => None,
        (0, s) => Some(format!("PT{s}S")),
        (m, 0) => Some(format!("PT{m}M")),
        (m, s) => Some(format!("PT{m}M{s}S")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hound::{SampleFormat, WavSpec, WavWriter};
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("juicy-library-{}-{id}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// WAV sintético: un clic corto cada `60.0 / bpm` segundos.
    fn write_click_track(path: &Path, bpm: f64, seconds: f64) {
        let spec = WavSpec {
            channels: 1,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        };
        let mut writer = WavWriter::create(path, spec).unwrap();
        let beat = (60.0 / bpm) * 44_100.0;
        let total = (seconds * 44_100.0) as usize;
        for frame in 0..total {
            let is_beat = (frame as f64 - beat * (frame as f64 / beat).round()).abs() < 0.5;
            let sample: i16 = if is_beat { 24_000 } else { 0 };
            writer.write_sample(sample).unwrap();
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn scan_directory_finds_nested_wav_and_estimates_bpm() {
        let dir = TempDir::new();
        let nested = dir.0.join("sub");
        fs::create_dir_all(&nested).unwrap();
        let wav = nested.join("click-120.wav");
        write_click_track(&wav, 120.0, 6.0);
        fs::write(nested.join("notas.txt"), "ignorar").unwrap();

        let tracks = scan_directory(&dir.0).unwrap();
        assert_eq!(tracks.len(), 1);
        let track = &tracks[0];
        assert_eq!(track.path, wav.to_string_lossy());
        assert_eq!(track.title, "click-120");
        assert_eq!(track.artist, UNKNOWN_TAG);
        assert!((track.duration_secs - 6.0).abs() < 0.01, "duración {}", track.duration_secs);
        let bpm = track.estimated_bpm.expect("debe estimar BPM");
        assert!((bpm - 120.0).abs() < 3.0, "bpm estimado {bpm}");
        assert!(track.energy > 0.0);
        assert_eq!(track.analysis, ANALYSIS_OK);
    }

    #[test]
    fn scan_limit_caps_the_number_of_entries() {
        let dir = TempDir::new();
        for name in ["a.wav", "b.wav", "c.wav"] {
            write_click_track(&dir.0.join(name), 128.0, 1.0);
        }
        assert_eq!(scan_directory(&dir.0).unwrap().len(), 3);
        let limited = scan_directory_with_options(
            &dir.0,
            ScanOptions { limit: 2, ..ScanOptions::default() },
        )
        .unwrap();
        assert_eq!(limited.len(), 2, "el límite acota las entradas devueltas");
        assert!(limited[0].path.ends_with("a.wav"));
        assert!(limited[1].path.ends_with("b.wav"));
    }

    #[test]
    fn large_files_are_listed_but_never_decoded() {
        let dir = TempDir::new();
        let huge = dir.0.join("grande.wav");
        let file = fs::File::create(&huge).unwrap();
        // Archivo disperso: ocupa 50 MiB + 1 según metadata, sin escribir datos.
        file.set_len(DEFAULT_MAX_ANALYSIS_BYTES + 1).unwrap();

        let tracks = scan_directory(&dir.0).unwrap();
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].analysis, ANALYSIS_SKIPPED_LARGE_FILE);
        assert_eq!(tracks[0].estimated_bpm, None);
        assert_eq!(tracks[0].energy, 0.0);
    }

    #[test]
    fn analyze_wav_rejects_missing_file() {
        let dir = TempDir::new();
        assert!(analyze_wav(&dir.0.join("no.wav")).is_err());
        assert!(scan_directory(&dir.0.join("no-dir")).is_err());
    }

    #[test]
    fn to_mix_playlist_maps_local_tracks() {
        let dir = TempDir::new();
        let wav = dir.0.join("a.wav");
        write_click_track(&wav, 100.0, 2.0);
        let tracks = scan_directory(&dir.0).unwrap();

        let mix = tracks.to_mix_playlist("Local");
        assert_eq!(mix.format, MIX_FORMAT);
        assert_eq!(mix.version, MIX_VERSION);
        assert_eq!(mix.name, "Local");
        assert_eq!(mix.tracks.len(), 1);
        assert_eq!(mix.tracks[0].position, 1);
        assert_eq!(mix.tracks[0].video_id, wav.to_string_lossy());
        assert_eq!(mix.tracks[0].title, "a");
        assert_eq!(mix.tracks[0].duration.as_deref(), Some("PT2S"));

        let mix2 = to_mix_playlist(&tracks, "Otra");
        assert_eq!(mix2.name, "Otra");
        assert_eq!(mix2.playlist_id, "local:Otra");
    }

    #[test]
    fn iso_duration_formats_minutes_and_seconds() {
        assert_eq!(iso_duration(207.0).as_deref(), Some("PT3M27S"));
        assert_eq!(iso_duration(45.4).as_deref(), Some("PT45S"));
        assert_eq!(iso_duration(120.0).as_deref(), Some("PT2M"));
        assert_eq!(iso_duration(0.0), None);
    }
}
