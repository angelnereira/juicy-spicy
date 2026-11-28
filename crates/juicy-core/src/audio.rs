#[derive(Clone, Debug, PartialEq)]
pub struct AudioConfig {
    pub sample_rate: u32,
    pub channels: u16,
    pub latency_ms: u32,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self { sample_rate: 44_100, channels: 2, latency_ms: 10 }
    }
}

impl AudioConfig {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.sample_rate == 0 {
            return Err("sample_rate debe ser mayor que cero");
        }
        if self.channels == 0 {
            return Err("channels debe ser mayor que cero");
        }
        if self.latency_ms == 0 {
            return Err("latency_ms debe ser mayor que cero");
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum AudioStatus {
    #[default]
    Stopped,
    Running { sample_rate: u32 },
}

/// Backend de audio. La implementación concreta (ALSA / CPAL / numerus) se
/// conecta después; el núcleo solo define el contrato.
pub trait AudioBackend {
    fn open(&mut self, config: &AudioConfig) -> Result<(), String>;
    fn close(&mut self) -> Result<(), String>;

    /// Reanuda la reproducción si el backend la soporta. No-op por defecto.
    fn play(&mut self) -> Result<(), String> {
        Ok(())
    }

    /// Pausa la reproducción si el backend la soporta. No-op por defecto.
    fn pause(&mut self) -> Result<(), String> {
        Ok(())
    }

    /// Estado de reproducción. `false` por defecto.
    fn is_playing(&self) -> bool {
        false
    }
}

#[derive(Default)]
pub struct AudioEngine {
    status: AudioStatus,
}

impl AudioEngine {
    pub fn new() -> Self {
        Self { status: AudioStatus::Stopped }
    }

    pub fn start<B: AudioBackend>(
        &mut self,
        backend: &mut B,
        config: &AudioConfig,
    ) -> Result<AudioStatus, String> {
        config.validate().map_err(str::to_string)?;
        backend.open(config)?;
        self.status = AudioStatus::Running { sample_rate: config.sample_rate };
        Ok(self.status.clone())
    }

    pub fn stop<B: AudioBackend>(&mut self, backend: &mut B) -> Result<(), String> {
        backend.close()?;
        self.status = AudioStatus::Stopped;
        Ok(())
    }

    pub fn status(&self) -> &AudioStatus {
        &self.status
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeBackend;
    impl AudioBackend for FakeBackend {
        fn open(&mut self, _: &AudioConfig) -> Result<(), String> { Ok(()) }
        fn close(&mut self) -> Result<(), String> { Ok(()) }
    }

    #[test]
    fn starts_and_stops() {
        let mut engine = AudioEngine::new();
        let mut backend = FakeBackend;
        let cfg = AudioConfig::default();
        assert_eq!(engine.start(&mut backend, &cfg).unwrap(),
                   AudioStatus::Running { sample_rate: 44_100 });
        engine.stop(&mut backend).unwrap();
        assert_eq!(engine.status(), &AudioStatus::Stopped);
    }

    #[test]
    fn rejects_invalid_config() {
        let cfg = AudioConfig { sample_rate: 0, ..Default::default() };
        assert!(cfg.validate().is_err());
    }
}
