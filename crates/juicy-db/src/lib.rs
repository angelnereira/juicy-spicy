//! Capa de datos relacional y semántica de juicy-spicy.
//!
//! SQLite embebido (`rusqlite` con `bundled`) con esquema migrado de forma
//! idempotente. La base vive en `~/.local/share/juicy-spicy/juicy.db` salvo
//! que `JUICY_DB_PATH` indique otra ruta (muy útil en pruebas).
//!
//! El esquema guarda carpetas escaneadas, pistas con metadatos, playlists con
//! posiciones y el estado de los stems por pista. No hay secretos en la base:
//! solo rutas, etiquetas y valores de mezcla.
//!
//! ```no_run
//! use juicy_db::Db;
//! let db = Db::open()?;
//! let folders = db.list_folders()?;
//! let stats = db.stats()?;
//! # Ok::<(), String>(())
//! ```

#![forbid(unsafe_code)]

use juicy_library::{read_extra_metadata, scan_directory_with_options, ScanOptions};
use rusqlite::{params, types::ToSql, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Versión del esquema; se persiste en `PRAGMA user_version`.
pub const SCHEMA_VERSION: u32 = 1;

/// Nombre del archivo de base de datos por defecto.
pub const DB_FILENAME: &str = "juicy.db";

/// Variable de entorno que permite sustituir la ruta de la base.
pub const DB_PATH_ENV: &str = "JUICY_DB_PATH";

/// Resultado de esta crate. Se usa `String` para encajar con el puente TCP.
pub type Result<T> = std::result::Result<T, String>;

/// Ruta efectiva de la base de datos: `JUICY_DB_PATH` o la de por defecto.
pub fn db_path() -> PathBuf {
    if let Some(raw) = std::env::var_os(DB_PATH_ENV) {
        if !raw.is_empty() {
            return PathBuf::from(raw);
        }
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    home.join(".local").join("share").join("juicy-spicy").join(DB_FILENAME)
}

/// Sentencias de creación. `IF NOT EXISTS` hace que la migración se pueda
/// repetir sin borrar datos.
const SCHEMA_SQL: &str = "
CREATE TABLE IF NOT EXISTS folders (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    path       TEXT NOT NULL UNIQUE,
    name       TEXT NOT NULL,
    scanned_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS tracks (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    path          TEXT NOT NULL UNIQUE,
    folder_id     INTEGER REFERENCES folders(id) ON DELETE SET NULL,
    title         TEXT NOT NULL,
    artist        TEXT NOT NULL,
    album         TEXT NOT NULL,
    year          INTEGER,
    key           TEXT,
    bpm           REAL,
    duration_secs REAL,
    energy        REAL,
    date_added    TEXT NOT NULL,
    release_date  TEXT,
    source        TEXT,
    extra_json    TEXT NOT NULL DEFAULT '{}'
);

CREATE TABLE IF NOT EXISTS playlists (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    name        TEXT NOT NULL,
    source_url  TEXT,
    playlist_id TEXT,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS playlist_tracks (
    playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    track_id    INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,
    PRIMARY KEY (playlist_id, track_id)
);

CREATE TABLE IF NOT EXISTS stem_state (
    track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    stem     TEXT NOT NULL,
    gain     REAL NOT NULL DEFAULT 1.0,
    \"on\"     INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (track_id, stem)
);

CREATE INDEX IF NOT EXISTS idx_tracks_path   ON tracks(path);
CREATE INDEX IF NOT EXISTS idx_tracks_artist ON tracks(artist);
CREATE INDEX IF NOT EXISTS idx_tracks_bpm    ON tracks(bpm);
CREATE INDEX IF NOT EXISTS idx_tracks_year   ON tracks(year);
CREATE INDEX IF NOT EXISTS idx_playlist_tracks_track ON playlist_tracks(track_id);
";

/// MANY-TO-ONE abierto: `Connection` es `Send`, por lo que `Db` puede vivir
/// tras un `Mutex` y ser compartido por el hilo de control del puente.
pub struct Db {
    conn: Connection,
    path: PathBuf,
}

/// Carpeta escaneada.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Folder {
    pub id: i64,
    pub path: String,
    pub name: String,
    pub scanned_at: String,
}

/// Pista con todos los campos del esquema (JSON-friendly por `serde`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: i64,
    pub path: String,
    pub folder_id: Option<i64>,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub year: Option<i64>,
    pub key: Option<String>,
    pub bpm: Option<f64>,
    pub duration_secs: Option<f64>,
    pub energy: Option<f64>,
    pub date_added: String,
    pub release_date: Option<String>,
    pub source: Option<String>,
    pub extra_json: String,
}

/// Playlist y su procedencia opcional.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: i64,
    pub name: String,
    pub source_url: Option<String>,
    pub playlist_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// Estado persistido de un stem de una pista.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StemStateRow {
    pub track_id: i64,
    pub stem: String,
    pub gain: f64,
    pub on: bool,
}

/// Resultado de `import_folder`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImportSummary {
    pub folder: Folder,
    pub scanned: usize,
    pub inserted: usize,
    pub updated: usize,
    pub tracks: Vec<Track>,
}

