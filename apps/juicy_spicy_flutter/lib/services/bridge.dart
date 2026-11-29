import 'dart:async';
import 'dart:convert';
import 'dart:io';

/// Snapshot de estado publicado por el daemon juicy-spicy.
typedef BridgeState = Map<String, dynamic>;

/// Error de protocolo / transporte del bridge.
class BridgeException implements Exception {
  const BridgeException(this.message);

  final String message;

  @override
  String toString() => 'BridgeException: $message';
}

/// Contrato mínimo del bridge. Permite inyectar un fake en los widget tests
/// sin necesidad de que el daemon Rust esté corriendo.
abstract class BridgeLike {
  /// Último snapshot recibido, o `null` si aún no hay estado.
  BridgeState? get state;

  /// `true` mientras haya socket activo.
  bool get connected;

  /// Stream de snapshots (push `state_changed` y resultados de `status`).
  Stream<BridgeState> get states;

  /// Cambios en la base de datos (`db_changed`), por defecto vacío para fakes.
  Stream<Map<String, dynamic>> get dbChanges => const Stream<Map<String, dynamic>>.empty();

  /// Cambios de conectividad. Implementación por defecto para fakes simples.
  Stream<bool> get connectionChanges => const Stream<bool>.empty();

  /// Establece el socket (idempotente) y programa reconexión si falla.
  Future<void> connect();

  /// Envía `{"id","method","params"}` y resuelve con la respuesta correlacionada.
  /// Lanza [BridgeException] si el daemon responde `ok:false`, hay timeout o
  /// no hay conexión.
  Future<Map<String, dynamic>> send(
    String method, [
    Map<String, dynamic> params = const <String, dynamic>{},
  ]);
}

/// Cliente TCP del daemon local: 127.0.0.1:8787, JSON por línea.
class BridgeClient implements BridgeLike {
  BridgeClient({
    this.host = '127.0.0.1',
    this.port = 8787,
    this.reconnectDelay = const Duration(seconds: 2),
  });

  /// Cliente compartido por todas las pantallas de la app.
  static final BridgeClient instance = BridgeClient();

  final String host;
  final int port;
  final Duration reconnectDelay;

  final StreamController<BridgeState> _stateController =
      StreamController<BridgeState>.broadcast();
  final StreamController<bool> _connectionController =
      StreamController<bool>.broadcast();
  final StreamController<Map<String, dynamic>> _dbController =
      StreamController<Map<String, dynamic>>.broadcast();
  final Map<String, Completer<Map<String, dynamic>>> _pending = {};

  Socket? _socket;
  Timer? _reconnectTimer;
  int _nextId = 0;
  BridgeState? _state;

  @override
  BridgeState? get state => _state;

  @override
  bool get connected => _socket != null;

  @override
  Stream<BridgeState> get states => _stateController.stream;

  @override
  Stream<bool> get connectionChanges => _connectionController.stream;

  @override
  Stream<Map<String, dynamic>> get dbChanges => _dbController.stream;

  /// flutter_test ejecuta en un zone falso: abrir un [Socket] ahí deja I/O
  /// pendiente. Los tests inyectan un [BridgeLike] falso, así que el cliente
  /// real no hace red bajo prueba.
  static bool get _underFlutterTest =>
      Platform.environment['FLUTTER_TEST'] == 'true';

  /// Llamadas concurrentes comparten el mismo intento: `initState` conecta y
  /// enseguida pide `status`, y sin esto el `send` ve `_socket == null`.
  Future<void>? _connectFuture;

  @override
  Future<void> connect() {
    if (_underFlutterTest || _socket != null) return Future.value();
    final inFlight = _connectFuture;
    if (inFlight != null) return inFlight;
    final future = _openSocket();
    _connectFuture = future;
    return future.whenComplete(() => _connectFuture = null);
  }

