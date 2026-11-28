//! Configuración persistente del producto (sin secretos).
//!
//! Se guarda como JSON legible en `~/.config/juicy-spicy/settings.json`.
//! El directorio se crea con permisos `0700` y el archivo con `0600`.
//! `JUICY_CONFIG_DIR` permite redirigir el directorio (útil en pruebas).

use serde::{Deserialize, Serialize};
use std::env;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Preferencias locales. Nunca contiene credenciales ni tokens.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Host en el que escucha el puente TCP.
    pub bridge_host: String,
    /// Puerto en el que escucha el puente TCP.
    pub bridge_port: u16,
    /// Latencia deseada del motor de audio, en milisegundos.
    pub audio_latency_ms: u32,
    /// Semilla opcional del tema visual.
    pub theme_seed: Option<String>,
    /// Último proyecto `.jsmx` abierto, si hubo uno.
    pub last_project: Option<String>,
    /// Ajuste automático al BPM al cargar una pista (activado por defecto).
    #[serde(default = "default_quantize")]
    pub quantize: bool,
    /// Inicio automático de la reproducción al cargar una pista.
    #[serde(default)]
    pub autoplay: bool,
    /// Modo vinilo (superficie de control lenta).
    #[serde(default)]
    pub vinyl_mode: bool,
}

/// Valor por defecto de `quantize`: el ajuste al BPM viene activado.
const fn default_quantize() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            bridge_host: "127.0.0.1".to_string(),
            bridge_port: 8787,
            audio_latency_ms: 20,
            theme_seed: None,
            last_project: None,
            quantize: default_quantize(),
            autoplay: false,
            vinyl_mode: false,
        }
    }
}

impl Settings {
    /// Nombre del archivo de configuración.
    pub const FILE_NAME: &'static str = "settings.json";

    /// Directorio de configuración: `$JUICY_CONFIG_DIR` o
    /// `$HOME/.config/juicy-spicy`.
    pub fn config_dir() -> PathBuf {
        if let Some(override_dir) = env::var_os("JUICY_CONFIG_DIR") {
            if !override_dir.is_empty() {
                return PathBuf::from(override_dir);
            }
        }
        let home = env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        home.join(".config").join("juicy-spicy")
    }

    /// Ruta completa del archivo de configuración.
    pub fn path() -> PathBuf {
        Self::config_dir().join(Self::FILE_NAME)
    }

    /// Carga la configuración. Si el archivo no existe devuelve los valores
    /// por defecto; si existe pero es inválido devuelve un error explícito.
    pub fn load() -> Result<Self, String> {
        Self::load_from(&Self::path())
    }

    /// Igual que [`Settings::load`] pero con una ruta explícita.
    pub fn load_from(path: &Path) -> Result<Self, String> {
        let contents = match fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => {
                return Err(format!(
                    "no se pudo leer {}: {error}",
                    path.display()
                ));
            }
        };
        serde_json::from_str(&contents)
            .map_err(|error| format!("configuración inválida en {}: {error}", path.display()))
    }

    /// Guarda la configuración en la ruta estándar.
    pub fn save(&self) -> Result<(), String> {
        self.save_to(&Self::path())
    }

    /// Igual que [`Settings::save`] pero con una ruta explícita.
    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        self.validate()?;

        if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
            create_private_dir(parent)?;
        }

        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(path)
            .map_err(|error| format!("no se pudo escribir {}: {error}", path.display()))?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        }

        let mut payload = serde_json::to_string_pretty(self)
            .map_err(|error| format!("no se pudo serializar la configuración: {error}"))?;
        payload.push('\n');
        file.write_all(payload.as_bytes())
            .and_then(|()| file.flush())
            .map_err(|error| format!("no se pudo escribir {}: {error}", path.display()))
    }

    /// Comprueba que los valores son razonables antes de persistirlos.
    pub fn validate(&self) -> Result<(), String> {
        if self.bridge_host.trim().is_empty() {
            return Err("bridge_host no puede estar vacío".to_string());
        }
        if self.bridge_port == 0 {
            return Err("bridge_port debe estar entre 1 y 65535".to_string());
        }
        if self.audio_latency_ms > 1_000 {
            return Err("audio_latency_ms debe estar entre 0 y 1000".to_string());
        }
        Ok(())
    }
}

#[cfg(unix)]
fn create_private_dir(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::DirBuilderExt;
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(|error| format!("no se pudo crear {}: {error}", path.display()))?;
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
    Ok(())
}

#[cfg(not(unix))]
fn create_private_dir(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path)
        .map_err(|error| format!("no se pudo crear {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

    fn temp_config_dir() -> PathBuf {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "juicy-core-settings-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn save_and_load_round_trip_with_private_permissions() {
        let dir = temp_config_dir();
        let nested = dir.join("juicy-spicy");
        let path = nested.join(Settings::FILE_NAME);
        let settings = Settings {
            bridge_host: "localhost".to_string(),
            bridge_port: 9000,
            audio_latency_ms: 42,
            theme_seed: Some("verde".to_string()),
            last_project: Some("projects/demo.jsmx".to_string()),
            quantize: false,
            autoplay: true,
            vinyl_mode: true,
        };
        settings.save_to(&path).unwrap();
        assert_eq!(Settings::load_from(&path).unwrap(), settings);

        let raw = fs::read_to_string(&path).unwrap();
        assert!(raw.contains("\"bridge_host\": \"localhost\""));
        assert!(!raw.contains("token"), "los ajustes no guardan secretos");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let file_mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            let dir_mode = fs::metadata(&nested).unwrap().permissions().mode() & 0o777;
            assert_eq!(file_mode, 0o600, "el archivo debe ser 0600");
            assert_eq!(dir_mode, 0o700, "el directorio debe ser 0700");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_file_uses_defaults_and_partial_json_is_supported() {
        let dir = temp_config_dir();
        let path = dir.join("missing.json");
        assert_eq!(Settings::load_from(&path).unwrap(), Settings::default());

        let partial = dir.join("partial.json");
        fs::write(&partial, r#"{"bridge_port": 9999}"#).unwrap();
        let loaded = Settings::load_from(&partial).unwrap();
        assert_eq!(loaded.bridge_port, 9999);
        assert_eq!(loaded.bridge_host, "127.0.0.1");
        assert_eq!(loaded.theme_seed, None);
        // Los flags ausentes usan su valor por defecto, no false global.
        assert!(loaded.quantize, "quantize debe nacer activado");
        assert!(!loaded.autoplay);
        assert!(!loaded.vinyl_mode);

        let bad = dir.join("bad.json");
        fs::write(&bad, "{no es json").unwrap();
        assert!(Settings::load_from(&bad).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_settings_are_rejected() {
        let mut settings = Settings::default();
        settings.bridge_host = " ".to_string();
        assert!(settings.validate().is_err());
        settings.bridge_host = "127.0.0.1".to_string();
        settings.bridge_port = 0;
        assert!(settings.validate().is_err());
        settings.bridge_port = 8787;
        settings.audio_latency_ms = 1_001;
        assert!(settings.validate().is_err());
    }
}
