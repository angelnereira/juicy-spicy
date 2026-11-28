# Formato de proyecto: `.mix` y `.jsmx`

juicy-spicy usa dos archivos JSON legibles, propios del proyecto, para separar
**playlists** de **proyectos**. Ambos están versionados y se validan al leer:
un `format` o una `version` inesperados producen un error claro en lugar de
cargar datos mal interpretados.

| Archivo | Formato (`format`) | Versión | Para qué sirve |
| --- | --- | --- | --- |
| `.mix` | `juicy-mix` | `1` | Una playlist de metadatos (título, artista, duración, posición). Nunca contiene audio. |
| `.jsmx` | `juicy-spicy-project` | `1` | Un proyecto: nombre, playlist de entrada y lista de playlists `.mix`. |

## 1. Estructura

### Playlist `.mix`

```json
{
  "format": "juicy-mix",
  "version": 1,
  "name": "Dancehall Planet",
  "source_url": "https://music.youtube.com/playlist?list=PLVP5zzarzgLw&si=3T29MGOtmv5Khe1Z&drli=1",
  "playlist_id": "PLVP5zzarzgLw",
  "tracks": [
    {
      "video_id": "dQw4w9WgXcQ",
      "title": "Sunset (Original Mix)",
      "artist": "Dancehall Planet",
      "duration": "PT3M27S",
      "position": 1
    }
  ]
}
```

- `video_id` es el ID del vídeo de YouTube; `duration` es ISO-8601 (puede
  omitirse si la API no la devolvió).
- `position` empieza en 1.
- `source_url` es informativa (la URL que pegó el usuario). No se usa para
  reproducir nada.

### Proyecto `.jsmx`

```json
{
  "format": "juicy-spicy-project",
  "version": 1,
  "name": "juicy-spicy",
  "entry": "playlists/juicy-spicy.mix",
  "playlists": [
    "playlists/juicy-spicy.mix"
  ]
}
```

- `entry` es la playlist principal.
- `playlists` es la lista completa; `entry` también suele estar ahí (no se
  carga dos veces).
- **Todas las rutas son relativas al directorio que contiene el `.jsmx`**, no
  al directorio desde el que se ejecuta el comando. No se permiten rutas
  absolutas.

Ejemplos incluidos en el repositorio:

- `projects/juicy-spicy.jsmx`
- `projects/playlists/juicy-spicy.mix` (sin tracks todavía; se poblará al
  sincronizar con la cuenta del usuario)

## 2. Crear un proyecto

Desde la raíz del repositorio:

```bash
cargo run -p juicy-format --offline -- init \
  --name juicy-spicy \
  --entry playlists/juicy-spicy.mix \
  --out projects/juicy-spicy.jsmx
```

O con el binario ya compilado:

```bash
juicy-format init --name juicy-spicy --entry playlists/juicy-spicy.mix --out projects/juicy-spicy.jsmx
```

`init` crea los directorios padre si hace falta y escribe el JSON con sangrado.

## 3. Importar una playlist desde YouTube Music

La importación usa la **YouTube Data API v3 oficial** y **solo metadatos**: no
descarga, desencripta ni reproduce audio de YouTube. La reproducción sigue
siendo exclusivamente con archivos locales del usuario.

### 3.1 Hacer login con tu propia cuenta

El usuario debe configurar su **propio** OAuth client (tipo *Aplicación de
escritorio*) en Google Cloud Console, habilitar YouTube Data API v3 y añadir su
cuenta como usuario de prueba. Consulta el paso a paso completo en
[`YOUTUBE-MUSIC.md`](YOUTUBE-MUSIC.md).

Exporta las credenciales **solo en tu entorno local**:

```bash
set -a
source examples/youtube-config.env.example   # relleno fuera del repo
set +a
```

> **Nunca** pongas `YOUTUBE_CLIENT_ID`, `YOUTUBE_CLIENT_SECRET`, tokens ni la
> plantilla rellena en el repositorio. El repositorio solo contiene el example
> vacío. El token se guarda fuera del repo, en
> `~/.config/juicy-spicy/youtube-token.json`, con permisos `0600`.

Autoriza (se abre el navegador para iniciar sesión con tu cuenta):

```bash
cargo run -p juicy-ytmusic --offline -- auth
```

### 3.2 Sincronizar metadatos

```bash
cargo run -p juicy-ytmusic --offline -- sync \
  --url 'https://music.youtube.com/playlist?list=PLVP5zzarzgLw&si=3T29MGOtmv5Khe1Z&drli=1'
```

Esto guarda la biblioteca local en
`~/.local/share/juicy-spicy/youtube-library.json` e imprime solo un resumen
seguro (conteo, título, `playlistId` y ruta local).

### 3.3 Convertir la biblioteca a `.mix`

Sin red, a partir de la biblioteca ya sincronizada:

```bash
cargo run -p juicy-format --offline -- playlist-from-library \
  ~/.local/share/juicy-spicy/youtube-library.json \
  --out projects/playlists/juicy-spicy.mix
```

Si se omite la ruta de la biblioteca, se usa la ruta local por defecto. El
comando copia `title` → `name`, `source_url`, `playlist_id` y las pistas
(`video_id`, `title`, `artist`, `duration`, `position`) al `.mix`.

Después de esto, `projects/playlists/juicy-spicy.mix` ya no tendrá `tracks: []`
y el proyecto estará listo para abrirse.

## 4. Abrir / inspeccionar un proyecto

```bash
cargo run -p juicy-format --offline -- show projects/juicy-spicy.jsmx
```

O:

```bash
juicy-format show projects/juicy-spicy.jsmx
```

Imprime el nombre del proyecto, su ruta, la playlist de entrada y, para cada
playlist referenciada, su nombre, `playlistId` y número de pistas. `show`
resuelve y valida **todas** las playlists: si falta un `.mix` o tiene un formato
/ versión incorrectos, falla con un mensaje que indica la ruta implicada.

Desde Rust, la API equivalente es:

```rust
let (project, mixes) = juicy_format::resolve_project("projects/juicy-spicy.jsmx")?;
```

`save_mix` / `load_mix`, `save_project` / `load_project` y
`MixPlaylist::from_library` son públicas; `new_project(name, entry)` crea un
proyecto con la entrada ya registrada en `playlists`.

## 5. Validación y compatibilidad

- Un archivo con `"version": 2` (o cualquier valor distinto de `1`) se rechaza
  con `versión no soportada: 2 (se esperaba 1)`.
- Un `format` distinto de `juicy-mix` / `juicy-spicy-project` se rechaza con
  `formato no soportado: '...' (se esperaba '...')`.
- Si en el futuro aparece una versión nueva, se añadirá soporte explícito en
  esta crate; nunca se intentará adivinar el contenido de una versión
  desconocida.

## 6. Verificación

```bash
cargo test -p juicy-format --offline
cargo run -p juicy-format --offline -- show projects/juicy-spicy.jsmx
```

Los tests son locales y sin red: round-trip de guardado/carga, resolución de
rutas relativas, deduplicación de la entrada, rechazo de versión/formato
inválidos y validez de los archivos de ejemplo.
