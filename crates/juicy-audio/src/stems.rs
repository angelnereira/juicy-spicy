//! Separación de stems: bandas en tiempo real ahora, demucs después.
//!
//! [`BandSeparator`] es un cross-over de primer orden con cuatro bandas
//! aplicado **dentro del callback de CPAL**, sin cerrojos: ganancia y mute son
//! atómicos y el estado de los filtros vive en atómicos por canal. Cuando no se
//! ha tocado ningún control la suma de bandas es la señal original, de modo
//! que el comportamiento previo del backend queda intacto.
//!
//! [`DemucsSeparator`] es solo un adaptador: comprueba si `demucs` está en
//! `PATH` y devuelve un error explícito si no está. **No instala nada** y no
//! ejecuta el separador; deja la interfaz lista para conectarlo más adelante.

use crate::AudioClip;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::Arc;

/// Frecuencias de corte del cross-over (Hz): bass/low-mid, low-mid/high y
/// high/air. Cuatro bandas en total.
pub const CROSSOVER_HZ: [f64; 3] = [250.0, 2_000.0, 8_000.0];

/// Nombre del motor en tiempo real, expuesto por el puente.
pub const BAND_ENGINE: &str = "bands";

/// Nombre del ejecutable que se buscará en `PATH` para el adaptador.
pub const DEMUC_EXECUTABLE: &str = "demucs";

/// Los cuatro stems semánticos en orden de banda (de grave a agudo).
///
/// Los nombres antiguos (`low_mid`, `high`, `air`) siguen aceptándose como
/// alias de entrada, pero la salida siempre usa los nombres semánticos.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Stem {
    /// Bajo: < 250 Hz.
    Bass,
    /// Instrumentos: 250 Hz – 2 kHz (armonía y melodía).
    Instruments,
    /// Percusión: 2 kHz – 8 kHz (transitorios y presencia).
    Percussion,
    /// Voz: > 8 kHz (aproximación de voz/aire del cross-over).
    Voice,
}

impl Stem {
    pub const ALL: [Stem; 4] = [
        Stem::Bass,
        Stem::Instruments,
        Stem::Percussion,
        Stem::Voice,
    ];

    /// Nombre canónico usado en JSON y en el snapshot.
    pub fn as_str(self) -> &'static str {
        match self {
            Stem::Bass => "bass",
            Stem::Instruments => "instruments",
            Stem::Percussion => "percussion",
            Stem::Voice => "voice",
        }
    }

    /// Rango de frecuencias legible para la UI.
    pub fn band_label(self) -> &'static str {
        match self {
            Stem::Bass => "<250Hz (bajo)",
            Stem::Instruments => "250-2kHz (instrumentos)",
            Stem::Percussion => "2k-8kHz (percusión)",
            Stem::Voice => ">8kHz (voz)",
        }
    }

    /// Índice 0..=3 en el banco de filtros.
    pub fn index(self) -> usize {
        match self {
            Stem::Bass => 0,
            Stem::Instruments => 1,
            Stem::Percussion => 2,
            Stem::Voice => 3,
        }
    }

    /// Acepta los nombres semánticos y los alias históricos de la UI/DB.
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
            "bass" | "low" | "lows" | "sub" | "subbass" | "bajo" => Ok(Stem::Bass),
            "instruments" | "instrument" | "instrumentos" | "low_mid" | "lowmid" | "mid"
            | "mids" => Ok(Stem::Instruments),
            "percussion" | "perc" | "drums" | "drum" | "high" | "highs" | "treble"
            | "percusión" => Ok(Stem::Percussion),
            "voice" | "voz" | "vo" | "vocal" | "vocals" | "air" => Ok(Stem::Voice),
            other => Err(format!(
                "stem desconocido: {other} (usa voice|bass|instruments|percussion)"
            )),
        }
    }
}

/// Estado de un stem en un instante dado (inmutable, listo para serializar).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct StemState {
    pub stem: Stem,
    /// Ganancia lineal en `[0, 4]`.
    pub gain: f32,
    /// Intensidad normalizada en `[0, 1]`: escala la contribución de la banda.
    pub intensity: f32,
    pub on: bool,
}