/// Estadísticas globales de la base.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stats {
    pub db_path: String,
    pub schema_version: u32,
    pub folders: i64,
    pub tracks: i64,
    pub playlists: i64,
    pub playlist_tracks: i64,
    pub stem_states: i64,
    pub tracks_with_bpm: i64,
    pub min_bpm: Option<f64>,
    pub max_bpm: Option<f64>,
    pub avg_bpm: Option<f64>,
    pub avg_energy: Option<f64>,
}

/// Filtros de `query_tracks`. Todo es opcional; los textos se comparan con
/// `LIKE %valor%` (insensible a mayúsculas) y `search` aplica a título, artista
/// y álbum a la vez.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct TrackFilters {
    pub path: Option<String>,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub year: Option<i64>,
    pub year_from: Option<i64>,
    pub year_to: Option<i64>,
    pub bpm_min: Option<f64>,
    pub bpm_max: Option<f64>,
    pub key: Option<String>,
    pub source: Option<String>,
    pub folder_id: Option<i64>,
    /// ID de playlist al que pertenece la pista.
    pub playlist_id: Option<i64>,
    /// Nombre de playlist (se resuelve a ID).
    pub playlist: Option<String>,
    pub search: Option<String>,
    /// Máximo de filas (1..=5000, por defecto 500).
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    /// `id|path|title|artist|album|year|bpm|date_added|duration_secs|energy`.
    pub order_by: Option<String>,
    pub desc: Option<bool>,
}

/// Campos modificables por `update_track`. Solo se aplican los `Some`.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct TrackChanges {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub year: Option<i64>,
    pub key: Option<String>,
    pub bpm: Option<f64>,
    pub duration_secs: Option<f64>,
    pub energy: Option<f64>,
    pub release_date: Option<String>,
    pub source: Option<String>,
    pub extra_json: Option<String>,
}

impl Db {
    /// Abre (o crea) la base en la ruta efectiva [`db_path`].
    pub fn open() -> Result<Self> {
        Self::open_at(db_path())
    }

