import 'dart:async';

import 'package:flutter/material.dart';

import '../../services/bridge.dart';

/// Vista SAMPLES: ocho pads como los del rack de samples de Mixxx.
class SamplesPage extends StatefulWidget {
  SamplesPage({super.key, BridgeLike? bridge})
      : bridge = bridge ?? BridgeClient.instance;

  final BridgeLike bridge;

  static const int padCount = 8;

  @override
  State<SamplesPage> createState() => _SamplesPageState();
}

class _SamplesPageState extends State<SamplesPage> {
  final Set<int> _playing = <int>{};
  String? _notice;

  Future<void> _play(int sample) async {
    setState(() => _playing.add(sample));
    try {
      // Comando opcional del daemon: la degradación es solo visual.
      await widget.bridge.send('play_sample', <String, dynamic>{
        'sample': sample,
      });
      if (mounted && _notice != null) setState(() => _notice = null);
    } catch (_) {
      if (mounted) {
        setState(() => _notice = 'Samples: play_sample no disponible en el daemon.');
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = Theme.of(context).colorScheme;

    return Padding(
      padding: const EdgeInsets.all(16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Text('SAMPLES', style: theme.textTheme.titleLarge),
              const Spacer(),
              Text('BANK 1', style: theme.textTheme.labelLarge),
            ],
          ),
          const SizedBox(height: 16),
          Wrap(
            spacing: 12,
            runSpacing: 12,
            children: [
              for (var n = 1; n <= SamplesPage.padCount; n++)
                Semantics(
                  label: 'sample-$n',
                  button: true,
                  child: SizedBox(
                    width: 112,
                    height: 96,
                    child: FilledButton.tonal(
                      key: Key('sample-$n'),
                      onPressed: () => unawaited(_play(n)),
                      style: FilledButton.styleFrom(
                        backgroundColor: _playing.contains(n)
                            ? colors.primaryContainer
                            : colors.surfaceContainerHighest,
                      ),
                      child: Column(
                        mainAxisAlignment: MainAxisAlignment.center,
                        children: [
                          Icon(Icons.grid_view, color: colors.primary),
                          const SizedBox(height: 4),
                          Text('PAD $n'),
                        ],
                      ),
                    ),
                  ),
                ),
            ],
          ),
          if (_notice != null) ...[
            const SizedBox(height: 12),
            Text(
              _notice!,
              key: const Key('samples-notice'),
              style: TextStyle(color: colors.secondary),
            ),
          ],
        ],
      ),
    );
  }
}
