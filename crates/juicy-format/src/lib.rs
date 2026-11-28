//! Formato propio de juicy-spicy: playlists `.mix` y proyectos `.jsmx`.
//!
//! Un archivo `.mix` es una playlist de **solo metadatos** (sin audio) que se
//! puede importar desde la biblioteca local de `juicy-ytmusic`. Un archivo
//! `.jsmx` es un proyecto: apunta a una playlist de entrada y a una lista de
//! playlists `.mix`, siempre con rutas relativas al directorio del proyecto.
//!
//! Todo es JSON legible y versionado. Los valores de `format`/`version` se
//! validan al deserializar, con errores explícitos en español.
#![forbid(unsafe_code)]

use serde::{de, Deserialize, Deserializer, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

/// Identificador de formato esperado en los archivos `.mix`.
pub const MIX_FORMAT: &str = "juicy-mix";
/// Identificador de formato esperado en los archivos `.jsmx`.
pub const PROJECT_FORMAT: &str = "juicy-spicy-project";
/// Versión soportada de `.mix`.
pub const MIX_VERSION: u32 = 1;
/// Versión soportada de `.jsmx`.
pub const PROJECT_VERSION: u32 = 1;

/// Una pista de una playlist `.mix`: metadatos, nunca audio ni URLs de stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MixTrack {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    /// Duración ISO-8601 de YouTube Data API (`PT3M27S`), si se importó.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<String>,
    /// Posición 1-based dentro de la playlist.
    pub position: u64,
}

/// Playlist serializada como JSON en un archivo `.mix`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MixPlaylist {
    #[serde(deserialize_with = "deserialize_mix_format")]
    pub format: String,
    #[serde(deserialize_with = "deserialize_version")]
    pub version: u32,
    pub name: String,
    pub source_url: String,
    pub playlist_id: String,
    pub tracks: Vec<MixTrack>,
}

impl MixPlaylist {
    /// Convierte una biblioteca de `juicy-ytmusic` a playlist `.mix`.
    ///
    /// No hace red ni lee credenciales: solo copia los metadatos ya importados.
    pub fn from_library(library: &juicy_ytmusic::PlaylistLibrary) -> MixPlaylist {
        MixPlaylist {
            format: MIX_FORMAT.to_string(),
            version: MIX_VERSION,
            name: library.title.clone(),
            source_url: library.source_url.clone(),
            playlist_id: library.playlist_id.clone(),
            tracks: library
                .tracks
                .iter()
                .map(|track| MixTrack {
                    video_id: track.video_id.clone(),
                    title: track.title.clone(),
                    artist: track.artist.clone(),
                    duration: track.duration.clone(),
                    position: track.position,
                })
                .collect(),
        }
    }
}

/// Proyecto serializado como JSON en un archivo `.jsmx`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JsmxProject {
    #[serde(deserialize_with = "deserialize_project_format")]
    pub format: String,
    #[serde(deserialize_with = "deserialize_version")]
    pub version: u32,
    pub name: String,
    /// Playlist principal, relativa al directorio del `.jsmx`.
    pub entry: String,
    /// Todas las playlists del proyecto, relativas al directorio del `.jsmx`.
    pub playlists: Vec<String>,
}

/// Crea un proyecto mínimo: `entry` también queda registrada en `playlists`.
pub fn new_project(name: impl Into<String>, entry: impl Into<String>) -> JsmxProject {
    let entry = entry.into();
    JsmxProject {
        format: PROJECT_FORMAT.to_string(),
        version: PROJECT_VERSION,
        name: name.into(),
        playlists: vec![entry.clone()],
        entry,
    }
}

/// Guarda una playlist `.mix` como JSON legible (crea los directorios padre).
pub fn save_mix(path: impl AsRef<Path>, mix: &MixPlaylist) -> Result<(), String> {
    write_json(path.as_ref(), mix, "mix")
}