    /// Abre (o crea) la base en una ruta concreta. Crea los directorios
    /// intermedios; lo usan los tests con `tempdir` y el override de entorno.
    pub fn open_at(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("no se pudo crear el directorio de la BD {}: {e}", parent.display()))?;
            }
        }
        let conn = Connection::open(&path)
            .map_err(|e| format!("no se pudo abrir la BD {}: {e}", path.display()))?;
        let db = Self { conn, path };
        db.migrate()?;
        Ok(db)
    }

    /// Ruta de la base abierta.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Referencia de solo lectura a la conexión (para consultas avanzadas).
    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    fn migrate(&self) -> Result<()> {
        let mode: String = self
            .conn
            .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
            .map_err(|e| format!("no se pudo activar WAL: {e}"))?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(format!("journal_mode inesperado: {mode}"));
        }
        self.conn
            .execute_batch("PRAGMA foreign_keys=ON;")
            .map_err(|e| format!("no se pudo activar foreign_keys: {e}"))?;
        self.conn
            .execute_batch(SCHEMA_SQL)
            .map_err(|e| format!("no se pudo crear el esquema: {e}"))?;
        let version: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|e| format!("no se pudo leer user_version: {e}"))?;
        if version < SCHEMA_VERSION as i64 {
            self.conn
                .pragma_update(None, "user_version", SCHEMA_VERSION)
                .map_err(|e| format!("no se pudo fijar user_version: {e}"))?;
        }
        // Verificación barata de que las claves foráneas siguen activas.
        let foreign_keys: i64 = self
            .conn
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
            .map_err(|e| format!("no se pudo verificar foreign_keys: {e}"))?;
        if foreign_keys != 1 {
            return Err("foreign_keys no está activo en esta conexión".to_string());
        }
        Ok(())
    }

    /// Escanea una carpeta con `juicy_library` y vuelca sus pistas en la base.
    /// La operación es idempotente: al repetirla se actualizan las filas por
    /// `path` y no se duplican. `date_added` se conserva en la primera carga.
    pub fn import_folder(&self, path: impl AsRef<Path>) -> Result<ImportSummary> {
        let root = path.as_ref();
        if !root.is_dir() {
            return Err(format!("la ruta no es un directorio: {}", root.display()));
        }
        let scanned = scan_directory_with_options(root, ScanOptions::default())?;
        let normalized_root = normalize_path(root);
        let root_key = normalized_root.to_string_lossy().into_owned();
        let name = root
            .file_name()
            .map(|part| part.to_string_lossy().into_owned())
            .filter(|part| !part.is_empty())
            .unwrap_or_else(|| root_key.clone());
        let now = now_utc();

        let tx = self.conn.unchecked_transaction().map_err(db_err)?;
        tx.execute(
            "INSERT INTO folders (path, name, scanned_at) VALUES (?1, ?2, ?3) \
             ON CONFLICT(path) DO UPDATE SET name=excluded.name, scanned_at=excluded.scanned_at",
            params![root_key, name, now],
        )
        .map_err(db_err)?;
        let folder_id: i64 = tx
            .query_row("SELECT id FROM folders WHERE path=?1", params![root_key], |row| row.get(0))
            .map_err(db_err)?;
        let folder = Folder { id: folder_id, path: root_key, name, scanned_at: now.clone() };

        let mut inserted = 0usize;
        let mut updated = 0usize;
        let mut tracks = Vec::with_capacity(scanned.len());
        for item in &scanned {
            let track_path = normalize_string_path(&item.path);
            let extra = read_extra_metadata(Path::new(&item.path));
            let extra_json = serde_json::to_string(&extra)
                .map_err(|e| format!("no se pudo serializar extra_json: {e}"))?;
            let source = extra.source.clone().unwrap_or_else(|| "local".to_string());
            let year = extra.year;
            let bpm = item.estimated_bpm.filter(|value| value.is_finite());
            let duration = (item.duration_secs.is_finite() && item.duration_secs > 0.0)
                .then_some(item.duration_secs);
            let energy = (item.energy.is_finite() && item.energy > 0.0).then_some(item.energy);

            let existing: Option<i64> = tx
                .query_row("SELECT id FROM tracks WHERE path=?1", params![track_path], |row| row.get(0))
                .optional()
                .map_err(db_err)?;
            let id = match existing {
                Some(id) => {
                    tx.execute(
                        "UPDATE tracks SET folder_id=?2, title=?3, artist=?4, album=?5, \
                         year=?6, key=?7, bpm=?8, duration_secs=?9, energy=?10, \
                         release_date=?11, source=?12, extra_json=?13 WHERE id=?1",
                        params![
                            id, folder_id, item.title, item.artist, item.album, year,
                            extra.key, bpm, duration, energy, extra.release_date, source, extra_json,
                        ],
                    )
                    .map_err(db_err)?;
                    updated += 1;
                    id
                }
                None => {
                    tx.execute(
                        "INSERT INTO tracks (path, folder_id, title, artist, album, year, key, \
                         bpm, duration_secs, energy, date_added, release_date, source, extra_json) \
                         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
                        params![
                            track_path, folder_id, item.title, item.artist, item.album, year,
                            extra.key, bpm, duration, energy, now, extra.release_date, source, extra_json,
                        ],
                    )
                    .map_err(db_err)?;
                    inserted += 1;
                    tx.last_insert_rowid()
                }
            };
            tracks.push(read_track(&tx, id)?);
        }
        tx.commit().map_err(db_err)?;
        Ok(ImportSummary { folder, scanned: scanned.len(), inserted, updated, tracks })
    }

    /// Crea una playlist. `source_url` y `playlist_id` son opcionales.
    pub fn create_playlist(
        &self,
        name: &str,
        source_url: Option<&str>,
        playlist_id: Option<&str>,
    ) -> Result<Playlist> {
        if name.trim().is_empty() {
            return Err("name no puede estar vacío".to_string());
        }
        let now = now_utc();
        self.conn
            .execute(
                "INSERT INTO playlists (name, source_url, playlist_id, created_at, updated_at) \
                 VALUES (?1,?2,?3,?4,?4)",
                params![name.trim(), source_url, playlist_id, now],
            )
            .map_err(db_err)?;
        let id = self.conn.last_insert_rowid();
        self.playlist_by_id(id)
    }

    /// Añade una pista a una playlist. `playlist` admite ID numérico o nombre.
    /// `position` ausente ⇒ se appending al final; si ya existía, se recoloca.
    pub fn add_track_to_playlist(
        &self,
        playlist: &str,
        track_path: &str,
        position: Option<i64>,
    ) -> Result<()> {
        let playlist = self.resolve_playlist(playlist)?;
        let track = self.find_track(track_path)?
            .ok_or_else(|| format!("pista no encontrada: {track_path}"))?;
        let tx = self.conn.unchecked_transaction().map_err(db_err)?;
        let next: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(position), 0) + 1 FROM playlist_tracks WHERE playlist_id=?1",
                params![playlist.id],
                |row| row.get(0),
            )
            .map_err(db_err)?;
        let position = position.unwrap_or(next);
        if position < 1 {
            return Err("position debe ser al menos 1".to_string());
        }
        tx.execute(
            "INSERT INTO playlist_tracks (playlist_id, track_id, position) VALUES (?1,?2,?3) \
             ON CONFLICT(playlist_id, track_id) DO UPDATE SET position=excluded.position",
            params![playlist.id, track.id, position],
        )
        .map_err(db_err)?;
        tx.execute(
            "UPDATE playlists SET updated_at=?2 WHERE id=?1",
            params![playlist.id, now_utc()],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(())
    }

    /// Consulta pistas con filtros y orden acotado. Devuelve JSON-friendly.
    pub fn query_tracks(&self, filters: TrackFilters) -> Result<Vec<Track>> {
        let mut clauses: Vec<String> = Vec::new();
        let mut values: Vec<Box<dyn ToSql>> = Vec::new();
        let mut like = |field: &str, value: &Option<String>| {
            if let Some(value) = value {
                clauses.push(format!("{field} LIKE ? COLLATE NOCASE"));
                values.push(Box::new(format!("%{value}%")));
            }
        };
        like("path", &filters.path);
        like("title", &filters.title);
        like("artist", &filters.artist);
        like("album", &filters.album);
        like("key", &filters.key);
        like("source", &filters.source);

        if let Some(year) = filters.year {
            clauses.push("year=?".to_string());
            values.push(Box::new(year));
        }
        if let Some(from) = filters.year_from {
            clauses.push("year>=?".to_string());
            values.push(Box::new(from));
        }
        if let Some(to) = filters.year_to {
            clauses.push("year<=?".to_string());
            values.push(Box::new(to));
        }
        if let Some(bpm) = filters.bpm_min {
            clauses.push("bpm>=?".to_string());
            values.push(Box::new(bpm));
        }
        if let Some(bpm) = filters.bpm_max {
            clauses.push("bpm<=?".to_string());
            values.push(Box::new(bpm));
        }
        if let Some(folder) = filters.folder_id {
            clauses.push("folder_id=?".to_string());
            values.push(Box::new(folder));
        }
        if let Some(search) = filters.search {
            clauses.push("(title LIKE ? COLLATE NOCASE OR artist LIKE ? COLLATE NOCASE OR album LIKE ? COLLATE NOCASE)".to_string());
            let pattern = format!("%{search}%");
            values.push(Box::new(pattern.clone()));
            values.push(Box::new(pattern.clone()));
            values.push(Box::new(pattern));
        }
        if let Some(playlist) = filters.playlist_id {
            clauses.push("id IN (SELECT track_id FROM playlist_tracks WHERE playlist_id=?)".to_string());
            values.push(Box::new(playlist));
        } else if let Some(name) = filters.playlist {
            clauses.push("id IN (SELECT pt.track_id FROM playlist_tracks pt JOIN playlists p ON p.id=pt.playlist_id WHERE p.name=?)".to_string());
            values.push(Box::new(name));
        }

        let order_by = match filters.order_by.as_deref().unwrap_or("id") {
            "path" => "path",
            "title" => "title",
            "artist" => "artist",
            "album" => "album",
            "year" => "year",
            "bpm" => "bpm",
            "date_added" => "date_added",
            "duration_secs" => "duration_secs",
            "energy" => "energy",
            _ => "id",
        };
        let direction = if filters.desc.unwrap_or(false) { "DESC" } else { "ASC" };
        let limit = filters.limit.unwrap_or(500).clamp(1, 5000);
        let offset = filters.offset.unwrap_or(0).max(0);

        let sql = format!(
            "SELECT id, path, folder_id, title, artist, album, year, key, bpm, \
             duration_secs, energy, date_added, release_date, source, extra_json \
             FROM tracks {where} ORDER BY {order_by} {direction}, id ASC LIMIT ? OFFSET ?",
            where = if clauses.is_empty() { String::new() } else { format!("WHERE {}", clauses.join(" AND ")) },
        );
        values.push(Box::new(limit));
        values.push(Box::new(offset));
        let refs: Vec<&dyn ToSql> = values.iter().map(|v| v.as_ref()).collect();
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let rows = stmt.query_map(refs.as_slice(), map_track).map_err(db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(db_err)?);
        }
        Ok(out)
    }

    /// Busca una pista por ruta (acepta la forma canónica si no coincide).
    pub fn find_track(&self, path: &str) -> Result<Option<Track>> {
        let normalized = normalize_string_path(path);
        for candidate in [path, normalized.as_str()] {
            let found = self
                .conn
                .query_row(
                    "SELECT id, path, folder_id, title, artist, album, year, key, bpm, \
                     duration_secs, energy, date_added, release_date, source, extra_json \
                     FROM tracks WHERE path=?1",
                    params![candidate],
                    map_track,
                )
                .optional()
                .map_err(db_err)?;
            if found.is_some() {
                return Ok(found);
            }
        }
        Ok(None)
    }

    /// Actualiza los campos presentes en `changes` de la pista `path`.
    pub fn update_track(&self, path: &str, changes: TrackChanges) -> Result<Track> {
        let track = self.find_track(path)?
            .ok_or_else(|| format!("pista no encontrada: {path}"))?;
        let mut sets: Vec<String> = Vec::new();
        let mut values: Vec<Box<dyn ToSql>> = Vec::new();
        macro_rules! set {
            ($field:literal, $value:expr) => {
                if let Some(value) = $value {
                    sets.push(format!("{}=?", $field));
                    values.push(Box::new(value));
                }
            };
        }
        set!("title", changes.title);
        set!("artist", changes.artist);
        set!("album", changes.album);
        set!("year", changes.year);
        set!("key", changes.key);
        set!("bpm", changes.bpm);
        set!("duration_secs", changes.duration_secs);
        set!("energy", changes.energy);
        set!("release_date", changes.release_date);
        set!("source", changes.source);
        set!("extra_json", changes.extra_json);
        if sets.is_empty() {
            return Err("changes no contiene ningún campo actualizable".to_string());
        }
        if let Some(bpm) = changes.bpm {
            if !bpm.is_finite() {
                return Err("bpm debe ser finito".to_string());
            }
        }
        values.push(Box::new(track.id));
        let refs: Vec<&dyn ToSql> = values.iter().map(|v| v.as_ref()).collect();
        let sql = format!("UPDATE tracks SET {} WHERE id=?", sets.join(", "));
        self.conn.execute(&sql, refs.as_slice()).map_err(db_err)?;
        read_track(&self.conn, track.id)
    }

    /// Fija el estado persistido de un stem de una pista.
    pub fn set_stem_state(&self, track_path: &str, stem: &str, gain: f64, on: bool) -> Result<StemStateRow> {
        let track = self.find_track(track_path)?
            .ok_or_else(|| format!("pista no encontrada: {track_path}"))?;
        if stem.trim().is_empty() {
            return Err("stem no puede estar vacío".to_string());
        }
        let gain = if gain.is_finite() { gain.clamp(0.0, 4.0) } else { 1.0 };
        self.conn
            .execute(
                "INSERT INTO stem_state (track_id, stem, gain, \"on\") VALUES (?1,?2,?3,?4) \
                 ON CONFLICT(track_id, stem) DO UPDATE SET gain=excluded.gain, \"on\"=excluded.\"on\"",
                params![track.id, stem, gain, i64::from(on)],
            )
            .map_err(db_err)?;
        Ok(StemStateRow { track_id: track.id, stem: stem.to_string(), gain, on })
    }

    /// Estados persistidos de los stems de una pista.
    pub fn list_stem_states(&self, track_path: &str) -> Result<Vec<StemStateRow>> {
        let track = self.find_track(track_path)?
            .ok_or_else(|| format!("pista no encontrada: {track_path}"))?;
        let mut stmt = self
            .conn
            .prepare("SELECT track_id, stem, gain, \"on\" FROM stem_state WHERE track_id=?1 ORDER BY stem")
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![track.id], |row| {
                Ok(StemStateRow {
                    track_id: row.get(0)?,
                    stem: row.get(1)?,
                    gain: row.get(2)?,
                    on: row.get::<_, i64>(3)? != 0,
                })
            })
            .map_err(db_err)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(db_err)
    }

    /// Todas las carpetas escaneadas.
    pub fn list_folders(&self) -> Result<Vec<Folder>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, path, name, scanned_at FROM folders ORDER BY path")
            .map_err(db_err)?;
        let rows = stmt
            .query_map([], |row| {
                Ok(Folder {
                    id: row.get(0)?,
                    path: row.get(1)?,
                    name: row.get(2)?,
                    scanned_at: row.get(3)?,
                })
            })
            .map_err(db_err)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(db_err)
    }

    /// Todas las playlists.
    pub fn list_playlists(&self) -> Result<Vec<Playlist>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, source_url, playlist_id, created_at, updated_at FROM playlists ORDER BY id")
            .map_err(db_err)?;
        let rows = stmt
            .query_map([], |row| {
                Ok(Playlist {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    source_url: row.get(2)?,
                    playlist_id: row.get(3)?,
                    created_at: row.get(4)?,
                    updated_at: row.get(5)?,
                })
            })
            .map_err(db_err)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(db_err)
    }

    /// Pistas de una playlist en orden, con su posición.
    pub fn playlist_tracks(&self, playlist: &str) -> Result<Vec<(i64, Track)>> {
        let playlist = self.resolve_playlist(playlist)?;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT pt.position, t.id, t.path, t.folder_id, t.title, t.artist, t.album, \
                 t.year, t.key, t.bpm, t.duration_secs, t.energy, t.date_added, \
                 t.release_date, t.source, t.extra_json \
                 FROM playlist_tracks pt JOIN tracks t ON t.id=pt.track_id \
                 WHERE pt.playlist_id=?1 ORDER BY pt.position, t.id",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![playlist.id], |row| {
                let position: i64 = row.get(0)?;
                Ok((position, Track {
                    id: row.get(1)?,
                    path: row.get(2)?,
                    folder_id: row.get(3)?,
                    title: row.get(4)?,
                    artist: row.get(5)?,
                    album: row.get(6)?,
                    year: row.get(7)?,
                    key: row.get(8)?,
                    bpm: row.get(9)?,
                    duration_secs: row.get(10)?,
                    energy: row.get(11)?,
                    date_added: row.get(12)?,
                    release_date: row.get(13)?,
                    source: row.get(14)?,
                    extra_json: row.get(15)?,
                }))
            })
            .map_err(db_err)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(db_err)
    }

    /// Estadísticas y versión de esquema.
    pub fn stats(&self) -> Result<Stats> {
        let count = |sql: &str| -> Result<i64> {
            self.conn.query_row(sql, [], |row| row.get(0)).map_err(db_err)
        };
        let (min_bpm, max_bpm, avg_bpm, tracks_with_bpm): (Option<f64>, Option<f64>, Option<f64>, i64) =
            self.conn
                .query_row(
                    "SELECT MIN(bpm), MAX(bpm), AVG(bpm), COUNT(bpm) FROM tracks",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .map_err(db_err)?;
        let avg_energy: Option<f64> = self
            .conn
            .query_row("SELECT AVG(energy) FROM tracks", [], |row| row.get(0))
            .map_err(db_err)?;
        let version: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(db_err)?;
        Ok(Stats {
            db_path: self.path.to_string_lossy().into_owned(),
            schema_version: version as u32,
            folders: count("SELECT COUNT(*) FROM folders")?,
            tracks: count("SELECT COUNT(*) FROM tracks")?,
            playlists: count("SELECT COUNT(*) FROM playlists")?,
            playlist_tracks: count("SELECT COUNT(*) FROM playlist_tracks")?,
            stem_states: count("SELECT COUNT(*) FROM stem_state")?,
            tracks_with_bpm,
            min_bpm,
            max_bpm,
            avg_bpm,
            avg_energy,
        })
    }

    fn playlist_by_id(&self, id: i64) -> Result<Playlist> {
        self.conn
            .query_row(
                "SELECT id, name, source_url, playlist_id, created_at, updated_at FROM playlists WHERE id=?1",
                params![id],
                |row| {
                    Ok(Playlist {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        source_url: row.get(2)?,
                        playlist_id: row.get(3)?,
                        created_at: row.get(4)?,
                        updated_at: row.get(5)?,
                    })
                },
            )
            .map_err(db_err)
    }

    fn resolve_playlist(&self, selector: &str) -> Result<Playlist> {
        if let Ok(id) = selector.trim().parse::<i64>() {
            return self.playlist_by_id(id);
        }
        self.conn
            .query_row(
                "SELECT id, name, source_url, playlist_id, created_at, updated_at \
                 FROM playlists WHERE name=?1 ORDER BY id LIMIT 1",
                params![selector],
                |row| {
                    Ok(Playlist {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        source_url: row.get(2)?,
                        playlist_id: row.get(3)?,
                        created_at: row.get(4)?,
                        updated_at: row.get(5)?,
                    })
                },
            )
            .optional()
            .map_err(db_err)?
            .ok_or_else(|| format!("playlist no encontrada: {selector}"))
    }
}

