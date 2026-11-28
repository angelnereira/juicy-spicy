//! Importación de **metadatos** de playlists de YouTube Music para juicy-spicy.
//!
//! Límite legal/técnico: esta crate usa exclusivamente la YouTube Data API v3
//! oficial con OAuth 2.0. No descarga, desencripta ni extrae audio ni streams
//! de YouTube. La reproducción en juicy-spicy se hace con archivos locales del
//! usuario. Ver `docs/YOUTUBE-MUSIC.md`.
//!
//! Credenciales: `YOUTUBE_CLIENT_ID` y `YOUTUBE_CLIENT_SECRET` se leen **solo**
//! del entorno. Nunca se escriben literals en el código ni se imprimen.
#![forbid(unsafe_code)]

use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use url::Url;

/// Scope OAuth mínimo: solo lectura de metadatos.
pub const AUTH_SCOPE: &str = "https://www.googleapis.com/auth/youtube.readonly";
const AUTH_ENDPOINT: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_ENDPOINT: &str = "https://oauth2.googleapis.com/token";
const API_ROOT: &str = "https://www.googleapis.com/youtube/v3";
const CALLBACK_PATH: &str = "/callback";
const AUTH_TIMEOUT: Duration = Duration::from_secs(300);
const HTTP_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_PAGE: usize = 50;

/// Playlist pública de referencia del usuario (valor prefijado en la UI).
pub const DEFAULT_PLAYLIST_URL: &str =
    "https://music.youtube.com/playlist?list=PLVP5zzarzgLw&si=3T29MGOtmv5Khe1Z&drli=1";

/// Metadatos mínimos importados de un vídeo de la playlist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackMeta {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    /// Duración ISO-8601 de YouTube Data API (p. ej. `PT3M27S`), si está disponible.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<String>,
    /// Posición 1-based dentro de la playlist.
    pub position: u64,
}

/// Biblioteca persistida en disco. Solo metadatos; nunca contiene audio ni URLs de stream.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistLibrary {
    pub playlist_id: String,
    pub title: String,
    /// URL que el usuario pegó en la UI (informativa; no se imprime en el resumen).
    pub source_url: String,
    pub tracks: Vec<TrackMeta>,
    #[serde(default)]
    pub synced_at_unix: u64,
}

/// Token OAuth guardado en disco. `Debug` redacta los campos sensibles.
pub struct StoredToken {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at_unix: u64,
    pub token_type: String,
    pub scope: Option<String>,
}

impl std::fmt::Debug for StoredToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredToken")
            .field("access_token", &"<redactado>")
            .field("refresh_token", &"<redactado>")
            .field("expires_at_unix", &self.expires_at_unix)
            .field("token_type", &self.token_type)
            .field("scope", &self.scope)
            .finish()
    }
}

impl Serialize for StoredToken {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = s.serialize_map(Some(5))?;
        map.serialize_entry("access_token", &self.access_token)?;
        map.serialize_entry("refresh_token", &self.refresh_token)?;
        map.serialize_entry("expires_at_unix", &self.expires_at_unix)?;
        map.serialize_entry("token_type", &self.token_type)?;
        map.serialize_entry("scope", &self.scope)?;
        map.end()
    }
}

impl<'de> Deserialize<'de> for StoredToken {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Raw {
            access_token: String,
            #[serde(default)]
            refresh_token: Option<String>,
            #[serde(default)]
            expires_at_unix: u64,
            #[serde(default = "default_token_type")]
            token_type: String,
            #[serde(default)]
            scope: Option<String>,
        }
        let raw = Raw::deserialize(d)?;
        Ok(StoredToken {
            access_token: raw.access_token,
            refresh_token: raw.refresh_token,
            expires_at_unix: raw.expires_at_unix,
            token_type: raw.token_type,
            scope: raw.scope,
        })
    }
}

/// Respuesta del endpoint de token de Google. No implementa `Debug` a propósito.
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: u64,
    token_type: String,
    scope: Option<String>,
}

