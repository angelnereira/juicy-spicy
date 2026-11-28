import 'dart:async';

import 'package:flutter/material.dart';

import '../../services/bridge.dart';

/// Carpeta de ejemplo del repositorio, prefijada en el campo de ruta.
const String kDefaultLibraryPath =
    '/home/angel-nereira/Github-local-angelnereira/juicy-spicy/assets/audio';

/// Pista devuelta por `library_scan` (metadatos + ruta local del archivo).
@immutable
class LocalTrack {
  const LocalTrack({
    required this.title,
    required this.artist,
    required this.bpm,
    this.path,
  });

  final String title;
  final String artist;

  /// BPM estimado. Cero cuando el daemon no lo estimó.
  final double bpm;
  final String? path;

  static LocalTrack? fromJson(Object? value) {
    if (value is! Map) return null;
    final map = Map<String, dynamic>.from(value);
    final rawPath = map['path'] ?? map['file'] ?? map['url'] ?? map['source_url'];
    final fallbackTitle = rawPath?.toString().split(RegExp(r'[\\/]')).last;
    final title = (map['title'] ??
            map['name'] ??
            map['file'] ??
            fallbackTitle ??
            'Pista sin título')
        .toString();
    final artist =
        (map['artist'] ?? map['album_artist'] ?? map['author'] ?? 'Desconocido')
            .toString();
    final rawBpm = map['bpm'] ?? map['estimated_bpm'] ?? map['bpm_estimated'];
    final bpm = switch (rawBpm) {
      num value => value.toDouble(),
      String value => double.tryParse(value) ?? 0.0,
      _ => 0.0,
    };
    return LocalTrack(
      title: title,
      artist: artist,
      bpm: bpm,
      path: rawPath?.toString(),
    );
  }
}

/// Pestaña de biblioteca local: escanea una carpeta y carga pistas en los decks.
class LocalLibraryPage extends StatefulWidget {
  LocalLibraryPage({
    super.key,
    BridgeLike? bridge,
    this.onLoaded,
  }) : bridge = bridge ?? BridgeClient.instance;

  final BridgeLike bridge;

  /// Si se provee, se invoca tras cargar una pista para volver a la mesa.
  final VoidCallback? onLoaded;

  @override
  State<LocalLibraryPage> createState() => _LocalLibraryPageState();
}

class _LocalLibraryPageState extends State<LocalLibraryPage> {
  final TextEditingController _path =
      TextEditingController(text: kDefaultLibraryPath);

  StreamSubscription<bool>? _connectionSub;
  List<LocalTrack> _tracks = const <LocalTrack>[];
  String? _message;
  bool _scanning = false;

  @override
  void initState() {
    super.initState();
    _connectionSub = widget.bridge.connectionChanges.listen((_) {
      if (mounted) setState(() {});
    });
    unawaited(widget.bridge.connect());
  }

  @override
  void dispose() {
    _connectionSub?.cancel();
    _path.dispose();
    super.dispose();
  }

  List<LocalTrack> _parseTracks(Object? result) {
    Object? raw;
    if (result is Map) {
      raw = result['tracks'] ?? result['files'] ?? result['items'];
    } else if (result is List) {
      raw = result;
    }
    if (raw is! List) return const <LocalTrack>[];
    final tracks = <LocalTrack>[];
    for (final item in raw) {
      final track = LocalTrack.fromJson(item);
      if (track != null) tracks.add(track);
    }
    return tracks;
  }

  Future<void> _scan() async {
    final path = _path.text.trim();
    if (path.isEmpty) {
      setState(() => _message = 'Indica la ruta de la carpeta a escanear.');
      return;
    }

    setState(() {
      _scanning = true;
      _message = null;
    });
    try {
      final response = await widget.bridge.send(
        'library_scan',
        <String, dynamic>{'path': path},
      );
      if (!mounted) return;
      final tracks = _parseTracks(response['result']);
      setState(() {
        _tracks = tracks;
        _scanning = false;
        _message = tracks.isEmpty ? 'Sin pistas en esa carpeta.' : null;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _scanning = false;
        _message = 'No se pudo escanear la biblioteca: $error';
      });
    }
  }

