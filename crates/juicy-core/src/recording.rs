//! Rutas seguras para las grabaciones de la salida master.
//!
//! Directorio por defecto: `$HOME/.local/share/juicy-spicy/recordings`
//! (o `$XDG_DATA_HOME/juicy-spicy/recordings`). `JUICY_RECORDINGS_DIR` lo
//! redirige, igual que `JUICY_CONFIG_DIR` redirige la configuración; así los
//! tests nunca escriben en los datos reales del usuario.
//!
//! El nombre del archivo lo genera el producto (fecha UTC + contador), nunca
//! el cliente del puente: no hay entradas del usuario en la ruta, de modo que
//! no existe traversals (`../`) ni sobreescritura de archivos ajenos.

use std::env;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// Variable que redirige el directorio de grabaciones (pruebas / sandbox).
pub const RECORDINGS_DIR_ENV: &str = "JUICY_RECORDINGS_DIR";

/// Directorio de grabaciones, creado con permisos privados por el escritor.
pub fn recordings_dir() -> PathBuf {
    if let Some(override_dir) = env::var_os(RECORDINGS_DIR_ENV) {
        if !override_dir.is_empty() {
            return PathBuf::from(override_dir);
        }
    }
    if let Some(xdg) = env::var_os("XDG_DATA_HOME").filter(|value| !value.is_empty()) {
        return PathBuf::from(xdg).join("juicy-spicy").join("recordings");
    }
    let home = env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    home.join(".local").join("share").join("juicy-spicy").join("recordings")
}

/// Nombre de archivo UTC legible, p. ej. `juicy-spicy-20261129T143502.wav`.
pub fn recording_file_name(epoch_secs: u64) -> String {
    let secs = epoch_secs.min(i64::MAX as u64) as i64;
    let days = secs.div_euclid(86_400);
    let daytime = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = daytime / 3_600;
    let minute = (daytime % 3_600) / 60;
    let second = daytime % 60;
    format!(
        "juicy-spicy-{year:04}{month:02}{day:02}T{hour:02}{minute:02}{second:02}.wav"
    )
}

/// Primera ruta libre del directorio de grabaciones para el instante dado.
/// El escritor vuelve a comprobar con `create_new` por si hay carrera.
pub fn recording_path() -> PathBuf {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let dir = recordings_dir();
    let base = recording_file_name(now);
    let path = dir.join(&base);
    if !path.exists() {
        return path;
    }
    (1..10_000)
        .map(|n| dir.join(format!("juicy-spicy-{now}-{n}.wav")))
        .find(|candidate| !candidate.exists())
        .unwrap_or(path)
}

/// Conversión days-desde-época → (año, mes, día) en el calendario gregoriano.
/// Algoritmo civil_from_days de Howard Hinnant (dominio público), sin deps.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    (year + i64::from(month <= 2), month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_name_is_stable_and_utc() {
        // 2026-11-29 14:35:02 UTC.
        let secs = 1_795_962_902u64;
        assert_eq!(recording_file_name(secs), "juicy-spicy-20261129T143502.wav");
        assert_eq!(recording_file_name(0), "juicy-spicy-19700101T000000.wav");
    }

    #[test]
    fn path_has_no_user_controlled_components() {
        let path = recording_path();
        assert!(path.file_name().unwrap().to_string_lossy().ends_with(".wav"));
        assert_eq!(path.extension().unwrap(), "wav");
    }
}
