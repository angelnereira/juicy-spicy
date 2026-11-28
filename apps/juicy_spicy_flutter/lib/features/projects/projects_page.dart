import 'dart:async';

import 'package:flutter/material.dart';

import '../../services/bridge.dart';

/// Ruta prefijada del manifiesto de ejemplo.
const String kDefaultProjectPath = 'projects/juicy-spicy.jsmx';

/// Playlist devuelta por `project_open` (metadatos, nunca audio).
@immutable
class ProjectPlaylist {
  const ProjectPlaylist({
    required this.name,
    required this.playlistId,
    required this.sourceUrl,
    this.trackCount = 0,
    this.firstTrackPath,
  });

  final String name;
  final String playlistId;
  final String sourceUrl;
  final int trackCount;

  /// Ruta local de la primera pista, si el daemon la expone.
  final String? firstTrackPath;

  static ProjectPlaylist? fromJson(Object? value) {
    if (value is! Map) return null;
    final map = Map<String, dynamic>.from(value);
    final rawTracks = map['tracks'];
    var count = 0;
    String? firstPath;
    if (rawTracks is num) {
      count = rawTracks.toInt();
    } else if (rawTracks is List) {
      count = rawTracks.length;
      for (final item in rawTracks) {
        if (item is! Map) continue;
        final path = item['path'] ?? item['file'] ?? item['url'];
        if (path != null) {
          firstPath = path.toString();
          break;
        }
      }
    }
    return ProjectPlaylist(
      name: (map['name'] ?? 'Playlist').toString(),
      playlistId:
          (map['playlist_id'] ?? map['playlistId'] ?? '').toString(),
      sourceUrl: (map['source_url'] ?? map['sourceUrl'] ?? '').toString(),
      trackCount: count,
      firstTrackPath: firstPath,
    );
  }
}

/// Resumen del proyecto devuelto por `project_open`.
@immutable
class ProjectInfo {
  const ProjectInfo({
    required this.name,
    required this.entry,
    required this.playlists,
    this.summary,
  });

  final String name;
  final String entry;
  final List<ProjectPlaylist> playlists;
  final String? summary;

  static ProjectInfo? fromResult(Object? result) {
    if (result is! Map) return null;
    final map = Map<String, dynamic>.from(result);
    final raw = map['playlists'];
    final playlists = <ProjectPlaylist>[];
    if (raw is List) {
      for (final item in raw) {
        final playlist = ProjectPlaylist.fromJson(item);
        if (playlist != null) playlists.add(playlist);
      }
    }
    return ProjectInfo(
      name: (map['name'] ?? 'Proyecto').toString(),
      entry: (map['entry'] ?? '').toString(),
      playlists: playlists,
      summary: map['summary']?.toString(),
    );
  }
}

/// Pestaña de proyectos `.jsmx`: abre el manifiesto y muestra sus playlists.
class ProjectsPage extends StatefulWidget {
  ProjectsPage({
    super.key,
    BridgeLike? bridge,
    this.onLoaded,
  }) : bridge = bridge ?? BridgeClient.instance;

  final BridgeLike bridge;

  /// Si se provee, se invoca tras cargar una pista para volver a la mesa.
  final VoidCallback? onLoaded;

  @override
  State<ProjectsPage> createState() => _ProjectsPageState();
}

class _ProjectsPageState extends State<ProjectsPage> {
  final TextEditingController _path =
      TextEditingController(text: kDefaultProjectPath);

  StreamSubscription<bool>? _connectionSub;
  ProjectInfo? _project;
  String? _message;
  bool _opening = false;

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

  Future<void> _open() async {
    final path = _path.text.trim();
    if (path.isEmpty) {
      setState(() => _message = 'Indica la ruta del archivo .jsmx.');
      return;
    }

    setState(() {
      _opening = true;
      _message = null;
    });
    try {
      final response = await widget.bridge.send(
        'project_open',
        <String, dynamic>{'path': path},
      );
      if (!mounted) return;
      final project = ProjectInfo.fromResult(response['result']);
      setState(() {
        _opening = false;
        if (project != null) _project = project;
        _message = project == null
            ? 'El daemon no devolvió datos del proyecto.'
            : null;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _opening = false;
        _message = 'No se pudo abrir el proyecto: $error';
      });
    }
  }