/// Lee y valida una playlist `.mix`.
pub fn load_mix(path: impl AsRef<Path>) -> Result<MixPlaylist, String> {
    let path = path.as_ref();
    let contents = read_json(path, "mix")?;
    serde_json::from_str(&contents).map_err(|error| {
        format!("JSON inválido en {} (se esperaba {MIX_FORMAT} v{MIX_VERSION}): {error}", path.display())
    })
}

/// Guarda un proyecto `.jsmx` como JSON legible (crea los directorios padre).
pub fn save_project(path: impl AsRef<Path>, project: &JsmxProject) -> Result<(), String> {
    write_json(path.as_ref(), project, "jsmx")
}

/// Lee y valida un proyecto `.jsmx`. No comprueba aún sus playlists referenciadas.
pub fn load_project(path: impl AsRef<Path>) -> Result<JsmxProject, String> {
    let path = path.as_ref();
    let contents = read_json(path, "jsmx")?;
    serde_json::from_str(&contents).map_err(|error| {
        format!(
            "JSON inválido en {} (se esperaba {PROJECT_FORMAT} v{PROJECT_VERSION}): {error}",
            path.display()
        )
    })
}

/// Carga un proyecto y todas sus playlists `.mix`.
///
/// Las rutas de `entry` y `playlists` se resuelven respecto al directorio que
/// contiene el `.jsmx`, no respecto al directorio de trabajo. Las rutas
/// duplicadas (por ejemplo, `entry` repetida en `playlists`) se cargan una sola
/// vez. Devuelve el proyecto y sus playlists en ese orden (entrada primero).
pub fn resolve_project(
    project_path: impl AsRef<Path>,
) -> Result<(JsmxProject, Vec<MixPlaylist>), String> {
    let project_path = project_path.as_ref();
    let project = load_project(project_path)?;
    let base = project_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    let mut mixes = Vec::new();
    for relative in playlist_paths(&project) {
        let relative_path = Path::new(&relative);
        if relative_path.is_absolute() {
            return Err(format!(
                "ruta absoluta no permitida en el proyecto: '{relative}' (usa rutas relativas al directorio del .jsmx)"
            ));
        }
        let full_path = base.join(relative_path);
        let mix = load_mix(&full_path).map_err(|error| {
            format!("{error} (referenciada por {})", project_path.display())
        })?;
        mixes.push(mix);
    }
    Ok((project, mixes))
}

/// Resumen legible de un proyecto ya resuelto, apto para imprimir en la CLI.
pub fn project_summary_text(
    project_path: &Path,
    project: &JsmxProject,
    playlists: &[MixPlaylist],
) -> String {
    let mut out = format!(
        "Proyecto \"{}\" — {} v{}",
        project.name, PROJECT_FORMAT, project.version
    );
    out.push_str(&format!("\nArchivo: {}", project_path.display()));
    out.push_str(&format!("\nEntrada: {}", project.entry));
    out.push_str(&format!("\nPlaylists ({}):", playlists.len()));
    for (index, path) in playlist_paths(project).iter().enumerate() {
        match playlists.get(index) {
            Some(mix) => out.push_str(&format!(
                "\n  - {path} → \"{}\" (playlist {}, {} pista(s))",
                mix.name,
                mix.playlist_id,
                mix.tracks.len()
            )),
            None => out.push_str(&format!("\n  - {path} → (no resuelta)")),
        }
    }
    out
}

/// Rutas del proyecto sin duplicados; la entrada va primero.
fn playlist_paths(project: &JsmxProject) -> Vec<String> {
    let mut seen = HashSet::new();
    std::iter::once(&project.entry)
        .chain(project.playlists.iter())
        .filter(|path| seen.insert(path.as_str()))
        .cloned()
        .collect()
}

fn read_json(path: &Path, kind: &str) -> Result<String, String> {
    fs::read_to_string(path).map_err(|error| {
        format!(
            "no se pudo leer el archivo .{kind} {}: {error} (comprueba la ruta)",
            path.display()
        )
    })
}

