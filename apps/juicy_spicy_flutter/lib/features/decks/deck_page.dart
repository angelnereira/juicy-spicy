import 'dart:async';

import 'package:flutter/material.dart';

import '../../services/bridge.dart';
import 'deck_widgets.dart';

export 'deck_widgets.dart'
    show DeckPanel, LibraryPanel, LibraryTrack, MixerSection, kMixerDeckIds;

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
  String? _mixerNotice;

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

  /// Renderiza todos los decks del snapshot. Si el daemon todavía publica
  /// menos de dos, se completan con decks vacíos para conservar la mesa.
  List<Map<String, dynamic>> _visibleDecks() {
    final decks = _decksOf(_state).toList();
    for (final id in kMixerDeckIds) {
      if (!decks.any((deck) => _deckId(deck) == id)) {
        decks.add(<String, dynamic>{
          'id': id,
          'bpm': 128.0,
          'playing': false,
          'track': null,
        });
      }
    }
    decks.sort((a, b) => _deckId(a).compareTo(_deckId(b)));
    return decks;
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

  /// Comandos del mezclador que el daemon quizá aún no implemente: se envían
  /// igual y un `ok:false` se degrada a un aviso local sin romper la mesa.
  Future<void> _sendMixer(
    String method,
    Map<String, dynamic> params,
  ) async {
    try {
      await widget.bridge.send(method, params);
      if (mounted && _mixerNotice != null) {
        setState(() => _mixerNotice = null);
      }
    } catch (_) {
      if (!mounted) return;
      setState(() {
        _mixerNotice =
            'Mezclador: $method no disponible en el daemon (controles locales activos).';
      });
    }
  }

  Future<void> _cue(int id) async {
    try {
      await widget.bridge.send('cue', <String, dynamic>{'deck': id});
    } catch (_) {
      // El daemon actual no expone `cue`: se materializa cargando la demo.
      await _send('load_track', <String, dynamic>{
        'deck': id,
        'path': kDemoTrackPath,
      });
    }
  }

  Widget _buildDeckPanel(BuildContext context, Map<String, dynamic> deck) {
    final id = _deckId(deck);
    final bpm = _bpmOf(deck);

    return DeckPanel(
      id: id,
      trackLabel: _trackLabel(deck),
      bpm: bpm,
      playing: deck['playing'] == true,
      onPlay: () => unawaited(_send(
            deck['playing'] == true ? 'pause' : 'play',
            <String, dynamic>{'deck': id},
          )),
      onCue: () => unawaited(_cue(id)),
      onSync: () => unawaited(
        _sendMixer('sync', <String, dynamic>{'deck': id}),
      ),
      onRateChanged: (value) => setState(() => _localBpm[id] = value),
      onRateChangeEnd: (value) => unawaited(
        _send('set_bpm', <String, dynamic>{'deck': id, 'bpm': value}),
      ),
    );
  }

  List<Widget> _deckWidgets(
    BuildContext context,
    List<Map<String, dynamic>> decks, {
    required bool wide,
  }) {
    final widgets = <Widget>[];
    for (var index = 0; index < decks.length; index++) {
      if (index > 0) {
        widgets.add(SizedBox(width: wide ? 12 : 0, height: wide ? 0 : 12));
      }
      final panel = _buildDeckPanel(context, decks[index]);
      widgets.add(wide ? Expanded(child: panel) : panel);
    }
    return widgets;
  }

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final connected = widget.bridge.connected;

    return LayoutBuilder(
      builder: (context, constraints) {
        final decks = _visibleDecks();
        final wide = constraints.maxWidth >= 900 && decks.length <= 2;

        return SingleChildScrollView(
          padding: const EdgeInsets.all(16),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  KeyedSubtree(
                    key: const Key('bridge-connection'),
                    child: Semantics(
                      label: 'bridge-connection',
                      container: true,
                      child: Chip(
                        avatar: Icon(
                          connected ? Icons.link : Icons.link_off,
                          size: 18,
                          color: connected
                              ? colors.onPrimaryContainer
                              : colors.onErrorContainer,
                        ),
                        backgroundColor: connected
                            ? colors.primaryContainer
                            : colors.errorContainer,
                        label: Text(connected ? 'Conectado' : 'Sin conexión'),
                      ),
                    ),
                  ),
                  const Spacer(),
                  Semantics(
                    label: 'load-demo',
                    button: true,
                    child: FilledButton.tonalIcon(
                      key: const Key('load-demo'),
                      onPressed: () => unawaited(
                        _send('load_track', <String, dynamic>{
                          'deck': 1,
                          'path': kDemoTrackPath,
                        }),
                      ),
                      icon: const Icon(Icons.audiotrack),
                      label: const Text('Cargar demo'),
                    ),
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
              if (_mixerNotice != null) ...[
                const SizedBox(height: 12),
                Text(
                  _mixerNotice!,
                  key: const Key('mixer-notice'),
                  style: TextStyle(color: colors.secondary),
                ),
              ],
              const SizedBox(height: 12),
              if (wide)
                Row(children: _deckWidgets(context, decks, wide: true))
              else
                Column(children: _deckWidgets(context, decks, wide: false)),
              const SizedBox(height: 12),
              MixerSection(
                decks: decks.map(_deckId).toList(growable: false),
                onCrossfader: (value) => unawaited(
                  _sendMixer('set_crossfader', <String, dynamic>{
                    'value': value,
                  }),
                ),
                onChannel: (deck, value) => unawaited(
                  _sendMixer('set_volume', <String, dynamic>{
                    'deck': deck,
                    'volume': value,
                  }),
                ),
                onEq: (deck, band, value) => unawaited(
                  _sendMixer('set_eq', <String, dynamic>{
                    'deck': deck,
                    'band': band,
                    'value': value,
                  }),
                ),
              ),
              const SizedBox(height: 12),
              const LibraryPanel(
                tracks: <LibraryTrack>[
                  LibraryTrack(
                    title: 'Dancehall Planet',
                    artist: 'juicy-spicy.mix',
                    bpm: 128,
                  ),
                ],
              ),
            ],
          ),
        );
      },
    );
  }
}