impl<'de> Deserialize<'de> for TokenResponse {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Raw {
            access_token: String,
            #[serde(default)]
            refresh_token: Option<String>,
            #[serde(default)]
            expires_in: u64,
            #[serde(default = "default_token_type")]
            token_type: String,
            #[serde(default)]
            scope: Option<String>,
        }
        let raw = Raw::deserialize(d)?;
        Ok(TokenResponse {
            access_token: raw.access_token,
            refresh_token: raw.refresh_token,
            expires_in: raw.expires_in,
            token_type: raw.token_type,
            scope: raw.scope,
        })
    }
}

fn default_token_type() -> String {
    "Bearer".to_string()
}

/// Ruta del token OAuth (`~/.config/juicy-spicy/youtube-token.json`).
pub fn token_path() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME")
        .ok_or_else(|| "HOME no definido: no se puede localizar ~/.config".to_string())?;
    Ok(PathBuf::from(home)
        .join(".config")
        .join("juicy-spicy")
        .join("youtube-token.json"))
}

/// Ruta de la biblioteca (`~/.local/share/juicy-spicy/youtube-library.json`).
pub fn library_path() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME")
        .ok_or_else(|| "HOME no definido: no se puede localizar ~/.local/share".to_string())?;
    Ok(PathBuf::from(home)
        .join(".local")
        .join("share")
        .join("juicy-spicy")
        .join("youtube-library.json"))
}

/// Extrae el `playlistId` (parámetro `list`) de una URL de YouTube/YouTube Music.
pub fn parse_playlist_id(input: &str) -> Result<String, String> {
    let parsed = Url::parse(input.trim()).map_err(|e| format!("URL inválida: {e}"))?;
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    if !matches!(
        host.as_str(),
        "music.youtube.com" | "youtube.com" | "www.youtube.com" | "m.youtube.com"
    ) {
        return Err(format!(
            "host no soportado: {host} (usa music.youtube.com o youtube.com)"
        ));
    }
    let id = parsed
        .query_pairs()
        .find(|(key, _)| key == "list")
        .map(|(_, value)| value.into_owned())
        .ok_or_else(|| "la URL no contiene el parámetro list".to_string())?;
    let id = id.trim();
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("playlistId inválido en el parámetro list".to_string());
    }
    Ok(id.to_string())
}

/// Convierte un item de `playlistItems.list` a metadatos. La duración se rellena
/// después con `videos.list` (ver [`apply_durations`]).
pub fn track_from_value(item: &Value) -> Result<TrackMeta, String> {
    let snippet = item
        .get("snippet")
        .and_then(Value::as_object)
        .ok_or_else(|| "item sin snippet".to_string())?;
    let details = item
        .get("contentDetails")
        .and_then(Value::as_object)
        .ok_or_else(|| "item sin contentDetails".to_string())?;
    let video_id = details
        .get("videoId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "item sin videoId".to_string())?;
    let title = snippet
        .get("title")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("(sin título)");
    let artist = snippet
        .get("videoOwnerChannelTitle")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| snippet.get("channelTitle").and_then(Value::as_str))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("(canal desconocido)");
    let position = snippet
        .get("position")
        .and_then(Value::as_u64)
        .unwrap_or_default()
        .saturating_add(1);

    Ok(TrackMeta {
        video_id: video_id.to_string(),
        title: title.to_string(),
        artist: artist.to_string(),
        duration: None,
        position,
    })
}

