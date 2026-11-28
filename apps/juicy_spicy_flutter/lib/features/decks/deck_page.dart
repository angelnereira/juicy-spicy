import 'dart:async';

import 'package:flutter/material.dart';

import '../../services/bridge.dart';

/// El daemon resuelve el asset; se le envía la ruta absoluta del repositorio.
const String kDemoTrackPath =
    '/home/angel-nereira/Github-local-angelnereira/juicy-spicy/assets/audio/demo.wav';

class DeckPage extends StatefulWidget {
  DeckPage({super.key, BridgeLike? bridge})
      : bridge = bridge ?? BridgeClient.instance;

  /// Cliente compartido con el resto de pantallas (inyectable en tests).
  final BridgeLike bridge;

  @override
  State<DeckPage> createState() => _DeckPageState();
}

class _DeckPageState extends State<DeckPage> {
  StreamSubscription<BridgeState>? _stateSub;
  StreamSubscription<bool>? _connectionSub;
  BridgeState? _state;
  final Map<int, double> _localBpm = <int, double>{};
  String? _message;

  @override
  void initState() {
    super.initState();
    _state = widget.bridge.state;
    _stateSub = widget.bridge.states.listen((state) {
      if (!mounted) return;
      setState(() {
        _state = state;
        for (final deck in _decksOf(state)) {
          _localBpm.remove(_deckId(deck));
        }
      });
    });
    _connectionSub = widget.bridge.connectionChanges.listen((_) {
      if (mounted) setState(() {});
    });
    unawaited(widget.bridge.connect());
    unawaited(_send('status'));
  }

  @override
  void dispose() {
    _stateSub?.cancel();
    _connectionSub?.cancel();
    super.dispose();
  }

  List<Map<String, dynamic>> _decksOf(BridgeState? state) {
    final raw = state?['decks'];
    if (raw is! List) return const <Map<String, dynamic>>[];
    return <Map<String, dynamic>>[
      for (final item in raw)
        if (item is Map<String, dynamic>) item,
    ];
  }

  int _deckId(Map<String, dynamic> deck) =>
      (deck['id'] as num?)?.toInt() ?? 1;

  double _bpmOf(Map<String, dynamic> deck) {
    final id = _deckId(deck);
    final serverBpm = (deck['bpm'] as num?)?.toDouble() ?? 128.0;
    return _localBpm[id] ?? serverBpm;
  }

  String _trackLabel(Map<String, dynamic> deck) {
    final track = deck['track'];
    if (track == null) return 'Sin pista cargada';
    if (track is String) return track;
    if (track is Map) {
      final name = track['name'] ?? track['title'] ?? track['path'];
      if (name != null) return name.toString();
    }
    return 'Pista cargada';
  }

  Future<void> _send(String method, [Map<String, dynamic>? params]) async {
    try {
      await widget.bridge.send(
        method,
        params ?? const <String, dynamic>{},
      );
      if (mounted && _message != null) setState(() => _message = null);
    } catch (error) {
      if (mounted) setState(() => _message = '$method: $error');
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final decks = _decksOf(_state);
    final connected = widget.bridge.connected;

    return ListView(
      padding: const EdgeInsets.all(16),
      children: [
        Row(
          children: [
            Chip(
              key: const Key('bridge-connection'),
              avatar: Icon(
                connected ? Icons.link : Icons.link_off,
                size: 18,
                color: connected ? colors.onPrimaryContainer : colors.onErrorContainer,
              ),
              backgroundColor:
                  connected ? colors.primaryContainer : colors.errorContainer,
              label: Text(connected ? 'Conectado' : 'Sin conexión'),
            ),
            const Spacer(),
            FilledButton.tonalIcon(
              key: const Key('load-demo'),
              onPressed: () => unawaited(
                _send('load_track', {'deck': 1, 'path': kDemoTrackPath}),
              ),
              icon: const Icon(Icons.audiotrack),
              label: const Text('Cargar demo'),
            ),
          ],
        ),
        if (_message != null) ...[
          const SizedBox(height: 12),
          Text(
            _message!,
            key: const Key('bridge-error'),
            style: TextStyle(color: colors.error),
          ),
        ],
        const SizedBox(height: 12),
        if (decks.isEmpty)
          Card(
            child: ListTile(
              leading: const Icon(Icons.hourglass_empty),
              title: const Text('Esperando estado del daemon…'),
            ),
          )
        else
          for (final deck in decks) ...[
            _buildDeckCard(context, deck),
            const SizedBox(height: 12),
          ],
      ],
    );
  }

  Widget _buildDeckCard(BuildContext context, Map<String, dynamic> deck) {
    final colors = Theme.of(context).colorScheme;
    final id = _deckId(deck);
    final playing = deck['playing'] == true;
    final bpm = _bpmOf(deck);

    return Card(
      child: Padding(
        padding: const EdgeInsets.all(20),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Expanded(
                  child: Text(
                    'Deck $id',
                    style: Theme.of(context).textTheme.headlineSmall,
                  ),
                ),
                if (playing) Icon(Icons.play_circle_fill, color: colors.primary),
              ],
            ),
            const SizedBox(height: 12),
            Card(
              clipBehavior: Clip.antiAlias,
              child: Container(
                height: 72,
                width: double.infinity,
                color: colors.surfaceContainerHighest,
                child: Center(child: Icon(Icons.graphic_eq, color: colors.primary)),
              ),
            ),
            const SizedBox(height: 12),
            Text(
              _trackLabel(deck),
              key: Key('track-$id'),
              style: Theme.of(context).textTheme.bodyMedium,
            ),
            const SizedBox(height: 8),
            Text('${bpm.round()} BPM', key: Key('bpm-$id')),
            Slider(
              key: Key('bpm-slider-$id'),
              value: bpm.clamp(60.0, 200.0),
              min: 60,
              max: 200,
              onChanged: (value) => setState(() => _localBpm[id] = value),
              onChangeEnd: (value) => unawaited(
                _send('set_bpm', {'deck': id, 'bpm': value}),
              ),
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 12,
              children: [
                FilledButton.icon(
                  key: Key('play-$id'),
                  onPressed: () => unawaited(_send('play', {'deck': id})),
                  icon: const Icon(Icons.play_arrow),
                  label: const Text('Play'),
                ),
                OutlinedButton.icon(
                  key: Key('pause-$id'),
                  onPressed: () => unawaited(_send('pause', {'deck': id})),
                  icon: const Icon(Icons.pause),
                  label: const Text('Pause'),
                ),
                OutlinedButton.icon(
                  key: Key('cue-$id'),
                  // El contrato del daemon no expone `cue`: se materializa
                  // cargando la pista demo en el deck.
                  onPressed: () => unawaited(
                    _send('load_track', {'deck': id, 'path': kDemoTrackPath}),
                  ),
                  icon: const Icon(Icons.flash_on),
                  label: const Text('Cue'),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}