/// Banco compartido con el callback: solo `Arc` de atómicos, sin `Mutex`.
#[derive(Clone)]
pub struct StemBank {
    gains: [Arc<AtomicU32>; 4],
    /// Segundo parámetro atómico (0..1), independiente de `gain`.
    intensities: [Arc<AtomicU32>; 4],
    on: [Arc<AtomicU8>; 4],
    enabled: Arc<AtomicBool>,
    /// Tres memorias de paso bajo por canal (canal, etapa del cross-over).
    lp: [[Arc<AtomicU32>; 3]; 2],
}

impl Default for StemBank {
    fn default() -> Self {
        Self {
            gains: std::array::from_fn(|_| Arc::new(AtomicU32::new(1.0f32.to_bits()))),
            intensities: std::array::from_fn(|_| Arc::new(AtomicU32::new(1.0f32.to_bits()))),
            on: std::array::from_fn(|_| Arc::new(AtomicU8::new(1))),
            enabled: Arc::new(AtomicBool::new(false)),
            lp: std::array::from_fn(|_| std::array::from_fn(|_| Arc::new(AtomicU32::new(0)))),
        }
    }
}

impl StemBank {
    /// Fija ganancia lineal y mute de un stem, con intensidad 1.0.
    /// Cualquier control activa el banco; con los valores por defecto la señal
    /// no cambia.
    pub fn set(&self, stem: Stem, gain: f32, on: bool) {
        self.set_with_intensity(stem, gain, 1.0, on);
    }

    /// Fija ganancia, intensidad y mute de un stem. Se usa `intensity` como
    /// segundo parámetro atómico (no se reutiliza `gain`): la contribución de
    /// cada banda es `band * gain * intensity`. `gain` admite `[0, 4]` y
    /// `intensity` está limitado a `[0, 1]`.
    pub fn set_with_intensity(&self, stem: Stem, gain: f32, intensity: f32, on: bool) {
        let gain = if gain.is_finite() { gain.clamp(0.0, 4.0) } else { 1.0 };
        let intensity = if intensity.is_finite() {
            intensity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let index = stem.index();
        self.gains[index].store(gain.to_bits(), Ordering::SeqCst);
        self.intensities[index].store(intensity.to_bits(), Ordering::SeqCst);
        self.on[index].store(u8::from(on), Ordering::SeqCst);
        self.enabled.store(true, Ordering::Release);
    }

    /// Estado actual de un stem.
    pub fn get(&self, stem: Stem) -> StemState {
        let index = stem.index();
        StemState {
            stem,
            gain: f32::from_bits(self.gains[index].load(Ordering::SeqCst)),
            intensity: f32::from_bits(self.intensities[index].load(Ordering::SeqCst)),
            on: self.on[index].load(Ordering::SeqCst) != 0,
        }
    }

    /// Los cuatro stems en orden de banda.
    pub fn states(&self) -> Vec<StemState> {
        Stem::ALL.iter().copied().map(|stem| self.get(stem)).collect()
    }

    /// Activa o desactiva el procesado sin perder los controles.
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Release);
        if !enabled {
            for channel in 0..2 {
                for stage in 0..3 {
                    self.lp[channel][stage].store(0, Ordering::Relaxed);
                }
            }
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }

    /// Coeficientes `alpha = dt/(RC+dt)` para cada corte. Se calculan una vez
    /// por callback, no por muestra.
    pub fn alphas(&self, sample_rate: u32) -> [f32; 3] {
        let dt = 1.0 / f64::from(sample_rate.max(1));
        let mut out = [0f32; 3];
        for (alpha, cutoff) in out.iter_mut().zip(CROSSOVER_HZ) {
            let rc = 1.0 / (std::f64::consts::TAU * cutoff);
            *alpha = (dt / (rc + dt)) as f32;
        }
        out
    }

