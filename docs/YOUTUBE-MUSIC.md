# Integración con YouTube Music (solo metadatos)

La integración `juicy-ytmusic` importa **únicamente metadatos** de una playlist
pública de YouTube Music mediante la **YouTube Data API v3 oficial** con
OAuth 2.0 de Google.

## Límite legal y técnico (importante)

- Se consultan solo `playlists.list`, `playlistItems.list` y `videos.list` de la
  YouTube Data API v3, con el scope `https://www.googleapis.com/auth/youtube.readonly`.
- **NO** se descarga, desencripta ni extrae audio ni streams de YouTube. No se
  usan clientes no oficiales, extractores ni URLs de streaming.
- **NO** se elude la protección de contenido ni los términos del servicio.
- La reproducción en juicy-spicy sigue haciéndose **solo con archivos locales
  del usuario** (`load_track` / decks). Los metadatos importados no contienen
  audio, ni se reproducen automáticamente.

## 1. Crear el OAuth client en Google Cloud Console

1. Entra en <https://console.cloud.google.com/> y crea o selecciona un proyecto.
2. **APIs y servicios → Biblioteca** → habilita **YouTube Data API v3**.
3. Configura la **pantalla de consentimiento OAuth**:
   - Tipo: *Externo* (o *Interno* si tu Workspace lo permite).
   - Estado: *En prueba* está bien para uso personal; añade tu cuenta como
     *usuario de prueba* si la pantalla está en ese estado.
   - En *Ámbitos (scopes)* añade
     `https://www.googleapis.com/auth/youtube.readonly`.
4. **Credenciales → Crear credenciales → ID de cliente OAuth** → tipo
   **Aplicación de escritorio**. No hace falta registrar cada puerto loopback:
   Google permite redirecciones `http://127.0.0.1:<puerto>/callback` para apps
   instaladas.
5. Copia el **Client ID** y el **Client secret** en tu gestor de secretos.
   **Nunca** los escribas en el repositorio ni en un archivo versionado.

## 2. Variables de entorno

El crate lee `YOUTUBE_CLIENT_ID` y `YOUTUBE_CLIENT_SECRET` **solo del entorno**.
No hay literales en el código y nunca se imprimen en los logs. Plantilla sin
valores reales: [`examples/youtube-config.env.example`](../examples/youtube-config.env.example).

```bash
set -a
source examples/youtube-config.env.example   # después de rellenarlo fuera del repo
set +a
```

> Alternativa: exportar cada variable en la sesión. No guardes el secret en el
> historial del shell si el equipo es compartido.

## 3. Autorización (`auth`)

```bash
cargo run -p juicy-ytmusic --offline -- auth
```

Flujo:

1. El CLI enlaza `127.0.0.1:<puerto efímero>` y muestra la URL de consentimiento.
2. Intenta abrir el navegador con `xdg-open`; si no está disponible, copia la URL
   manualmente. Se usa un parámetro `state` aleatorio para evitar CSRF.
3. Tras aceptar, Google redirige a `http://127.0.0.1:<puerto>/callback?code=...`.
   La terminal recibe el `code`, hace POST a `https://oauth2.googleapis.com/token`
   y guarda el token.
4. El token se escribe en:

   ```text
   ~/.config/juicy-spicy/youtube-token.json
   ```

   con permisos **0600** y directorio **0700** en Unix. El archivo contiene
   `access_token`, `refresh_token`, `expires_at_unix`, `token_type` y `scope`.
   **Nunca se imprime el token ni el secret**; no compartas ese archivo.

El `refresh_token` se reutiliza automáticamente: si el access token está
caducado, `sync` refresca usando las mismas variables de entorno y reescribe el
archivo con 0600.

## 4. Importación (`sync`)

Comando exacto para la playlist de referencia:

```bash
cargo run -p juicy-ytmusic --offline -- sync \
  --url 'https://music.youtube.com/playlist?list=PLVP5zzarzgLw&si=3T29MGOtmv5Khe1Z&drli=1'
```

Binario ya compilado:

```bash
juicy-ytmusic sync --url 'https://music.youtube.com/playlist?list=PLVP5zzarzgLw&si=3T29MGOtmv5Khe1Z&drli=1'
```

Qué hace:

- Extrae el parámetro `list` de URLs `music.youtube.com` o `youtube.com`
  → `playlistId = PLVP5zzarzgLw`.
- `playlists.list?part=snippet&id=<playlistId>` → título de la playlist.
- `playlistItems.list?part=snippet,contentDetails&playlistId=...&maxResults=50`
  paginado → `videoId`, título, artista/canal (`videoOwnerChannelTitle`, con
  fallback a `channelTitle`) y posición (1-based).
- `videos.list?part=contentDetails&id=<lotes de 50>` → duración ISO-8601
  (`PT3M27S`). `playlistItems.list` no devuelve duración, por eso se necesita
  esta llamada adicional (siempre API oficial).
- Guarda la biblioteca en:

  ```text
  ~/.local/share/juicy-spicy/youtube-library.json
  ```

- Imprime solo un resumen seguro: **conteo + título**, el playlistId y la ruta
  local. Nunca imprime tokens, secrets ni la URL de origen completa.

Ejemplo de salida:

```text
Importados 42 metadatos de "Dancehall Planet" (playlist PLVP5zzarzgLw). Biblioteca local: /home/usuario/.local/share/juicy-spicy/youtube-library.json
```

## 5. Desde la app Flutter

`lib/services/ytmusic.dart` envía por el bridge TCP existente (JSON por línea):

```json
{"id":"1","method":"youtube_import","params":{"url":"https://music.youtube.com/playlist?list=PLVP5zzarzgLw&..."}}
```

Respuesta esperada:

```json
{"id":"1","ok":true,"result":{"playlist_id":"PLVP5zzarzgLw","title":"Dancehall Planet","count":42,"tracks":[]}}
```

`YtMusicService` expone `status` (`idle`/`importing`/`done`/`error`), `summary` y
`error`, y notifica a la UI con `ChangeNotifier`. La pantalla
`lib/features/library/ytmusic_page.dart` trae la URL del usuario prefijada y
muestra siempre el aviso **«Solo metadatos, sin audio de YouTube»**. El cableado
de navegación lo hace el coordinador en `app.dart`.

## 6. Rollback / desinstalación

Para revertir la integración sin afectar al resto del proyecto:

1. Elimina los archivos locales generados:

   ```bash
   rm -f ~/.config/juicy-spicy/youtube-token.json \
         ~/.local/share/juicy-spicy/youtube-library.json
   ```

2. Elimina el directorio `crates/juicy-ytmusic/` y su entrada en `Cargo.toml`.
3. Elimina `lib/services/ytmusic.dart`, `lib/features/library/ytmusic_page.dart`
   y la ruta de navegación en `app.dart`.
4. Opcionalmente revoca el OAuth client en Google Cloud Console →
   **Credenciales** → borrar el cliente. Esto invalida el refresh token.

No hay cambios en el core, el bridge ni el formato de audio: la biblioteca es
un archivo JSON independiente.

## 7. Verificación

```bash
cargo test -p juicy-ytmusic --offline
flutter analyze
```

Los tests son unitarios y sin red: parseo de playlistId, mapeo de items a
metadatos, redacción del resumen y parseo de argumentos de la CLI.
