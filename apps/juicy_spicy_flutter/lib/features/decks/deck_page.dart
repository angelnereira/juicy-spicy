import 'dart:async';

import 'package:flutter/material.dart';

import '../../services/bridge.dart';
import 'deck_widgets.dart';
import 'stem_rack.dart';

export 'analog_knob.dart' show AnalogKnob;
export 'deck_widgets.dart'
    show DeckPanel, LibraryPanel, LibraryTrack, MixerSection, kMixerDeckIds;
export 'stem_rack.dart' show StemRack, StemDefinition;

/// El daemon resuelve el asset; se le envía la ruta absoluta del repositorio.
const String kDemoTrackPath =
    '/home/angel-nereira/Github-local-angelnereira/juicy-spicy/assets/audio/demo.wav';

/// Mesa principal. Las vistas WAVEFORMS y 4 DECKS reutilizan este widget con
/// otra altura de forma de onda / número mínimo de decks.
class DeckPage extends StatefulWidget {
  DeckPage({
    super.key,
    BridgeLike? bridge,
    this.minDecks = 2,
    this.showLibrary = true,
    this.waveformHeight = 80,
  }) : bridge = bridge ?? BridgeClient.instance;

  /// Cliente compartido con el resto de pantallas (inyectable en tests).
  final BridgeLike bridge;

  /// La vista 4 DECKS garantiza cuatro plataformas aunque el daemon publique menos.
  final int minDecks;

  /// Las vistas WAVEFORMS y 4 DECKS prescinden de la biblioteca inferior.
  final bool showLibrary;

  /// Altura de la franja de waveform.
  final double waveformHeight;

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

  List<int> get _requiredDeckIds {
    final ids = <int>{...kMixerDeckIds};
    for (var id = 1; id <= widget.minDecks; id++) {
      ids.add(id);
    }
    return ids.toList()..sort();
  }

  /// Renderiza todos los decks del snapshot. Si el daemon todavía publica
  /// menos de los necesarios, se completan con decks vacíos para conservar la
  /// mesa (y las cuatro plataformas en la vista 4 DECKS).
  List<Map<String, dynamic>> _visibleDecks() {
    final decks = _decksOf(_state).toList();
    for (final id in _requiredDeckIds) {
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

  int _deckId(Map<String, dynamic> deck) => (deck['id'] as num?)?.toInt() ?? 1;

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
      await widget.bridge.send(method, params ?? const <String, dynamic>{});
      if (mounted && _message != null) setState(() => _message = null);
    } catch (error) {
      if (mounted) setState(() => _message = '$method: $error');
    }
  }