    /// Aplica el cross-over a una muestra de un canal y devuelve la mezcla de
    /// bandas. Lock-free: apto para el callback de audio en tiempo real.
    pub fn apply(&self, value: f32, channel: usize, alphas: [f32; 3]) -> f32 {
        if !self.enabled.load(Ordering::Acquire) {
            return value;
        }
        let channel = channel.min(1);

        // Tres pasos bajos en cascada: low250, low2k y low8k. La diferencia
        // entre etapas da cada banda; su suma reconstruye la señal original.
        let mut previous = [0f32; 3];
        for (stage, slot) in previous.iter_mut().enumerate() {
            *slot = f32::from_bits(self.lp[channel][stage].load(Ordering::Relaxed));
        }
        let low_250 = previous[0] + alphas[0] * (value - previous[0]);
        let low_2k = previous[1] + alphas[1] * (value - previous[1]);
        let low_8k = previous[2] + alphas[2] * (value - previous[2]);
        self.lp[channel][0].store(low_250.to_bits(), Ordering::Relaxed);
        self.lp[channel][1].store(low_2k.to_bits(), Ordering::Relaxed);
        self.lp[channel][2].store(low_8k.to_bits(), Ordering::Relaxed);

        let bands = [low_250, low_2k - low_250, low_8k - low_2k, value - low_8k];
        let mut mixed = 0.0f32;
        for (index, band) in bands.iter().enumerate() {
            if self.on[index].load(Ordering::Relaxed) != 0 {
                let gain = f32::from_bits(self.gains[index].load(Ordering::Relaxed));
                let intensity = f32::from_bits(self.intensities[index].load(Ordering::Relaxed));
                mixed += band * gain * intensity;
            }
        }
        mixed
    }

    /// Separa un clip en cuatro clips, uno por banda, con este cross-over.
    pub fn separate(&self, clip: &AudioClip) -> Vec<(Stem, AudioClip)> {
        let mut outputs: Vec<AudioClip> = (0..4)
            .map(|_| AudioClip {
                sample_rate: clip.sample_rate,
                channels: clip.channels,
                samples: vec![0.0; clip.samples.len()],
            })
            .collect();
        let alphas = self.alphas(clip.sample_rate);
        // Banco propio con todo en 1.0 para no depender del estado en vivo.
        let bank = Self::default();
        bank.set_enabled(true);
        let channels = clip.channels.max(1) as usize;
        for (frame_index, frame) in clip.samples.chunks(channels).enumerate() {
            for (channel, sample) in frame.iter().enumerate() {
                let mut previous = [0f32; 3];
                for (stage, slot) in previous.iter_mut().enumerate() {
                    *slot = f32::from_bits(bank.lp[channel.min(1)][stage].load(Ordering::Relaxed));
                }
                let low_250 = previous[0] + alphas[0] * (sample - previous[0]);
                let low_2k = previous[1] + alphas[1] * (sample - previous[1]);
                let low_8k = previous[2] + alphas[2] * (sample - previous[2]);
                bank.lp[channel.min(1)][0].store(low_250.to_bits(), Ordering::Relaxed);
                bank.lp[channel.min(1)][1].store(low_2k.to_bits(), Ordering::Relaxed);
                bank.lp[channel.min(1)][2].store(low_8k.to_bits(), Ordering::Relaxed);
                let bands = [low_250, low_2k - low_250, low_8k - low_2k, sample - low_8k];
                for (stem_index, band) in bands.iter().enumerate() {
                    let offset = frame_index * channels + channel;
                    if let Some(output) = outputs.get_mut(stem_index) {
                        output.samples[offset] = *band;
                    }
                }
            }
        }
        Stem::ALL.iter().copied().zip(outputs).collect()
    }
}

/// Contrato común de los separadores. La separación en vivo usa `StemBank`;
/// este trait describe la capacidad y la separación offline.
pub trait StemSeparator: Send + Sync {
    /// `bands` o `demucs`.
    fn name(&self) -> &'static str;
    /// `true` si el motor está disponible en este equipo ahora mismo.
    fn available(&self) -> bool;
    /// Texto corto para `status`/UI.
    fn description(&self) -> String;
    /// Produce un clip por stem. Los motores no disponibles devuelven error.
    fn separate(&self, clip: &AudioClip) -> Result<Vec<(Stem, AudioClip)>, String>;
}

/// Separador real en tiempo real: cuatro bandas con ganancia y mute atómicos.
#[derive(Copy, Clone, Debug, Default)]
pub struct BandSeparator;