/// Aplica las duraciones ISO-8601 devueltas por `videos.list` a un lote de pistas.
pub fn apply_durations(tracks: &mut [TrackMeta], response: &Value) {
    let mut by_id: HashMap<&str, &str> = HashMap::new();
    if let Some(items) = response.get("items").and_then(Value::as_array) {
        for item in items {
            let Some(id) = item.get("id").and_then(Value::as_str) else {
                continue;
            };
            let Some(duration) = item
                .get("contentDetails")
                .and_then(|c| c.get("duration"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            by_id.insert(id, duration);
        }
    }
    for track in tracks.iter_mut() {
        if let Some(duration) = by_id.get(track.video_id.as_str()) {
            track.duration = Some((*duration).to_string());
        }
    }
}

/// Resumen seguro para imprimir: solo conteo, título, playlistId y ruta local.
/// Nunca incluye el token, el secret ni la URL de origen completa.
pub fn summary_text(library: &PlaylistLibrary) -> String {
    format!(
        "Importados {} metadatos de \"{}\" (playlist {}). Biblioteca local: {}",
        library.tracks.len(),
        library.title,
        library.playlist_id,
        library_path().map(|p| p.display().to_string()).unwrap_or_else(|_| "(ruta no disponible)".to_string())
    )
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn http_client() -> Result<Client, String> {
    Client::builder()
        .timeout(HTTP_TIMEOUT)
        .build()
        .map_err(|e| format!("no se pudo crear el cliente HTTP: {e}"))
}

fn credentials_from_env() -> Result<(String, String), String> {
    let id = std::env::var("YOUTUBE_CLIENT_ID")
        .map_err(|_| "falta YOUTUBE_CLIENT_ID en el entorno (ver docs/YOUTUBE-MUSIC.md)".to_string())?;
    let secret = std::env::var("YOUTUBE_CLIENT_SECRET").map_err(|_| {
        "falta YOUTUBE_CLIENT_SECRET en el entorno (ver docs/YOUTUBE-MUSIC.md)".to_string()
    })?;
    if id.trim().is_empty() || secret.trim().is_empty() {
        return Err("YOUTUBE_CLIENT_ID/YOUTUBE_CLIENT_SECRET están vacíos".to_string());
    }
    Ok((id, secret))
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

/// Nonce aleatorio para `state` (CSRF). Usa `/dev/urandom` cuando está disponible.
fn random_state() -> String {
    #[cfg(unix)]
    {
        if let Ok(mut urandom) = File::open("/dev/urandom") {
            let mut bytes = [0u8; 24];
            if urandom.read_exact(&mut bytes).is_ok() {
                return hex(&bytes);
            }
        }
    }
    let seed = now_unix() as u128
        ^ (SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
            << 32)
        ^ u128::from(std::process::id());
    hex(&seed.to_le_bytes())
}

/// Escribe JSON con permisos 0600 (Unix) y directorios 0700.
fn write_private_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("no se pudo crear {}: {e}", parent.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(parent, fs::Permissions::from_mode(0o700))
                .map_err(|e| format!("no se pudo proteger {}: {e}", parent.display()))?;
        }
    }

    let payload = serde_json::to_string_pretty(value)
        .map_err(|e| format!("no se pudo serializar el archivo: {e}"))?;
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|e| format!("no se pudo escribir {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("no se pudo aplicar 0600 a {}: {e}", path.display()))?;
    }
    file.write_all(payload.as_bytes())
        .map_err(|e| format!("no se pudo escribir {}: {e}", path.display()))
}

/// Lee el token guardado. No lo imprime nunca.
pub fn load_token() -> Result<StoredToken, String> {
    let path = token_path()?;
    let contents = fs::read_to_string(&path).map_err(|e| {
        format!(
            "no se pudo leer {} (ejecuta primero `juicy-ytmusic auth`): {e}",
            path.display()
        )
    })?;
    serde_json::from_str(&contents)
        .map_err(|e| format!("token guardado inválido en {}: {e}", path.display()))
}

fn stored_from_response(response: TokenResponse, previous_refresh: Option<String>) -> StoredToken {
    StoredToken {
        access_token: response.access_token,
        // Google no devuelve refresh_token en cada refresh: conservamos el anterior.
        refresh_token: response.refresh_token.or(previous_refresh),
        expires_at_unix: now_unix().saturating_add(response.expires_in),
        token_type: response.token_type,
        scope: response.scope,
    }
}

fn parse_token_response(response: reqwest::blocking::Response) -> Result<TokenResponse, String> {
    if !response.status().is_success() {
        // No imprimimos el body: podría contener datos del cliente/token.
        return Err(format!(
            "Google rechazó la petición de token (HTTP {}). Revisa las variables de entorno y el redirect_uri.",
            response.status()
        ));
    }
    response
        .json::<TokenResponse>()
        .map_err(|e| format!("respuesta de token no válida: {e}"))
}

fn exchange_code(
    id: &str,
    secret: &str,
    code: &str,
    redirect: &str,
) -> Result<TokenResponse, String> {
    let form = [
        ("code", code),
        ("client_id", id),
        ("client_secret", secret),
        ("redirect_uri", redirect),
        ("grant_type", "authorization_code"),
    ];
    let response = http_client()?
        .post(TOKEN_ENDPOINT)
        .form(&form)
        .send()
        .map_err(|e| format!("falló el POST a oauth2.googleapis.com: {e}"))?;
    parse_token_response(response)
}

fn refresh_access_token(
    id: &str,
    secret: &str,
    refresh_token: &str,
) -> Result<TokenResponse, String> {
    let form = [
        ("client_id", id),
        ("client_secret", secret),
        ("refresh_token", refresh_token),
        ("grant_type", "refresh_token"),
    ];
    let response = http_client()?
        .post(TOKEN_ENDPOINT)
        .form(&form)
        .send()
        .map_err(|e| format!("falló el refresh de token: {e}"))?;
    parse_token_response(response)
}

/// Devuelve un access token vigente, refrescándolo si hace falta.
fn ensure_access_token(token: &StoredToken) -> Result<String, String> {
    if token.expires_at_unix > now_unix().saturating_add(60) {
        return Ok(token.access_token.clone());
    }
    let refresh = token.refresh_token.as_deref().ok_or_else(|| {
        "token expirado y sin refresh_token: ejecuta `juicy-ytmusic auth`".to_string()
    })?;
    let (id, secret) = credentials_from_env()?;
    let response = refresh_access_token(&id, &secret, refresh)?;
    let updated = stored_from_response(response, token.refresh_token.clone());
    let access_token = updated.access_token.clone();
    write_private_json(&token_path()?, &updated)?;
    Ok(access_token)
}

fn write_callback(stream: &mut std::net::TcpStream, ok: bool) {
    let body = if ok {
        "<!doctype html><meta charset=\"utf-8\"><h1>Autorización completada</h1><p>Puedes cerrar esta ventana y volver a juicy-spicy.</p>"
    } else {
        "<!doctype html><meta charset=\"utf-8\"><h1>Autorización rechazada</h1><p>Vuelve a intentarlo desde la terminal.</p>"
    };
    let status = if ok { "200 OK" } else { "400 Bad Request" };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

/// Atiende el redirect loopback hasta recibir un `code` válido (o `error`).
fn wait_for_code(listener: &TcpListener, port: u16, expected_state: &str) -> Result<String, String> {
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("no se pudo configurar el callback local: {e}"))?;
    let deadline = Instant::now() + AUTH_TIMEOUT;

    loop {
        match listener.accept() {
            Ok((mut stream, _)) => {
                stream
                    .set_read_timeout(Some(Duration::from_secs(10)))
                    .map_err(|e| format!("no se pudo leer el callback: {e}"))?;
                let mut buffer = [0u8; 8192];
                let read = match stream.read(&mut buffer) {
                    Ok(read) => read,
                    Err(_) => continue,
                };
                let request = String::from_utf8_lossy(&buffer[..read]);
                let target = request.split_whitespace().nth(1).unwrap_or("");
                let callback = match Url::parse(&format!("http://127.0.0.1:{port}{target}")) {
                    Ok(url) => url,
                    Err(_) => {
                        write_callback(&mut stream, false);
                        continue;
                    }
                };
                let params: HashMap<String, String> = callback
                    .query_pairs()
                    .map(|(k, v)| (k.into_owned(), v.into_owned()))
                    .collect();

                if params.get("state").map(String::as_str) != Some(expected_state) {
                    // Respuesta ajena (favicon, preconnect o intento de CSRF).
                    write_callback(&mut stream, false);
                    continue;
                }
                if let Some(error) = params.get("error") {
                    write_callback(&mut stream, false);
                    return Err(format!("Google devolvió un error en la autorización: {error}"));
                }
                match params.get("code") {
                    Some(code) if !code.is_empty() => {
                        write_callback(&mut stream, true);
                        return Ok(code.clone());
                    }
                    _ => {
                        write_callback(&mut stream, false);
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Err("timeout esperando la autorización en el navegador (5 min)".to_string());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(error) => return Err(format!("falló el callback local: {error}")),
        }
    }
}

fn open_browser(url: &str) -> bool {
    Command::new("xdg-open")
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

/// Flujo OAuth 2.0 para aplicaciones instaladas con redirect loopback.
pub fn auth() -> Result<(), String> {
    let (id, secret) = credentials_from_env()?;
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("no se pudo abrir el puerto de callback local: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("no se pudo consultar el puerto local: {e}"))?
        .port();
    let redirect = format!("http://127.0.0.1:{port}{CALLBACK_PATH}");
    let state = random_state();

    let mut consent = Url::parse(AUTH_ENDPOINT)
        .map_err(|e| format!("URL de autorización inválida: {e}"))?;
    consent.query_pairs_mut()
        .append_pair("client_id", &id)
        .append_pair("redirect_uri", &redirect)
        .append_pair("response_type", "code")
        .append_pair("scope", AUTH_SCOPE)
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent")
        .append_pair("state", &state);

    println!("Abre esta URL para autorizar juicy-spicy (solo lectura de metadatos):");
    println!("{consent}");
    if open_browser(consent.as_str()) {
        println!("Se intentó abrir el navegador con xdg-open.");
    } else {
        println!("xdg-open no disponible: copia la URL manualmente en el navegador.");
    }

    let code = wait_for_code(&listener, port, &state)?;
    let response = exchange_code(&id, &secret, &code, &redirect)?;
    let stored = stored_from_response(response, None);
    let path = token_path()?;
    write_private_json(&path, &stored)?;
    println!(
        "Autorización completada. Token guardado en {} con permisos 0600. No compartas ese archivo.",
        path.display()
    );
    Ok(())
}

fn api_get(client: &Client, resource: &str, params: &[(String, String)], token: &str) -> Result<Value, String> {
    let response = client
        .get(format!("{API_ROOT}/{resource}"))
        .bearer_auth(token)
        .query(&params.to_vec())
        .send()
        .map_err(|e| format!("falló la llamada a {resource}: {e}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "YouTube Data API devolvió HTTP {} en {resource}. Revisa la API v3, el scope y la cuota.",
            response.status()
        ));
    }
    response
        .json::<Value>()
        .map_err(|e| format!("respuesta inválida de {resource}: {e}"))
}

fn param(key: &str, value: &str) -> (String, String) {
    (key.to_string(), value.to_string())
}

/// Importa metadatos de la playlist indicada y persiste la biblioteca local.
pub fn sync(url: &str) -> Result<PlaylistLibrary, String> {
    let playlist_id = parse_playlist_id(url)?;
    let token = load_token()?;
    let access = ensure_access_token(&token)?;
    let client = http_client()?;

    // 1) Título de la playlist.
    let meta = api_get(
        &client,
        "playlists",
        &[param("part", "snippet"), param("id", &playlist_id)],
        &access,
    )?;
    let title = meta
        .get("items")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(|item| item.get("snippet"))
        .and_then(|snippet| snippet.get("title"))
        .and_then(Value::as_str)
        .filter(|title| !title.is_empty())
        .ok_or_else(|| "playlist no encontrada o sin acceso (¿es pública?)".to_string())?
        .to_string();

    // 2) Items paginados: snippet + contentDetails (videoId, posición, canal).
    let mut tracks = Vec::new();
    let mut page_token: Option<String> = None;
    loop {
        let mut params = vec![
            param("part", "snippet,contentDetails"),
            param("playlistId", &playlist_id),
            param("maxResults", "50"),
        ];
        if let Some(token) = page_token.as_deref() {
            params.push(param("pageToken", token));
        }
        let page = api_get(&client, "playlistItems", &params, &access)?;
        if let Some(items) = page.get("items").and_then(Value::as_array) {
            for item in items {
                // Los vídeos borrados/privados no tienen videoId: se omiten.
                if let Ok(track) = track_from_value(item) {
                    tracks.push(track);
                }
            }
        }
        page_token = page
            .get("nextPageToken")
            .and_then(Value::as_str)
            .filter(|token| !token.is_empty())
            .map(str::to_string);
        if page_token.is_none() {
            break;
        }
    }

    // 3) Duración ISO-8601: playlistItems no la expone; videos.list sí.
    for chunk in tracks.chunks_mut(MAX_PAGE) {
        let ids: Vec<String> = chunk.iter().map(|track| track.video_id.clone()).collect();
        let joined = ids.join(",");
        let videos = api_get(
            &client,
            "videos",
            &[param("part", "contentDetails"), param("id", &joined)],
            &access,
        )?;
        apply_durations(chunk, &videos);
    }

    let library = PlaylistLibrary {
        playlist_id,
        title,
        source_url: url.trim().to_string(),
        tracks,
        synced_at_unix: now_unix(),
    };
    let path = library_path()?;
    write_private_json(&path, &library)?;
    Ok(library)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_playlist_id_from_reference_url() {
        let id = parse_playlist_id(DEFAULT_PLAYLIST_URL).unwrap();
        assert_eq!(id, "PLVP5zzarzgLw");
        assert_eq!(
            parse_playlist_id("https://www.youtube.com/watch?v=abc&list=PLother123").unwrap(),
            "PLother123"
        );
        assert!(parse_playlist_id("https://example.com/playlist?list=PLx").is_err());
        assert!(parse_playlist_id("https://music.youtube.com/playlist?si=abc").is_err());
    }

    #[test]
    fn maps_playlist_item_json_to_track_meta() {
        let item = json!({
            "snippet": {
                "title": "Sunset (Original Mix)",
                "videoOwnerChannelTitle": "Dancehall Planet",
                "channelTitle": "Canal secundario",
                "position": 4,
                "playlistId": "PLVP5zzarzgLw"
            },
            "contentDetails": {
                "videoId": "dQw4w9WgXcQ",
                "videoPublishedAt": "2024-01-02T03:04:05Z"
            }
        });
        let mut track = track_from_value(&item).unwrap();
        assert_eq!(track.video_id, "dQw4w9WgXcQ");
        assert_eq!(track.title, "Sunset (Original Mix)");
        assert_eq!(track.artist, "Dancehall Planet");
        assert_eq!(track.position, 5); // API usa posición 0-based
        assert_eq!(track.duration, None);

        let videos = json!({
            "items": [
                { "id": "dQw4w9WgXcQ", "contentDetails": { "duration": "PT3M27S" } },
                { "id": "otro", "contentDetails": { "duration": "PT1M" } }
            ]
        });
        apply_durations(std::slice::from_mut(&mut track), &videos);
        assert_eq!(track.duration.as_deref(), Some("PT3M27S"));
    }

    #[test]
    fn summary_never_leaks_token_or_secret() {
        const FAKE_TOKEN: &str = "ya29.fake-access-token-do-not-print";
        const FAKE_SECRET: &str = "fake-client-secret-do-not-print";
        let library = PlaylistLibrary {
            playlist_id: "PLVP5zzarzgLw".to_string(),
            title: "Dancehall Planet".to_string(),
            // Un usuario podría pegar una URL con credenciales en la query.
            source_url: format!(
                "https://music.youtube.com/playlist?list=PLVP5zzarzgLw&access_token={FAKE_TOKEN}&client_secret={FAKE_SECRET}"
            ),
            tracks: vec![],
            synced_at_unix: 0,
        };
        let summary = summary_text(&library);
        assert!(summary.contains("Dancehall Planet"));
        assert!(summary.contains("PLVP5zzarzgLw"));
        assert!(!summary.contains(FAKE_TOKEN));
        assert!(!summary.contains(FAKE_SECRET));
        assert!(!summary.contains("access_token"));
        assert!(!summary.contains("client_secret"));
    }

    #[test]
    fn stored_token_debug_is_redacted() {
        let token = StoredToken {
            access_token: "super-secreto".to_string(),
            refresh_token: Some("otro-secreto".to_string()),
            expires_at_unix: 0,
            token_type: "Bearer".to_string(),
            scope: None,
        };
        let debug = format!("{token:?}");
        assert!(!debug.contains("super-secreto"));
        assert!(!debug.contains("otro-secreto"));
    }
}
