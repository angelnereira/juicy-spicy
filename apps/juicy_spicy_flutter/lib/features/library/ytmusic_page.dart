import 'dart:async';

import 'package:flutter/material.dart';

import '../../services/ytmusic.dart';

/// Pantalla de ejemplo de importación de metadatos desde YouTube Music.
class YtMusicPage extends StatefulWidget {
  YtMusicPage({super.key, YtMusicService? service})
      : service = service ?? YtMusicService();

  /// Playlist pública de referencia del usuario (valor prefijado en el campo).
  static const String defaultPlaylistUrl =
      'https://music.youtube.com/playlist?list=PLVP5zzarzgLw&si=3T29MGOtmv5Khe1Z&drli=1';

  /// Inyectable en tests: se puede pasar un servicio con un bridge falso.
  final YtMusicService service;

  @override
  State<YtMusicPage> createState() => _YtMusicPageState();
}

class _YtMusicPageState extends State<YtMusicPage> {
  final TextEditingController _controller = TextEditingController(
    text: YtMusicPage.defaultPlaylistUrl,
  );

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  Future<void> _import() async {
    try {
      await widget.service.import(_controller.text);
    } on YtMusicException {
      // El servicio ya publicó status=error y el mensaje en `error`.
    }
  }

  String _summaryText(YtMusicStatus status, YtMusicSummary? summary, String? error) {
    switch (status) {
      case YtMusicStatus.importing:
        return 'Importando metadatos…';
      case YtMusicStatus.error:
        return 'Error: ${error ?? 'desconocido'}';
      case YtMusicStatus.done:
        if (summary != null) {
          return '${summary.count} pistas · ${summary.title} '
              '(playlist ${summary.playlistId})';
        }
        return 'Importación completada.';
      case YtMusicStatus.idle:
        return 'Aún no se ha importado ninguna playlist.';
    }
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);

    return ListenableBuilder(
      listenable: widget.service,
      builder: (context, _) {
        final status = widget.service.status;
        final summary = widget.service.summary;

        return ListView(
          padding: const EdgeInsets.all(16),
          children: [
            Text('YouTube Music', style: theme.textTheme.titleLarge),
            const SizedBox(height: 8),
            Text(
              'Importa los metadatos de una playlist pública a la biblioteca local.',
              style: theme.textTheme.bodyMedium,
            ),
            const SizedBox(height: 16),
            TextField(
              key: const Key('ytmusic-url-field'),
              controller: _controller,
              decoration: const InputDecoration(
                labelText: 'URL de la playlist',
                border: OutlineInputBorder(),
                prefixIcon: Icon(Icons.link),
              ),
            ),
            const SizedBox(height: 12),
            FilledButton.icon(
              key: const Key('ytmusic-import-button'),
              onPressed: status == YtMusicStatus.importing
                  ? null
                  : () => unawaited(_import()),
              icon: status == YtMusicStatus.importing
                  ? const SizedBox.square(
                      dimension: 16,
                      child: CircularProgressIndicator(strokeWidth: 2),
                    )
                  : const Icon(Icons.download),
              label: const Text('Importar'),
            ),
            const SizedBox(height: 16),
            Card(
              child: Padding(
                padding: const EdgeInsets.all(16),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Icon(Icons.info_outline, color: theme.colorScheme.primary),
                        const SizedBox(width: 8),
                        Expanded(
                          child: Text(
                            'Solo metadatos, sin audio de YouTube. La reproducción '
                            'en juicy-spicy usa archivos locales del usuario.',
                            key: const Key('ytmusic-metadata-notice'),
                            style: theme.textTheme.bodySmall,
                          ),
                        ),
                      ],
                    ),
                    const Divider(),
                    Text('Resumen', style: theme.textTheme.titleSmall),
                    const SizedBox(height: 8),
                    Semantics(
                      label: 'Resumen de la importación',
                      child: Text(
                        _summaryText(status, summary, widget.service.error),
                        key: const Key('ytmusic-summary'),
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ],
        );
      },
    );
  }
}
