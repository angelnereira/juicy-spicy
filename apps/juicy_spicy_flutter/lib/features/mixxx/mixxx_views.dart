import 'dart:async';

import 'package:flutter/material.dart';

import '../../services/bridge.dart';
import '../../ui_tokens.dart';
import '../decks/deck_widgets.dart';
import '../decks/deck_page.dart';

/// Vista BIG LIBRARY: biblioteca a pantalla completa con árbol, búsqueda y
/// tabla de pistas (misma semántica que la biblioteca inferior de la mesa).
class BigLibraryView extends StatelessWidget {
  BigLibraryView({super.key, BridgeLike? bridge})
    : bridge = bridge ?? BridgeClient.instance;

  final BridgeLike bridge;

  static const List<LibraryTrack> tracks = <LibraryTrack>[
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
    LibraryTrack(
      title: 'TORMENTA',
      artist: 'Minguito Sáez',
      album: 'Clásicos',
      bpm: 132,
      duration: '5:01',
    ),
    LibraryTrack(
      title: 'El Kid - Pelo negro',
      artist: 'DJ 48',
      album: 'Remixes',
      bpm: 126,
      duration: '2:58',
    ),
  ];

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.all(16),
      child: LibraryPanel(title: 'BIG LIBRARY', tracks: tracks, bridge: bridge),
    );
  }
}

/// Vista WAVEFORMS: dos decks con franja de onda amplia y el mezclador.
class WaveformsView extends StatelessWidget {
  WaveformsView({super.key, BridgeLike? bridge})
    : bridge = bridge ?? BridgeClient.instance;

  final BridgeLike bridge;

  @override
  Widget build(BuildContext context) =>
      DeckPage(bridge: bridge, showLibrary: false, waveformHeight: 150);
}

/// Vista 4 DECKS: cuatro plataformas en rejilla 2x2 y el mezclador.
class FourDecksView extends StatelessWidget {
  FourDecksView({super.key, BridgeLike? bridge})
    : bridge = bridge ?? BridgeClient.instance;

  final BridgeLike bridge;

  @override
  Widget build(BuildContext context) => DeckPage(
    bridge: bridge,
    minDecks: 4,
    showLibrary: false,
    waveformHeight: 64,
  );
}

/// Vista MIC/AUX: dos canales con ganancia, encendido y medidor de nivel.
class MicAuxPage extends StatefulWidget {
  MicAuxPage({super.key, BridgeLike? bridge})
    : bridge = bridge ?? BridgeClient.instance;

  final BridgeLike bridge;

  static const List<String> channels = <String>['MIC', 'AUX'];

  @override
  State<MicAuxPage> createState() => _MicAuxPageState();
}

class _MicAuxPageState extends State<MicAuxPage> {
  // Centro del recorrido: el fader MIC/AUX arranca neutro, como el crossfader.
  final Map<String, double> _gain = <String, double>{
    'MIC': JuicyMetrics.neutral,
    'AUX': JuicyMetrics.neutral,
  };
  final Set<String> _enabled = <String>{};

  Future<void> _setGain(String channel, double value) async {
    try {
      await widget.bridge.send('set_mic_gain', <String, dynamic>{
        'channel': channel.toLowerCase(),
        'value': value,
      });
    } catch (_) {
      // El daemon aún no expone este método: el fader sigue siendo local.
    }
  }

  Future<void> _toggle(String channel, bool on) async {
    setState(() {
      if (on) {
        _enabled.add(channel);
      } else {
        _enabled.remove(channel);
      }
    });
    try {
      await widget.bridge.send('set_mic_on', <String, dynamic>{
        'channel': channel.toLowerCase(),
        'on': on,
      });
    } catch (_) {
      if (mounted && !on) setState(() => _enabled.remove(channel));
    }
  }

  Widget _channel(BuildContext context, String channel) {
    final theme = Theme.of(context);
    final on = _enabled.contains(channel);

    return Expanded(
      child: Card(
        child: Padding(
          padding: const EdgeInsets.all(16),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  Text(channel, style: theme.textTheme.titleLarge),
                  const Spacer(),
                  Semantics(
                    label: '${channel.toLowerCase()}-on',
                    button: true,
                    child: IconButton(
                      key: Key('${channel.toLowerCase()}-on'),
                      onPressed: () => unawaited(_toggle(channel, !on)),
                      icon: Icon(
                        on ? Icons.mic : Icons.mic_off,
                        color: on
                            ? Theme.of(context).colorScheme.primary
                            : Theme.of(context).colorScheme.outline,
                      ),
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 12),
              Semantics(
                label: '${channel.toLowerCase()}-gain',
                container: true,
                child: Slider(
                  key: Key('${channel.toLowerCase()}-gain'),
                  value: _gain[channel] ?? JuicyMetrics.neutral,
                  onChanged: (value) => setState(() => _gain[channel] = value),
                  onChangeEnd: (value) => unawaited(_setGain(channel, value)),
                ),
              ),
              VuMeter(
                id: channel == 'MIC' ? 1 : 2,
                level: on ? (_gain[channel] ?? 0.5) : 0.0,
                semanticLabel: '${channel.toLowerCase()}-vu',
              ),
            ],
          ),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.all(16),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          for (var index = 0; index < MicAuxPage.channels.length; index++) ...[
            if (index > 0) const SizedBox(width: 12),
            _channel(context, MicAuxPage.channels[index]),
          ],
        ],
      ),
    );
  }
}
