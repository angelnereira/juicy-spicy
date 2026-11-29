//! Grabación de la salida master a WAV PCM16 desde un hilo separado.
//!
//! El callback de CPAL **nunca** hace E/S ni adquiere cerrojos: solo escribe
//! cada cuadro ya mezclado en un anillo SPSC acotado por deck (`try_push`,
//! descarta cuando está lleno y contabiliza la pérdida). El hilo escritor
//! consume un cuadro de cada deck activo, los suma y escribe PCM16...
//!
//! - archivo creado con `create_new` y permisos `0600` en directorio `0700`;
//! - nombre generado por [`juicy_core::recording_path`] (sin datos del cliente);
//! - buffer acotado: `RING_FRAMES` cuadros por deck, sin asignaciones en caliente;
//! - `stop` espera a que el hilo cierre el WAV y devuelve la ruta real.

use hound::{SampleFormat, WavSpec, WavWriter};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// Pads/decks máximos que puede mezclar el grabador (uno por slot).
pub const MAX_SLOTS: usize = 8;

/// Capacidad por deck: 4096 cuadros estereo ≈ 93 ms a 44.1 kHz.
pub const RING_FRAMES: usize = 4096;
const MASK: usize = RING_FRAMES - 1;

/// Canal de control acotado: nunca se acumulan órdenes de grabación.
const COMMAND_BOUND: usize = 4;
const ACK_TIMEOUT: Duration = Duration::from_secs(5);

type Ack = mpsc::Sender<Result<PathBuf, String>>;

enum Command {
    Start { path: PathBuf, sample_rate: u32, decks: Vec<u8>, ack: Ack },
    Stop { ack: Ack },
}

/// Anillo SPSC de cuadros estereo: un productor (callback) y un consumidor
/// (hilo escritor). Los contadores son mono-crecientes; el índice físico se
/// obtiene con `& MASK`, por eso la capacidad es potencia de dos.
struct FrameRing {
    left: Box<[AtomicU32]>,
    right: Box<[AtomicU32]>,
    write: AtomicUsize,
    read: AtomicUsize,
}

impl FrameRing {
    fn new() -> Self {
        Self {
            left: (0..RING_FRAMES).map(|_| AtomicU32::new(0)).collect(),
            right: (0..RING_FRAMES).map(|_| AtomicU32::new(0)).collect(),
            write: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
        }
    }

    /// Descarta lo pendiente al iniciar una sesión nueva.
    fn clear(&self) {
        self.read.store(self.write.load(Ordering::Acquire), Ordering::Release);
    }

    fn len(&self) -> usize {
        self.write.load(Ordering::Acquire).wrapping_sub(self.read.load(Ordering::Acquire))
    }

    /// No bloqueante: si no cabe, se pierde el cuadro y se contabiliza.
    fn try_push(&self, frame: [f32; 2]) -> bool {
        let write = self.write.load(Ordering::Relaxed);
        let read = self.read.load(Ordering::Acquire);
        if write.wrapping_sub(read) >= RING_FRAMES {
            return false;
        }
        let slot = write & MASK;
        self.left[slot].store(frame[0].to_bits(), Ordering::Relaxed);
        self.right[slot].store(frame[1].to_bits(), Ordering::Relaxed);
        self.write.store(write.wrapping_add(1), Ordering::Release);
        true
    }

    fn pop(&self) -> Option<[f32; 2]> {
        let read = self.read.load(Ordering::Relaxed);
        let write = self.write.load(Ordering::Acquire);
        if read == write {
            return None;
        }
        let slot = read & MASK;
        let frame = [
            f32::from_bits(self.left[slot].load(Ordering::Relaxed)),
            f32::from_bits(self.right[slot].load(Ordering::Relaxed)),
        ];
        self.read.store(read.wrapping_add(1), Ordering::Release);
        Some(frame)
    }
}

struct Session {
    writer: WavWriter<File>,
    decks: Vec<usize>,
    path: PathBuf,
}

/// Grabador compartido por los backends. `Clone` comparte los mismos anillos.
pub struct MasterRecorder {
    rings: Arc<Vec<FrameRing>>,
    active: Arc<AtomicBool>,
    dropped: Arc<AtomicU64>,
    commands: SyncSender<Command>,
}

impl MasterRecorder {
    /// Crea el grabador y lanza su hilo escritor (que arranca inactivo).
    pub fn new() -> Self {
        let rings: Arc<Vec<FrameRing>> =
            Arc::new((0..MAX_SLOTS).map(|_| FrameRing::new()).collect());
        let active = Arc::new(AtomicBool::new(false));
        let dropped = Arc::new(AtomicU64::new(0));
        let (commands, rx) = mpsc::sync_channel::<Command>(COMMAND_BOUND);
        let worker_rings = Arc::clone(&rings);
        let _worker = thread::Builder::new()
            .name("juicy-recorder".to_string())
            .spawn(move || writer_loop(worker_rings, rx))
            .ok();
        Self { rings, active, dropped, commands }
    }