fn db_err(error: rusqlite::Error) -> String {
    format!("error de base de datos: {error}")
}

fn map_track(row: &rusqlite::Row<'_>) -> std::result::Result<Track, rusqlite::Error> {
    Ok(Track {
        id: row.get(0)?,
        path: row.get(1)?,
        folder_id: row.get(2)?,
        title: row.get(3)?,
        artist: row.get(4)?,
        album: row.get(5)?,
        year: row.get(6)?,
        key: row.get(7)?,
        bpm: row.get(8)?,
        duration_secs: row.get(9)?,
        energy: row.get(10)?,
        date_added: row.get(11)?,
        release_date: row.get(12)?,
        source: row.get(13)?,
        extra_json: row.get(14)?,
    })
}

fn read_track(conn: &Connection, id: i64) -> Result<Track> {
    conn.query_row(
        "SELECT id, path, folder_id, title, artist, album, year, key, bpm, \
         duration_secs, energy, date_added, release_date, source, extra_json FROM tracks WHERE id=?1",
        params![id],
        map_track,
    )
    .map_err(db_err)
}

/// Ruta estable: la ruta absoluta canónica si el archivo/directorio existe.
fn normalize_path(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")).join(path)
        }
    })
}

fn normalize_string_path(path: &str) -> String {
    normalize_path(Path::new(path)).to_string_lossy().into_owned()
}