impl StemSeparator for BandSeparator {
    fn name(&self) -> &'static str {
        BAND_ENGINE
    }

    fn available(&self) -> bool {
        true
    }

    fn description(&self) -> String {
        "cross-over 4 bandas en tiempo real (<250, 250-2k, 2k-8k, >8k Hz)".to_string()
    }

    fn separate(&self, clip: &AudioClip) -> Result<Vec<(Stem, AudioClip)>, String> {
        let bank = StemBank::default();
        bank.set_enabled(true);
        Ok(bank.separate(clip))
    }
}

/// Adaptador para `demucs` (instalación futura). No ejecuta nada todavía.
#[derive(Clone, Debug)]
pub struct DemucsSeparator {
    executable: String,
}

impl Default for DemucsSeparator {
    fn default() -> Self {
        Self { executable: DEMUC_EXECUTABLE.to_string() }
    }
}

impl DemucsSeparator {
    /// Permite cambiar el nombre del ejecutable (pruebas, instalaciones
    /// personalizadas). No modifica `PATH`.
    pub fn with_executable(executable: impl Into<String>) -> Self {
        Self { executable: executable.into() }
    }

    /// Busca el ejecutable en `PATH` sin ejecutarlo.
    pub fn find_in_path(&self) -> Option<PathBuf> {
        find_in_path(&self.executable)
    }
}

impl StemSeparator for DemucsSeparator {
    fn name(&self) -> &'static str {
        "demucs"
    }

    fn available(&self) -> bool {
        self.find_in_path().is_some()
    }

    fn description(&self) -> String {
        format!(
            "adaptador demucs ({}); separación no activada en esta versión",
            self.find_in_path().map(|path| path.display().to_string()).unwrap_or_else(|| "no disponible".to_string())
        )
    }

    fn separate(&self, _clip: &AudioClip) -> Result<Vec<(Stem, AudioClip)>, String> {
        match self.find_in_path() {
            None => Err(format!(
                "demucs no está en PATH (buscado '{}'); instálalo por fuera de juicy-spicy \
                 y vuelve a intentarlo. Las bandas en tiempo real siguen disponibles.",
                self.executable
            )),
            Some(_) => Err(
                "demucs está en PATH, pero el adaptador aún no ejecuta la separación; \
                 usa el motor 'bands' mientras tanto".to_string(),
            ),
        }
    }
}