    /// `true` mientras haya una sesión de grabación aceptada.
    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    /// Cuadros descartados por anillos llenos (diagnóstico, no bloqueante).
    pub fn dropped_frames(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// Llamado desde el callback de CPAL. `slot = deck - 1`.
    pub fn push_frame(&self, slot: usize, frame: [f32; 2]) {
        if slot >= MAX_SLOTS {
            return;
        }
        if !self.rings[slot].try_push(frame) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Inicia la grabación. Devuelve la ruta real del archivo creado.
    pub fn start(&self, path: &Path, sample_rate: u32, decks: &[u8]) -> Result<PathBuf, String> {
        if sample_rate == 0 {
            return Err("sample_rate debe ser mayor que cero".to_string());
        }
        if self.active.swap(true, Ordering::AcqRel) {
            return Err("ya hay una grabación activa".to_string());
        }
        let slots: Vec<u8> = decks
            .iter()
            .copied()
            .filter(|deck| *deck >= 1 && usize::from(*deck) <= MAX_SLOTS)
            .collect();
        let (ack_tx, ack_rx) = mpsc::channel();
        let result = self
            .commands
            .send(Command::Start {
                path: path.to_path_buf(),
                sample_rate,
                decks: slots,
                ack: ack_tx,
            })
            .map_err(|_| "el hilo grabador no está disponible".to_string())
            .and_then(|_| {
                ack_rx
                    .recv_timeout(ACK_TIMEOUT)
                    .map_err(|_| "el hilo grabador no respondió al iniciar".to_string())?
            });
        if result.is_err() {
            self.active.store(false, Ordering::Release);
        }
        result
    }

    /// Detiene la grabación, cierra el WAV y devuelve su ruta.
    pub fn stop(&self) -> Result<PathBuf, String> {
        if !self.active.swap(false, Ordering::AcqRel) {
            return Err("no hay grabación activa".to_string());
        }
        let (ack_tx, ack_rx) = mpsc::channel();
        self.commands
            .send(Command::Stop { ack: ack_tx })
            .map_err(|_| "el hilo grabador no está disponible".to_string())?;
        ack_rx
            .recv_timeout(ACK_TIMEOUT)
            .map_err(|_| "el hilo grabador no respondió al detener".to_string())?
    }
}

impl Default for MasterRecorder {
    fn default() -> Self {
        Self::new()
    }
}

// Sin `Drop`: al caer el último `MasterRecorder` se cierra el canal de órdenes
// y el hilo escritor termina solo. Si la sesión seguía abierta, el WAV queda
// sin finalizar, igual que ocurre al matar el proceso.

/// Escribe un cuadro mezclado si todos los decks activos tienen uno disponible.
/// `None` = aún no hay cuadro completo; `Some(Err)` = fallo de escritura.
fn mix_one_frame(session: &mut Option<Session>, rings: &[FrameRing]) -> Option<Result<(), String>> {
    let current = session.as_mut()?;
    // Sin decks activos no hay cuadros que mezclar (sesión de silencio).
    if current.decks.is_empty()
        || !current.decks.iter().all(|slot| rings[*slot].len() > 0)
    {
        return None;
    }
    let mut left = 0.0f32;
    let mut right = 0.0f32;
    for slot in &current.decks {
        let frame = rings[*slot].pop().unwrap_or([0.0, 0.0]);
        left += frame[0];
        right += frame[1];
    }
    let write = |writer: &mut WavWriter<File>, sample: f32| -> Result<(), String> {
        let pcm = (sample.clamp(-1.0, 1.0) * 32_767.0).round() as i16;
        writer.write_sample(pcm).map_err(|e| format!("error escribiendo WAV: {e}"))
    };
    Some(write(&mut current.writer, left).and_then(|_| write(&mut current.writer, right)))
}

/// Al detener se drena lo que ya llegó a los anillos: el último fragmento de
/// audio no se pierde aunque el hilo estuviera durmiendo 1 ms.
fn stop_session(session: &mut Option<Session>, rings: &[FrameRing]) -> Result<PathBuf, String> {
    // Acotado: aunque algún productor siga vivo, el cierre debe terminar.
    for _ in 0..4096 {
        if !matches!(mix_one_frame(session, rings), Some(Ok(()))) {
            break;
        }
    }
    match session.take() {
        Some(current) => current
            .writer
            .finalize()
            .map(|_| current.path)
            .map_err(|error| format!("no se pudo cerrar el WAV: {error}")),
        None => Err("no hay grabación activa".to_string()),
    }
}

fn writer_loop(rings: Arc<Vec<FrameRing>>, commands: Receiver<Command>) {
    let mut session: Option<Session> = None;
    while let Ok(command) = commands.recv() {
        match command {
            Command::Start { path, sample_rate, decks, ack } => {
                if session.is_some() {
                    let _ = ack.send(Err("ya hay una grabación activa".to_string()));
                    continue;
                }
                match open_wav(&path, sample_rate) {
                    Ok((writer, actual)) => {
                        for ring in rings.iter() {
                            ring.clear();
                        }
                        let slots = decks
                            .iter()
                            .map(|deck| usize::from(*deck) - 1)
                            .filter(|slot| *slot < MAX_SLOTS)
                            .collect();
                        session = Some(Session { writer, decks: slots, path: actual.clone() });
                        let _ = ack.send(Ok(actual));
                    }
                    Err(error) => {
                        let _ = ack.send(Err(error));
                    }
                }
            }
            Command::Stop { ack } => {
                let _ = ack.send(stop_session(&mut session, &rings));
            }
        }

        if session.is_none() {
            continue;
        }
        loop {
            match commands.try_recv() {
                Ok(Command::Stop { ack }) => {
                    let _ = ack.send(stop_session(&mut session, &rings));
                    break;
                }
                Ok(Command::Start { ack, .. }) => {
                    let _ = ack.send(Err("ya hay una grabación activa".to_string()));
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => break,
            }

            match mix_one_frame(&mut session, &rings) {
                Some(Ok(())) => {}
                Some(Err(error)) => {
                    eprintln!("juicy-audio: {error}");
                    session.take();
                    break;
                }
                None => thread::sleep(Duration::from_millis(1)),
            }
        }
    }
}

/// Abre el WAV con `create_new` (nunca sobreescribe) y permisos `0600`.
/// Si el nombre ya existe, añade un sufijo numérico antes de la extensión.
fn open_wav(path: &Path, sample_rate: u32) -> Result<(WavWriter<File>, PathBuf), String> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| format!("ruta de grabación sin directorio: {}", path.display()))?;
    create_private_dir(parent)?;
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("juicy-spicy");
    let extension = path.extension().and_then(|s| s.to_str()).unwrap_or("wav");

    for attempt in 0..10_000 {
        let candidate = if attempt == 0 {
            path.to_path_buf()
        } else {
            parent.join(format!("{stem}-{attempt}.{extension}"))
        };
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = match options.open(&candidate) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(format!("no se pudo crear {}: {error}", candidate.display()))
            }
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&candidate, fs::Permissions::from_mode(0o600));
        }
        let spec = WavSpec {
            channels: 2,
            sample_rate,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        };
        let writer = WavWriter::new(file, spec)
            .map_err(|error| format!("no se pudo inicializar el WAV: {error}"))?;
        return Ok((writer, candidate));
    }
    Err(format!("no se pudo elegir un nombre libre en {}", parent.display()))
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

    struct TempDir(PathBuf);
    impl TempDir {
        fn new() -> Self {
            let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("juicy-recorder-{}-{id}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn ring_is_bounded_and_fifo() {
        let ring = FrameRing::new();
        assert!(ring.len() == 0);
        for index in 0..RING_FRAMES {
            assert!(ring.try_push([index as f32, -(index as f32)]));
        }
        assert!(!ring.try_push([1.0, 1.0]), "el anillo debe estar lleno");
        assert_eq!(ring.len(), RING_FRAMES);
        assert_eq!(ring.pop(), Some([0.0, -0.0]));
        assert_eq!(ring.pop(), Some([1.0, -1.0]));
        assert!(ring.try_push([9.0, 9.0]));
        assert_eq!(ring.len(), RING_FRAMES - 1);
    }

    #[test]
    fn ring_clears_pending_frames() {
        let ring = FrameRing::new();
        assert!(ring.try_push([1.0, 1.0]));
        ring.clear();
        assert_eq!(ring.len(), 0);
        assert_eq!(ring.pop(), None);
    }

    #[test]
    fn writes_a_pcm16_wav_mixing_two_decks() {
        let dir = TempDir::new();
        let path = dir.0.join("recordings/me.wav");
        let recorder = MasterRecorder::new();
        assert!(!recorder.is_active());
        let started = recorder.start(&path, 44_100, &[1, 2]).unwrap();
        assert_eq!(started, path);
        assert!(recorder.is_active());
        assert!(recorder.start(&path, 44_100, &[1]).is_err());

        for _ in 0..100 {
            recorder.push_frame(0, [0.5, -0.5]);
            recorder.push_frame(1, [0.25, 0.25]);
        }
        let stopped = recorder.stop().unwrap();
        assert_eq!(stopped, path);
        assert!(!recorder.is_active());
        assert!(recorder.stop().is_err());

        let mut reader = hound::WavReader::open(&stopped).unwrap();
        let spec = reader.spec();
        assert_eq!(spec.channels, 2);
        assert_eq!(spec.sample_rate, 44_100);
        assert_eq!(spec.bits_per_sample, 16);
        let samples: Vec<i16> = reader.samples::<i16>().collect::<Result<_, _>>().unwrap();
        assert_eq!(samples.len(), 200);
        // 0.5 + 0.25 = 0.75 → 24525; -0.5 + 0.25 = -0.25 → -8192.
        assert_eq!(samples[0], 24_575);
        assert_eq!(samples[1], -8_192);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "el WAV debe ser privado");
            let dir_mode = fs::metadata(path.parent().unwrap()).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700, "el directorio debe ser privado");
        }
    }
}