fn write_json<T: Serialize>(path: &Path, value: &T, kind: &str) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|error| {
            format!("no se pudo crear {}: {error}", parent.display())
        })?;
    }
    let mut payload = serde_json::to_string_pretty(value)
        .map_err(|error| format!("no se pudo serializar el archivo .{kind}: {error}"))?;
    payload.push('\n');
    fs::write(path, payload)
        .map_err(|error| format!("no se pudo escribir {}: {error}", path.display()))
}

fn deserialize_mix_format<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    deserialize_expected_format(deserializer, MIX_FORMAT)
}

fn deserialize_project_format<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<String, D::Error> {
    deserialize_expected_format(deserializer, PROJECT_FORMAT)
}

fn deserialize_expected_format<'de, D: Deserializer<'de>>(
    deserializer: D,
    expected: &str,
) -> Result<String, D::Error> {
    let value = String::deserialize(deserializer)?;
    if value != expected {
        return Err(de::Error::custom(format!(
            "formato no soportado: '{value}' (se esperaba '{expected}')"
        )));
    }
    Ok(value)
}

fn deserialize_version<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let version = u32::deserialize(deserializer)?;
    if version != MIX_VERSION {
        return Err(de::Error::custom(format!(
            "versión no soportada: {version} (se esperaba {MIX_VERSION})"
        )));
    }
    Ok(version)
}