  Future<void> _openSocket() async {
    _reconnectTimer?.cancel();
    _reconnectTimer = null;
    try {
      final socket = await Socket.connect(
        host,
        port,
        timeout: const Duration(seconds: 2),
      );
      _socket = socket;
      _connectionController.add(true);
      socket
          .cast<List<int>>()
          .transform(utf8.decoder)
          .transform(const LineSplitter())
          .listen(
            _handleLine,
            onError: (Object error, StackTrace stack) =>
                _lostConnection(socket),
            onDone: () => _lostConnection(socket),
            cancelOnError: true,
          );
    } catch (_) {
      _scheduleReconnect();
    }
  }

  @override
  Future<Map<String, dynamic>> send(
    String method, [
    Map<String, dynamic> params = const <String, dynamic>{},
  ]) async {
    if (_socket == null) await connect();
    final socket = _socket;
    if (socket == null) {
      throw BridgeException('daemon no disponible en $host:$port');
    }

    final id = '${++_nextId}';
    final completer = Completer<Map<String, dynamic>>();
    _pending[id] = completer;
    final request = <String, dynamic>{
      'id': id,
      'method': method,
      'params': params,
    };
    socket.add(utf8.encode('${jsonEncode(request)}\n'));

    try {
      return await completer.future.timeout(const Duration(seconds: 5));
    } on TimeoutException {
      _pending.remove(id);
      throw const BridgeException('timeout esperando respuesta del daemon');
    }
  }

  void _handleLine(String line) {
    final trimmed = line.trim();
    if (trimmed.isEmpty) return;

    Object? decoded;
    try {
      decoded = jsonDecode(trimmed);
    } on FormatException {
      return;
    }
    if (decoded is! Map<String, dynamic>) return;

    final message = decoded;
    if (message['event'] == 'state_changed') {
      final incoming = message['state'];
      if (incoming is Map<String, dynamic>) _publish(incoming);
      return;
    }
    if (message['event'] == 'db_changed') {
      final payload = message.containsKey('state')
          ? message['state']
          : Map<String, dynamic>.from(message);
      if (payload is Map<String, dynamic> && !_dbController.isClosed) {
        _dbController.add(payload);
      }
      return;
    }

    final id = message['id'];
    if (id is! String) return;
    final completer = _pending.remove(id);
    if (completer == null || completer.isCompleted) return;

    if (message['ok'] == true) {
      final result = message['result'];
      if (result is Map<String, dynamic> && result.containsKey('decks')) {
        _publish(result);
      }
      completer.complete(Map<String, dynamic>.from(message));
    } else {
      completer.completeError(
        BridgeException(message['error']?.toString() ?? 'error del daemon'),
      );
    }
  }

  void _publish(BridgeState incoming) {
    _state = Map<String, dynamic>.from(incoming);
    if (!_stateController.isClosed) _stateController.add(_state!);
  }

  void _lostConnection([Socket? socket]) {
    if (socket != null && !identical(socket, _socket)) return;
    final previous = _socket;
    _socket = null;
    previous?.destroy();
    _connectionController.add(false);

    const error = BridgeException('conexión perdida con el daemon');
    for (final completer in _pending.values) {
      if (!completer.isCompleted) completer.completeError(error);
    }
    _pending.clear();
    _scheduleReconnect();
  }

  void _scheduleReconnect() {
    if (_underFlutterTest || (_reconnectTimer?.isActive ?? false)) return;
    _reconnectTimer = Timer(reconnectDelay, () {
      _reconnectTimer = null;
      unawaited(connect().then((_) async {
        // Tras reconectar, refresca el estado automáticamente.
        try {
          await send('status');
        } on BridgeException {
          // El siguiente ciclo de reconexión lo reintentará.
        }
      }));
    });
  }

  /// Cierra el socket y los streams. Llamar al finalizar el ciclo de vida de
  /// la app (no lo hacen las páginas: el cliente es compartido).
  void dispose() {
    _reconnectTimer?.cancel();
    _reconnectTimer = null;
    final socket = _socket;
    _socket = null;
    socket?.destroy();

    const error = BridgeException('cliente cerrado');
    for (final completer in _pending.values) {
      if (!completer.isCompleted) completer.completeError(error);
    }
    _pending.clear();
    _stateController.close();
    _connectionController.close();
    _dbController.close();
  }
}