  /// Carga la pista de la playlist en un deck. El daemon actual expone
  /// `load_track`; si añade `library_load` se usa esa ruta primero.
  Future<void> _load(ProjectPlaylist playlist, int deck) async {
    final path = playlist.firstTrackPath ?? _project?.entry;
    if (path == null || path.isEmpty) {
      setState(() => _message = 'La playlist no expone una pista local.');
      return;
    }

    final params = <String, dynamic>{'deck': deck, 'path': path};
    try {
      await widget.bridge.send('library_load', params);
    } catch (_) {
      try {
        await widget.bridge.send('load_track', params);
      } catch (error) {
        if (!mounted) return;
        setState(() => _message = 'No se pudo cargar en el deck $deck: $error');
        return;
      }
    }
    if (!mounted) return;
    setState(() => _message = '«${playlist.name}» enviada al deck $deck.');
    widget.onLoaded?.call();
  }

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final theme = Theme.of(context);

    return ListView(
      padding: const EdgeInsets.all(16),
      children: [
        Text('Proyectos', style: theme.textTheme.titleLarge),
        const SizedBox(height: 8),
        Text(
          'Abre un manifiesto .jsmx para ver sus playlists importadas.',
          style: theme.textTheme.bodyMedium,
        ),
        const SizedBox(height: 16),
        Semantics(
          label: 'project-path',
          container: true,
          child: TextField(
            key: const Key('project-path-field'),
            controller: _path,
            decoration: const InputDecoration(
              labelText: 'Archivo .jsmx',
              border: OutlineInputBorder(),
              prefixIcon: Icon(Icons.description_outlined),
            ),
          ),
        ),
        const SizedBox(height: 12),
        Semantics(
          label: 'project-open',
          button: true,
          child: FilledButton.icon(
            key: const Key('project-open'),
            onPressed: _opening ? null : () => unawaited(_open()),
            icon: const Icon(Icons.folder_open_outlined),
            label: const Text('Abrir proyecto'),
          ),
        ),
        if (_message != null) ...[
          const SizedBox(height: 12),
          Text(
            _message!,
            key: const Key('project-message'),
            style: TextStyle(color: colors.error),
          ),
        ],
        if (_project case final project?) ...[
          const SizedBox(height: 16),
          Card(
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Semantics(
                    label: 'project-name',
                    container: true,
                    child: Text(
                      project.name,
                      key: const Key('project-name'),
                      style: theme.textTheme.titleMedium,
                    ),
                  ),
                  const SizedBox(height: 4),
                  Semantics(
                    label: 'project-entry',
                    container: true,
                    child: Text(
                      'Entrada: ${project.entry}',
                      key: const Key('project-entry'),
                      style: theme.textTheme.bodySmall,
                    ),
                  ),
                  if (project.summary != null) ...[
                    const SizedBox(height: 8),
                    Text(
                      project.summary!,
                      key: const Key('project-summary'),
                      style: theme.textTheme.bodySmall,
                    ),
                  ],
                  const Divider(),
                  Text('Playlists', style: theme.textTheme.titleSmall),
                  const SizedBox(height: 8),
                  if (project.playlists.isEmpty)
                    const Text('El proyecto no declara playlists.'),
                  for (var index = 0;
                      index < project.playlists.length;
                      index++) ...[
                    if (index > 0) const Divider(),
                    _playlistCard(project.playlists[index], index + 1),
                  ],
                ],
              ),
            ),
          ),
        ],
      ],
    );
  }

  Widget _playlistCard(ProjectPlaylist playlist, int number) {
    final theme = Theme.of(context);
    return Semantics(
      label: 'project-playlist-$number',
      container: true,
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: 4),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Text(playlist.name, style: theme.textTheme.bodyMedium),
            Text(
              'playlist_id: ${playlist.playlistId}',
              style: theme.textTheme.bodySmall,
            ),
            Text(
              'source_url: ${playlist.sourceUrl}',
              style: theme.textTheme.bodySmall,
            ),
            if (playlist.trackCount > 0)
              Text(
                '${playlist.trackCount} pistas',
                style: theme.textTheme.bodySmall,
              ),
            const SizedBox(height: 4),
            Row(
              children: [
                for (final deck in const <int>[1, 2]) ...[
                  if (deck == 2) const SizedBox(width: 8),
                  Semantics(
                    label: 'project-load-deck-$deck',
                    button: true,
                    child: OutlinedButton.icon(
                      key: Key('project-load-$deck'),
                      onPressed: () => unawaited(_load(playlist, deck)),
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
    );
  }
}