/// ISO-8601 UTC (`2026-11-29T03:14:15Z`) sin dependencias de reloj externas.
fn now_utc() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    format_timestamp(secs)
}

fn format_timestamp(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let second_of_day = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        second_of_day / 3600,
        (second_of_day % 3600) / 60,
        second_of_day % 60
    )
}

/// Algoritmo de conversión días desde 1970-01-01 → (año, mes, día) en UTC.
fn civil_from_days(days_since_epoch: i64) -> (i64, i64, i64) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    (year + i64::from(month <= 2), month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Consulta usada en tests para comprobar PRAGMAs de cada conexión.
    fn pragma(db: &Db, name: &str) -> String {
        use rusqlite::types::ValueRef;
        db.conn
            .query_row(&format!("PRAGMA {name}"), [], |row| match row.get_ref(0)? {
                ValueRef::Integer(value) => Ok(value.to_string()),
                ValueRef::Text(value) => Ok(String::from_utf8_lossy(value).into_owned()),
                other => Ok(format!("{other:?}")),
            })
            .unwrap()
    }

    fn demo_wav() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join("assets/audio/demo.wav")
            .canonicalize()
            .unwrap()
    }

    #[test]
    fn schema_is_idempotent_and_uses_wal_and_foreign_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/juicy.db");
        let db = Db::open_at(&path).unwrap();
        assert_eq!(pragma(&db, "journal_mode"), "wal");
        assert_eq!(pragma(&db, "foreign_keys"), "1");

        // Reabrir y volver a migrar no debe alterar esquema ni datos.
        db.create_playlist("Inicial", None, None).unwrap();
        drop(db);
        let db = Db::open_at(&path).unwrap();
        assert_eq!(db.stats().unwrap().schema_version, SCHEMA_VERSION);
        assert_eq!(db.list_playlists().unwrap().len(), 1);
        let tables: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(tables, 5);
    }

    #[test]
    fn import_folder_is_idempotent_and_populates_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let assets = dir.path().join("assets");
        fs::create_dir_all(&assets).unwrap();
        fs::copy(demo_wav(), assets.join("demo.wav")).unwrap();
        let db = Db::open_at(dir.path().join("db.sqlite")).unwrap();

        let first = db.import_folder(&assets).unwrap();
        assert_eq!(first.scanned, 1);
        assert_eq!(first.inserted, 1);
        assert_eq!(first.updated, 0);
        assert_eq!(first.tracks[0].title, "demo");
        assert!(first.tracks[0].bpm.is_some());
        assert!(first.tracks[0].energy > Some(0.0));
        assert_eq!(first.tracks[0].source.as_deref(), Some("local"));
        assert!(!first.tracks[0].date_added.is_empty());
        let date_added = first.tracks[0].date_added.clone();

        let second = db.import_folder(&assets).unwrap();
        assert_eq!(second.inserted, 0);
        assert_eq!(second.updated, 1);
        assert_eq!(db.stats().unwrap().tracks, 1);
        assert_eq!(db.query_tracks(TrackFilters::default()).unwrap()[0].date_added, date_added);
    }

    #[test]
    fn query_filters_update_and_playlists_work() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_at(dir.path().join("db.sqlite")).unwrap();
        // Semilla directa: dos pistas con metadatos distintos.
        for (path, artist, year, bpm) in [("/a.wav", "Artist A", 1999, 92.0), ("/b.wav", "Artist B", 2021, 140.0)] {
            db.conn
                .execute(
                    "INSERT INTO tracks (path, title, artist, album, year, bpm, date_added) \
                     VALUES (?1,'t',?2,'album',?3,?4,'2026-01-01T00:00:00Z')",
                    params![path, artist, year, bpm],
                )
                .unwrap();
        }
        let all = db.query_tracks(TrackFilters::default()).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(db.query_tracks(TrackFilters { artist: Some("artist a".into()), ..Default::default() }).unwrap().len(), 1);
        assert_eq!(db.query_tracks(TrackFilters { bpm_min: Some(100.0), ..Default::default() }).unwrap().len(), 1);
        assert_eq!(db.query_tracks(TrackFilters { year_from: Some(2000), ..Default::default() }).unwrap().len(), 1);
        assert_eq!(db.query_tracks(TrackFilters { search: Some("artist".into()), ..Default::default() }).unwrap().len(), 2);
        let desc = db.query_tracks(TrackFilters { order_by: Some("bpm".into()), desc: Some(true), ..Default::default() }).unwrap();
        assert_eq!(desc[0].artist, "Artist B");

        let updated = db.update_track("/a.wav", TrackChanges { bpm: Some(128.0), ..Default::default() }).unwrap();
        assert_eq!(updated.bpm, Some(128.0));
        assert_eq!(db.find_track("/a.wav").unwrap().unwrap().bpm, Some(128.0));

        let playlist = db.create_playlist("Calentamiento", Some("file:///tmp"), Some("local:calentamiento")).unwrap();
        db.add_track_to_playlist("Calentamiento", "/b.wav", None).unwrap();
        db.add_track_to_playlist(&playlist.id.to_string(), "/a.wav", Some(2)).unwrap();
        let rows = db.playlist_tracks("Calentamiento").unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].0, 1);
        assert_eq!(rows[0].1.path, "/b.wav");
        assert_eq!(rows[1].0, 2);
        let in_playlist = db.query_tracks(TrackFilters { playlist: Some("Calentamiento".into()), ..Default::default() }).unwrap();
        assert_eq!(in_playlist.len(), 2);

        let stem = db.set_stem_state("/a.wav", "bass", 1.5, false).unwrap();
        assert!(!stem.on);
        assert_eq!(db.list_stem_states("/a.wav").unwrap().len(), 1);
        let stats = db.stats().unwrap();
        assert_eq!(stats.folders, 0);
        assert_eq!(stats.tracks, 2);
        assert_eq!(stats.playlists, 1);
        assert_eq!(stats.playlist_tracks, 2);
        assert_eq!(stats.stem_states, 1);
    }

    #[test]
    fn utc_formatter_matches_known_instants() {
        assert_eq!(format_timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_timestamp(1_742_045_615), "2025-03-15T13:33:35Z");
    }
}