#[cfg(test)]
mod tests {
    use super::*;
    use juicy_ytmusic::{PlaylistLibrary, TrackMeta};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("juicy-format-{label}-{}-{id}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const REFERENCE_URL: &str =
        "https://music.youtube.com/playlist?list=PLVP5zzarzgLw&si=3T29MGOtmv5Khe1Z&drli=1";

    fn sample_library() -> PlaylistLibrary {
        PlaylistLibrary {
            playlist_id: "PLVP5zzarzgLw".to_string(),
            title: "Dancehall Planet".to_string(),
            source_url: REFERENCE_URL.to_string(),
            tracks: vec![
                TrackMeta {
                    video_id: "dQw4w9WgXcQ".to_string(),
                    title: "Sunset (Original Mix)".to_string(),
                    artist: "Dancehall Planet".to_string(),
                    duration: Some("PT3M27S".to_string()),
                    position: 1,
                },
                TrackMeta {
                    video_id: "abcdefghijk".to_string(),
                    title: "Night Drive".to_string(),
                    artist: "Canal de prueba".to_string(),
                    duration: None,
                    position: 2,
                },
            ],
            synced_at_unix: 0,
        }
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = TempDir::new("round-trip");
        let mix = MixPlaylist::from_library(&sample_library());
        assert_eq!(mix.format, MIX_FORMAT);
        assert_eq!(mix.version, MIX_VERSION);
        assert_eq!(mix.name, "Dancehall Planet");
        assert_eq!(mix.source_url, REFERENCE_URL);
        assert_eq!(mix.playlist_id, "PLVP5zzarzgLw");
        assert_eq!(mix.tracks[0].duration.as_deref(), Some("PT3M27S"));
        assert_eq!(mix.tracks[1].duration, None);

        let mix_path = dir.path().join("playlists").join("juicy-spicy.mix");
        save_mix(&mix_path, &mix).unwrap();
        assert_eq!(load_mix(&mix_path).unwrap(), mix);
        let raw = fs::read_to_string(&mix_path).unwrap();
        assert!(raw.contains("\"format\": \"juicy-mix\""));
        assert!(raw.contains("\"version\": 1"));

        let project = new_project("juicy-spicy", "playlists/juicy-spicy.mix");
        assert_eq!(project.format, PROJECT_FORMAT);
        assert_eq!(project.version, PROJECT_VERSION);
        assert_eq!(project.entry, project.playlists[0]);
        let project_path = dir.path().join("juicy-spicy.jsmx");
        save_project(&project_path, &project).unwrap();
        assert_eq!(load_project(&project_path).unwrap(), project);
    }

    #[test]
    fn resolve_project_uses_paths_relative_to_project_directory() {
        let dir = TempDir::new("resolve");
        let project_path = dir.path().join("juicy-spicy.jsmx");
        let project = new_project("juicy-spicy", "playlists/juicy-spicy.mix");
        save_project(&project_path, &project).unwrap();
        save_mix(
            dir.path().join("playlists").join("juicy-spicy.mix"),
            &MixPlaylist::from_library(&sample_library()),
        )
        .unwrap();

        let (loaded_project, mixes) = resolve_project(&project_path).unwrap();
        assert_eq!(loaded_project, project);
        assert_eq!(mixes.len(), 1);
        assert_eq!(mixes[0].name, "Dancehall Planet");
        assert_eq!(mixes[0].tracks.len(), 2);
        assert!(project_summary_text(&project_path, &project, &mixes)
            .contains("juicy-spicy.mix → \"Dancehall Planet\""));

        let mut repeated = project.clone();
        repeated.playlists.push(repeated.entry.clone());
        save_project(&project_path, &repeated).unwrap();
        assert_eq!(resolve_project(&project_path).unwrap().1.len(), 1);

        save_project(&project_path, &new_project("missing", "playlists/no-existe.mix")).unwrap();
        let error = resolve_project(&project_path).unwrap_err();
        assert!(error.contains("no-existe.mix"), "{error}");
    }

    #[test]
    fn rejects_unsupported_version_and_format() {
        let dir = TempDir::new("invalid");
        let mix_path = dir.path().join("bad.mix");
        fs::write(
            &mix_path,
            r#"{"format":"juicy-mix","version":2,"name":"x","source_url":"","playlist_id":"","tracks":[]}"#,
        )
        .unwrap();
        let error = load_mix(&mix_path).unwrap_err();
        assert!(error.contains("versión"), "{error}");
        assert!(error.contains("bad.mix"), "{error}");

        let project_path = dir.path().join("bad.jsmx");
        fs::write(
            &project_path,
            r#"{"format":"juicy-spicy-project","version":99,"name":"x","entry":"a.mix","playlists":[]}"#,
        )
        .unwrap();
        let error = load_project(&project_path).unwrap_err();
        assert!(error.contains("versión"), "{error}");

        fs::write(
            &mix_path,
            r#"{"format":"otro-formato","version":1,"name":"x","source_url":"","playlist_id":"","tracks":[]}"#,
        )
        .unwrap();
        let error = load_mix(&mix_path).unwrap_err();
        assert!(error.contains("formato"), "{error}");

        fs::write(
            &project_path,
            r#"{"format":"juicy-spicy-project","version":1,"name":"x","entry":"a.mix"}"#,
        )
        .unwrap();
        let error = load_project(&project_path).unwrap_err();
        assert!(error.contains("playlists"), "{error}");
    }

    #[test]
    fn repository_examples_are_valid() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap();
        let project_path = root.join("projects").join("juicy-spicy.jsmx");
        let (project, mixes) = resolve_project(&project_path).unwrap();
        assert_eq!(project.name, "juicy-spicy");
        assert_eq!(project.entry, "playlists/juicy-spicy.mix");
        assert_eq!(project.playlists, vec!["playlists/juicy-spicy.mix"]);
        assert_eq!(mixes.len(), 1);
        assert_eq!(mixes[0].format, MIX_FORMAT);
        assert_eq!(mixes[0].name, "Dancehall Planet");
        assert_eq!(mixes[0].playlist_id, "PLVP5zzarzgLw");
        assert_eq!(mixes[0].source_url, REFERENCE_URL);
        assert!(mixes[0].tracks.is_empty());
    }
}