  Future<void> _load(LocalTrack track, int deck) async {
    final path = track.path;
    if (path == null || path.isEmpty) {
      setState(() => _message = 'La pista no tiene ruta local para cargar.');
      return;
    }
    try {
      await widget.bridge.send(
        'library_load',
        <String, dynamic>{'deck': deck, 'path': path},
      );
      if (!mounted) return;
      setState(() => _message = '«${track.title}» cargada en el deck $deck.');
      widget.onLoaded?.call();
    } catch (error) {
      if (!mounted) return;
      setState(() => _message = 'No se pudo cargar en el deck $deck: $error');
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final theme = Theme.of(context);

    return ListView(
      padding: const EdgeInsets.all(16),
      children: [
        Text('Biblioteca local', style: theme.textTheme.titleLarge),
        const SizedBox(height: 8),
        Text(
          'Escanea una carpeta de audio y carga sus pistas en la mesa.',
          style: theme.textTheme.bodyMedium,
        ),
        const SizedBox(height: 16),
        Semantics(
          label: 'library-path',
          container: true,
          child: TextField(
            key: const Key('library-path-field'),
            controller: _path,
            decoration: const InputDecoration(
              labelText: 'Carpeta local',
              border: OutlineInputBorder(),
              prefixIcon: Icon(Icons.folder_outlined),
            ),
          ),
        ),
        const SizedBox(height: 12),
        Semantics(
          label: 'library-scan',
          button: true,
          child: FilledButton.icon(
            key: const Key('library-scan'),
            onPressed: _scanning ? null : () => unawaited(_scan()),
            icon: const Icon(Icons.search),
            label: const Text('Escanear'),
          ),
        ),
        if (_message != null) ...[
          const SizedBox(height: 12),
          Text(
            _message!,
            key: const Key('library-message'),
            style: TextStyle(color: colors.error),
          ),
        ],
        const SizedBox(height: 16),
        Text('Pistas encontradas', style: theme.textTheme.titleMedium),
        const SizedBox(height: 8),
        Card(
          child: Padding(
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if (_tracks.isEmpty)
                  const Padding(
                    padding: EdgeInsets.symmetric(vertical: 8),
                    child: Text('Aún no hay pistas. Pulsa «Escanear».'),
                  ),
                for (var index = 0; index < _tracks.length; index++) ...[
                  if (index > 0) const Divider(),
                  Semantics(
                    label: 'library-track-${index + 1}',
                    container: true,
                    child: Padding(
                      padding: const EdgeInsets.symmetric(vertical: 4),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          Row(
                            children: [
                              Expanded(
                                flex: 3,
                                child: Text(
                                  _tracks[index].title,
                                  style: theme.textTheme.bodyMedium,
                                ),
                              ),
                              Expanded(
                                flex: 3,
                                child: Text(
                                  _tracks[index].artist,
                                  style: theme.textTheme.bodySmall,
                                ),
                              ),
                              Expanded(
                                flex: 1,
                                child: Text(
                                  _tracks[index].bpm > 0
                                      ? _tracks[index].bpm.round().toString()
                                      : '—',
                                  style: theme.textTheme.bodySmall,
                                ),
                              ),
                            ],
                          ),
                          const SizedBox(height: 4),
                          Row(
                            children: [
                              for (final deck in const <int>[1, 2]) ...[
                                if (deck == 2) const SizedBox(width: 8),
                                Semantics(
                                  label: 'library-load-deck-$deck',
                                  button: true,
                                  child: OutlinedButton.icon(
                                    key: Key('library-load-$deck'),
                                    onPressed: () =>
                                        unawaited(_load(_tracks[index], deck)),
                                    icon: const Icon(Icons.audiotrack_outlined),
                                    label: Text('Deck $deck'),
                                  ),
                                ),
                              ],
                            ],
                          ),
                        ],
                      ),
                    ),
                  ),
                ],
              ],
            ),
          ),
        ),
      ],
    );
  }
}