  /// Comandos del mezclador que el daemon quizá aún no implemente: se envían
  /// igual y un `ok:false` se degrada a un aviso local sin romper la mesa.
  /// Los controles siguen activos localmente aunque el daemon no responda.
  Future<void> _sendMixer(String method, Map<String, dynamic> params) async {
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

  Widget _buildDeckPanel(
    BuildContext context,
    Map<String, dynamic> deck, {
    required double waveformHeight,
    required bool compact,
  }) {
    final id = _deckId(deck);
    final bpm = _bpmOf(deck);

    return DeckPanel(
      id: id,
      trackLabel: _trackLabel(deck),
      bpm: bpm,
      playing: deck['playing'] == true,
      waveformHeight: compact ? 40 : waveformHeight,
      compact: compact,
      onPlay: () => unawaited(
        _send(deck['playing'] == true ? 'pause' : 'play', <String, dynamic>{
          'deck': id,
        }),
      ),
      onCue: () => unawaited(_cue(id)),
      onSync: () =>
          unawaited(_sendMixer('sync', <String, dynamic>{'deck': id})),
      onRateChanged: (value) => setState(() => _localBpm[id] = value),
      onRateChangeEnd: (value) => unawaited(
        _send('set_bpm', <String, dynamic>{'deck': id, 'bpm': value}),
      ),
      onHotcue: (n) => unawaited(
        _sendMixer('hotcue', <String, dynamic>{'deck': id, 'n': n}),
      ),
      onLoop: (beats) => unawaited(
        _sendMixer('loop', <String, dynamic>{'deck': id, 'beats': beats}),
      ),
      onReloop: () =>
          unawaited(_sendMixer('reloop', <String, dynamic>{'deck': id})),
      // El daemon no expone `set_rate`: el rate se traduce a BPM y viaja por
      // `set_bpm`, que sí está en el contrato.
      onRatePercent: (rate) => unawaited(
        _sendMixer('set_bpm', <String, dynamic>{
          'deck': id,
          'bpm': DeckPanel.referenceBpm * (1 + rate / 100),
        }),
      ),
    );
  }

  Widget _decksLayout(List<Widget> panels, {required bool wide}) {
    if (panels.length <= 2) {
      if (wide) {
        return Row(
          children: [
            for (var index = 0; index < panels.length; index++) ...[
              if (index > 0) const SizedBox(width: 12),
              Expanded(child: panels[index]),
            ],
          ],
        );
      }
      return Column(
        children: [
          for (var index = 0; index < panels.length; index++) ...[
            if (index > 0) const SizedBox(height: 12),
            panels[index],
          ],
        ],
      );
    }

    // Cuatro decks: rejilla de dos columnas, como la vista 4 DECKS de Mixxx.
    final rows = <Widget>[];
    for (var index = 0; index < panels.length; index += 2) {
      final children = <Widget>[Expanded(child: panels[index])];
      if (index + 1 < panels.length) {
        children.addAll(<Widget>[
          const SizedBox(width: 12),
          Expanded(child: panels[index + 1]),
        ]);
      }
      rows.add(Row(children: children));
      if (index + 2 < panels.length) rows.add(const SizedBox(height: 12));
    }
    return Column(children: rows);
  }

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final connected = widget.bridge.connected;

    return LayoutBuilder(
      builder: (context, constraints) {
        final decks = _visibleDecks();
        final wide = constraints.maxWidth >= 900 && decks.length <= 2;
        // La mesa compacta se activa en ventanas de escritorio con biblioteca
        // (MIXER); WAVEFORMS y 4 DECKS conservan su forma de onda amplia.
        final compact = widget.showLibrary && constraints.maxHeight >= 560;

        // Bajo cada deck se apila su rack de cuatro stems.
        final panels = <Widget>[
          for (final deck in decks)
            Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              mainAxisSize: MainAxisSize.min,
              children: [
                _buildDeckPanel(
                  context,
                  deck,
                  waveformHeight: widget.waveformHeight,
                  compact: compact,
                ),
                SizedBox(height: compact ? 2 : 8),
                StemRack(
                  deck: _deckId(deck),
                  bridge: widget.bridge,
                  compact: compact,
                ),
              ],
            ),
        ];

        final status = Row(
          children: [
            KeyedSubtree(
              key: const Key('bridge-connection'),
              // Alias anidados: ambos nombres aparecen como nodos propios en
              // el árbol AT-SPI. `explicitChildNodes` evita que se fusionen.
              child: Semantics(
                label: 'bridge-status',
                container: true,
                explicitChildNodes: true,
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
        );

        final children = <Widget>[
          status,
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
          const SizedBox(height: 6),
          _decksLayout(panels, wide: wide),
          const SizedBox(height: 6),
          MixerSection(
            decks: decks.map(_deckId).toList(growable: false),
            compact: compact,
            onCrossfader: (value) => unawaited(
              _sendMixer('set_crossfader', <String, dynamic>{'value': value}),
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
            onGain: (deck, value) => unawaited(
              _sendMixer('set_gain', <String, dynamic>{
                'deck': deck,
                'value': value,
              }),
            ),
            // El protocolo admite unit 1|2; en la vista 4 DECKS el canal 3/4
            // comparte unidad con el 1/2 (`(deck - 1) % 2`).
            onFilter: (deck, value) => unawaited(
              _sendMixer('set_effect', <String, dynamic>{
                'unit': ((deck - 1) % 2) + 1,
                'effect': 'filter',
                'on': true,
                'value': value,
              }),
            ),
            onOutput: (output, on) => unawaited(
              _sendMixer('set_output', <String, dynamic>{
                'output': output,
                'on': on,
              }),
            ),
            onFxSelect: (deck, unit) => unawaited(
              _sendMixer('set_fx_unit', <String, dynamic>{
                'deck': deck,
                'unit': unit,
              }),
            ),
          ),
        ];

        Widget libraryPanel() => LibraryPanel(
          bridge: widget.bridge,
          compact: compact,
          tracks: const <LibraryTrack>[
            LibraryTrack(
              title: 'Dancehall Planet',
              artist: 'juicy-spicy.mix',
              album: 'Sunset Sessions',
              bpm: 128,
              duration: '3:42',
            ),
            LibraryTrack(
              title: 'Rakatakata',
              artist: 'Kafu Banton',
              album: 'Latino Mix',
              bpm: 136,
              duration: '4:08',
            ),
            LibraryTrack(
              title: 'La Cumbia de Don Mar',
              artist: 'Varios',
              album: 'Colección',
              bpm: 98,
              duration: '3:17',
            ),
          ],
        );

        // En escritorio mesa y biblioteca conviven sin scroll externo. La
        // biblioteca es generosa: ~45% de la altura disponible, con tabla de
        // al menos 180 lógicos; la mesa se condensa para caber por encima.
        if (compact) {
          final libraryHeight = (constraints.maxHeight * 0.45).clamp(
            240.0,
            380.0,
          );
          final deskHeight = constraints.maxHeight - libraryHeight;
          return Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              SizedBox(
                height: deskHeight,
                child: SingleChildScrollView(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 12,
                    vertical: 6,
                  ),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: children,
                  ),
                ),
              ),
              SizedBox(
                height: libraryHeight,
                child: Padding(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 12,
                    vertical: 4,
                  ),
                  child: libraryPanel(),
                ),
              ),
            ],
          );
        }

        return SingleChildScrollView(
          padding: const EdgeInsets.all(16),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              ...children,
              if (widget.showLibrary) ...[
                const SizedBox(height: 12),
                libraryPanel(),
              ],
            ],
          ),
        );
      },
    );
  }
}
