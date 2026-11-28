import 'package:flutter/foundation.dart';

import 'bridge.dart';

/// Estado de una importación de metadatos de YouTube Music.
enum YtMusicStatus { idle, importing, done, error }

/// Error de protocolo o de importación.
class YtMusicException implements Exception {
  const YtMusicException(this.message);

  final String message;

  @override
  String toString() => 'YtMusicException: $message';
}

/// Contrato mínimo del bridge que necesita esta integración.
///
/// Es una interfaz separada (además de [BridgeLike]) para poder inyectar un
/// fake en los tests sin levantar el daemon Rust. `BridgeClient` cumple este
/// contrato de forma implícita: expone el mismo método [send].
abstract class YtMusicBridge {
  Future<Map<String, dynamic>> send(
    String method, [
    Map<String, dynamic> params = const <String, dynamic>{},
  ]);
}

/// Adaptador por defecto hacia el bridge TCP compartido.
class _YtMusicDefaultBridge implements YtMusicBridge {
  const _YtMusicDefaultBridge();

  @override
  Future<Map<String, dynamic>> send(
    String method, [
    Map<String, dynamic> params = const <String, dynamic>{},
  ]) {
    return BridgeClient.instance.send(method, params);
  }
}

/// Resumen de la importación devuelto por el daemon.
class YtMusicSummary {
  const YtMusicSummary({
    required this.title,
    required this.count,
    required this.playlistId,
  });

  final String title;
  final int count;
  final String playlistId;

  /// Parsea el `result` de la respuesta `youtube_import`.
  ///
  /// Acepta `count` explícito o lo deduce de `tracks.length`, y ambos estilos
  /// de nombre (`playlist_id` / `playlistId`) por si el bridge serializa camelCase.
  static YtMusicSummary? fromResult(Object? result) {
    if (result is! Map) return null;
    final map = Map<String, dynamic>.from(result);

    final rawCount = map['count'];
    final tracks = map['tracks'];
    final count = rawCount is num
        ? rawCount.toInt()
        : (tracks is List ? tracks.length : 0);

    final title = (map['title'] ?? map['playlistTitle'] ?? 'Playlist importada')
        .toString();
    final playlistId =
        (map['playlist_id'] ?? map['playlistId'] ?? '').toString();

    return YtMusicSummary(
      title: title,
      count: count,
      playlistId: playlistId,
    );
  }

  @override
  String toString() => '$count pistas · $title';
}

/// Cliente de la integración: envía `youtube_import` por el bridge TCP y
/// publica estado + resumen para la UI.
class YtMusicService extends ChangeNotifier {
  YtMusicService({YtMusicBridge? bridge})
      : _bridge = bridge ?? const _YtMusicDefaultBridge();

  final YtMusicBridge _bridge;

  YtMusicStatus _status = YtMusicStatus.idle;
  YtMusicSummary? _summary;
  String? _error;

  YtMusicStatus get status => _status;
  YtMusicSummary? get summary => _summary;
  String? get error => _error;
  bool get isImporting => _status == YtMusicStatus.importing;

  /// Envía `{"id":"1","method":"youtube_import","params":{"url":"..."}}`.
  ///
  /// Lanza [YtMusicException] si falla; el estado queda en
  /// [YtMusicStatus.error] y el detalle en [error].
  Future<YtMusicSummary> import(String url) async {
    final trimmed = url.trim();
    if (trimmed.isEmpty) {
      _fail('La URL de la playlist no puede estar vacía');
      throw const YtMusicException('La URL de la playlist no puede estar vacía');
    }

    _status = YtMusicStatus.importing;
    _summary = null;
    _error = null;
    notifyListeners();

    try {
      final response = await _bridge.send(
        'youtube_import',
        <String, dynamic>{'url': trimmed},
      );
      if (response['ok'] != true) {
        throw YtMusicException(
          response['error']?.toString() ?? 'el daemon rechazó youtube_import',
        );
      }
      final parsed = YtMusicSummary.fromResult(response['result']);
      if (parsed == null) {
        throw const YtMusicException('respuesta sin result de importación');
      }
      _summary = parsed;
      _status = YtMusicStatus.done;
      _error = null;
      notifyListeners();
      return parsed;
    } catch (error) {
      // BridgeClient lanza BridgeException cuando ok:false; la vista solo
      // conoce YtMusicException, así que normalizamos cualquier fallo aquí.
      final message = error is YtMusicException
          ? error.message
          : 'falló la importación: $error';
      _fail(message);
      throw YtMusicException(message);
    }
  }

  /// Vuelve al estado inicial sin tocar el bridge.
  void reset() {
    _status = YtMusicStatus.idle;
    _summary = null;
    _error = null;
    notifyListeners();
  }

  void _fail(String message) {
    _status = YtMusicStatus.error;
    _error = message;
    notifyListeners();
  }
}