fn find_in_path(executable: &str) -> Option<PathBuf> {
    if executable.is_empty() || executable.contains(std::path::MAIN_SEPARATOR) {
        return None;
    }
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(executable);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Comprueba `PATH` y devuelve un error claro si el adaptador no puede usarse.
pub fn check_demucs() -> Result<PathBuf, String> {
    DemucsSeparator::default()
        .find_in_path()
        .ok_or_else(|| format!("demucs no está en PATH; no se instalará automáticamente"))
}

/// Utilidad para inspeccionar un directorio candidato (sin ejecutar nada).
pub fn is_executable_file(path: impl AsRef<Path>) -> bool {
    path.as_ref().is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stem_parse_accepts_semantic_names_and_aliases() {
        assert_eq!(Stem::parse("bass").unwrap(), Stem::Bass);
        assert_eq!(Stem::parse("instruments").unwrap(), Stem::Instruments);
        assert_eq!(Stem::parse("percussion").unwrap(), Stem::Percussion);
        assert_eq!(Stem::parse("voice").unwrap(), Stem::Voice);
        // Alias históricos y de la UI.
        assert_eq!(Stem::parse(" Low-Mid ").unwrap(), Stem::Instruments);
        assert_eq!(Stem::parse("mid").unwrap(), Stem::Instruments);
        assert_eq!(Stem::parse("high").unwrap(), Stem::Percussion);
        assert_eq!(Stem::parse("drums").unwrap(), Stem::Percussion);
        assert_eq!(Stem::parse("air").unwrap(), Stem::Voice);
        assert_eq!(Stem::parse("voz").unwrap(), Stem::Voice);
        assert_eq!(Stem::parse("vo").unwrap(), Stem::Voice);
        assert_eq!(Stem::parse("vocals").unwrap(), Stem::Voice);
        assert!(Stem::parse("sub-grave").is_err());

        let names: Vec<&str> = Stem::ALL.iter().map(|stem| stem.as_str()).collect();
        assert_eq!(names, vec!["bass", "instruments", "percussion", "voice"]);
    }

    #[test]
    fn intensity_scales_the_band_contribution_without_changing_gain() {
        let bank = StemBank::default();
        bank.set_with_intensity(Stem::Bass, 1.0, 1.0, true);
        let alphas = bank.alphas(48_000);
        let mut full = 0.0;
        let mut half = 0.0;
        for _ in 0..256 {
            full = bank.apply(0.5, 0, alphas);
        }
        bank.set_with_intensity(Stem::Bass, 1.0, 0.5, true);
        for _ in 0..256 {
            half = bank.apply(0.5, 0, alphas);
        }
        assert!((full - 0.5).abs() < 0.05, "intensidad 1 dejó {full}");
        assert!((half - 0.25).abs() < 0.05, "intensidad 0.5 dejó {half}");
        let state = bank.get(Stem::Bass);
        assert_eq!(state.gain, 1.0, "el gain no se reutiliza como intensidad");
        assert_eq!(state.intensity, 0.5);
        assert_eq!(bank.get(Stem::Bass).stem.as_str(), "bass");
    }

    #[test]
    fn bank_default_is_transparent_until_a_control_is_touched() {
        let bank = StemBank::default();
        assert!(!bank.enabled());
        assert_eq!(bank.apply(0.75, 0, bank.alphas(44_100)), 0.75);
        bank.set(Stem::Bass, 1.0, true);
        assert!(bank.enabled());
        let states = bank.states();
        assert_eq!(states.len(), 4);
        assert_eq!(states[0].gain, 1.0);
        assert!(states[0].on);
    }

    #[test]
    fn gain_and_mute_change_the_bass_band_in_realtime() {
        let bank = StemBank::default();
        bank.set(Stem::Bass, 1.0, true);
        let alphas = bank.alphas(48_000);
        // Régimen estacionario de una señal constante: toda la energía está
        // en la banda de graves; el resto de bandas tienden a cero.
        let mut muted = 0.0;
        let mut unity = 0.0;
        let mut doubled = 0.0;
        for _ in 0..256 {
            muted = bank.apply(0.5, 0, alphas);
        }
        bank.set(Stem::Bass, 1.0, false);
        for _ in 0..256 {
            muted = bank.apply(0.5, 0, alphas);
        }
        bank.set(Stem::Bass, 1.0, true);
        for _ in 0..256 {
            unity = bank.apply(0.5, 0, alphas);
        }
        bank.set(Stem::Bass, 2.0, true);
        for _ in 0..256 {
            doubled = bank.apply(0.5, 0, alphas);
        }
        assert!(muted.abs() < 0.05, "bass mute dejó {muted}");
        assert!((unity - 0.5).abs() < 0.05, "bass unity dejó {unity}");
        assert!((doubled - 1.0).abs() < 0.1, "bass x2 dejó {doubled}");
    }

    #[test]
    fn band_separator_returns_four_clips_of_the_same_length() {
        let clip = AudioClip {
            sample_rate: 44_100,
            channels: 1,
            samples: vec![0.0, 0.25, 0.5, 0.25, 0.0, -0.25],
        };
        let separator = BandSeparator;
        assert!(separator.available());
        let stems = separator.separate(&clip).unwrap();
        assert_eq!(stems.len(), 4);
        for (stem, part) in stems {
            assert_eq!(part.samples.len(), clip.samples.len());
            assert_eq!(part.sample_rate, clip.sample_rate);
            assert!(!stem.as_str().is_empty());
        }
    }

    #[test]
    fn demucs_adapter_reports_missing_executable_without_installing() {
        let separator = DemucsSeparator::with_executable("juicy-demucs-no-existe-12345");
        assert!(!separator.available());
        let clip = AudioClip { sample_rate: 8_000, channels: 1, samples: vec![0.0; 16] };
        let error = separator.separate(&clip).unwrap_err();
        assert!(error.contains("demucs"), "{error}");
        assert!(error.contains("PATH"), "{error}");
        assert!(check_demucs().is_err() || separator.find_in_path().is_none());
    }
}
