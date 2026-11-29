import 'dart:async';

import 'package:flutter/material.dart';

import '../../services/bridge.dart';

/// Un stem del rack de un deck. `id` es la etiqueta semántica/UI,
/// `protocolId` es el valor canónico que espera `Stem::parse` en Rust.
@immutable
class StemDefinition {
  const StemDefinition(this.id, this.label, this.protocolId);

  final String id;
  final String label;
  final String protocolId;
}

/// Rack de cuatro stems bajo cada deck: BASS, LOW-MID, HIGH y AIR/VOCAL.
/// Cada fila tiene ganancia y ON/MUTE, y habla con `stem_set` / `stems_get`.
/// Si el daemon no expone esos métodos, los controles siguen activos en local.
class StemRack extends StatefulWidget {
  StemRack({
    super.key,
    required this.deck,
    BridgeLike? bridge,
    this.compact = false,
  }) : bridge = bridge ?? BridgeClient.instance;

  final int deck;
  final BridgeLike bridge;

  /// En la mesa de PC los cuatro stems van en una sola fila.
  final bool compact;

  static const List<StemDefinition> stems = <StemDefinition>[
    StemDefinition('bass', 'BASS', 'bass'),
    StemDefinition('low-mid', 'LOW-MID', 'low_mid'),
    StemDefinition('high', 'HIGH', 'high'),
    StemDefinition('air-vocal', 'AIR/VOCAL', 'air'),
  ];

  @override
  State<StemRack> createState() => _StemRackState();
}

class _StemRackState extends State<StemRack> {
  final Map<String, double> _gain = <String, double>{};
  final Set<String> _on = <String>{};
  String? _notice;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  /// Hidrata el rack desde `stems_get {deck}`. Un daemon antiguo o una
  /// respuesta sin stems conserva los valores locales por defecto.
  Future<void> _load() async {
    try {
      final response = await widget.bridge.send('stems_get', <String, dynamic>{
        'deck': widget.deck,
      });
      final parsed = _parseStems(response['result']);
      if (!mounted || parsed.isEmpty) return;
      setState(() {
        for (final entry in parsed.entries) {
          _gain[entry.key] = entry.value.$1;
          if (entry.value.$2) {
            _on.add(entry.key);
          } else {
            _on.remove(entry.key);
          }
        }
      });
    } catch (_) {
      // Degradación local: el rack se dibuja con ganancia 0.5 y todo en MUTE.
    }
  }

  static String _normalize(Object? value) {
    final id = value
        .toString()
        .toLowerCase()
        .replaceAll(' ', '-')
        .replaceAll('_', '-')
        .replaceAll('/', '-');
    // El daemon publica `air` / `low_mid`; la UI usa `air-vocal` / `low-mid`.
    return switch (id) {
      'air' || 'vocal' => 'air-vocal',
      _ => id,
    };
  }

  static double _asDouble(Object? value) => switch (value) {
    num number => number.toDouble(),
    String text => double.tryParse(text) ?? 0.5,
    _ => 0.5,
  };

  /// Acepta tanto `{"stems":[{"stem":"bass","gain":0.7,"on":true}]}` como
  /// `{"stems":{"bass":{"gain":0.7,"on":true}}}` y una lista directa.
  Map<String, (double, bool)> _parseStems(Object? result) {
    Object? raw = result;
    if (result is Map) {
      raw = result['stems'] ?? result['channels'] ?? result['values'];
    }
    final known = StemRack.stems.map((stem) => stem.id).toSet();
    final parsed = <String, (double, bool)>{};

    if (raw is List) {
      for (final item in raw) {
        if (item is! Map) continue;
        final id = _normalize(item['stem'] ?? item['name'] ?? item['id']);
        if (!known.contains(id)) continue;
        parsed[id] = (
          _asDouble(item['gain'] ?? item['value']),
          item['on'] == true || item['enabled'] == true,
        );
      }
    } else if (raw is Map) {
      for (final entry in raw.entries) {
        final id = _normalize(entry.key);
        if (!known.contains(id)) continue;
        final value = entry.value;
        if (value is Map) {
          parsed[id] = (
            _asDouble(value['gain'] ?? value['value']),
            value['on'] == true || value['enabled'] == true,
          );
        } else if (value is num) {
          parsed[id] = (value.toDouble(), false);
        }
      }
    }
    return parsed;
  }

  Future<void> _send(String stem, {double? gain, bool? on}) async {
    final nextGain = gain ?? _gain[stem] ?? 0.5;
    final nextOn = on ?? _on.contains(stem);
    final protocolId = StemRack.stems
        .firstWhere(
          (definition) => definition.id == stem,
          orElse: () => StemRack.stems.first,
        )
        .protocolId;
    try {
      await widget.bridge.send('stem_set', <String, dynamic>{
        'deck': widget.deck,
        'stem': protocolId,
        'gain': nextGain,
        'on': nextOn,
      });
      if (mounted && _notice != null) setState(() => _notice = null);
    } catch (_) {
      if (!mounted) return;
      setState(
        () => _notice = 'Stems: stem_set no disponible en el daemon (controles locales activos).',
      );
    }
  }

  void _toggle(String stem) {
    final next = !_on.contains(stem);
    setState(() {
      if (next) {
        _on.add(stem);
      } else {
        _on.remove(stem);
      }
    });
    unawaited(_send(stem, on: next));
  }

  @override
  Widget build(BuildContext context) =>
      widget.compact ? _buildCompact(context) : _buildFull(context);

  /// Cuatro controles en una sola fila: etiqueta corta, slider y ON/MUTE.
  Widget _buildCompact(BuildContext context) {
    final theme = Theme.of(context);
    final colors = theme.colorScheme;

    return Semantics(
      label: 'stem-rack-${widget.deck}',
      container: true,
      child: Card(
        key: Key('stem-rack-${widget.deck}'),
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 4),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                'STEMS · DECK ${widget.deck}',
                style: theme.textTheme.labelSmall,
              ),
              Row(
                children: [
                  for (final stem in StemRack.stems)
                    Expanded(
                      child: Semantics(
                        label: 'stem-${widget.deck}-${stem.id}',
                        button: true,
                        child: KeyedSubtree(
                          key: Key('stem-${widget.deck}-${stem.id}'),
                          child: Column(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              ExcludeSemantics(
                                child: Text(switch (stem.id) {
                                  'low-mid' => 'LOW',
                                  'air-vocal' => 'AIR',
                                  _ => stem.label,
                                }, style: theme.textTheme.labelSmall),
                              ),
                              SizedBox(
                                height: 22,
                                child: Semantics(
                                  label: 'stem-${widget.deck}-${stem.id}-gain',
                                  container: true,
                                  child: Slider(
                                    key: Key(
                                      'stem-${widget.deck}-${stem.id}-gain',
                                    ),
                                    value: _gain[stem.id] ?? 0.5,
                                    onChanged: (value) =>
                                        setState(() => _gain[stem.id] = value),
                                    onChangeEnd: (value) =>
                                        unawaited(_send(stem.id, gain: value)),
                                  ),
                                ),
                              ),
                              Semantics(
                                label: 'stem-${widget.deck}-${stem.id}-toggle',
                                button: true,
                                child: SizedBox(
                                  height: 22,
                                  child: FilledButton.tonal(
                                    key: Key(
                                      'stem-${widget.deck}-${stem.id}-toggle',
                                    ),
                                    onPressed: () => _toggle(stem.id),
                                    style: FilledButton.styleFrom(
                                      padding: EdgeInsets.zero,
                                      minimumSize: Size.zero,
                                      tapTargetSize:
                                          MaterialTapTargetSize.shrinkWrap,
                                    ),
                                    child: Text(
                                      _on.contains(stem.id) ? 'ON' : 'MUTE',
                                      style: theme.textTheme.labelSmall
                                          ?.copyWith(
                                            color: _on.contains(stem.id)
                                                ? colors.onPrimaryContainer
                                                : colors.onSecondaryContainer,
                                          ),
                                    ),
                                  ),
                                ),
                              ),
                            ],
                          ),
                        ),
                      ),
                    ),
                ],
              ),
              if (_notice != null)
                Text(
                  _notice!,
                  key: Key('stem-notice-${widget.deck}'),
                  style: TextStyle(color: colors.secondary),
                ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _buildFull(BuildContext context) {
    final theme = Theme.of(context);

    return Semantics(
      label: 'stem-rack-${widget.deck}',
      container: true,
      child: Card(
        key: Key('stem-rack-${widget.deck}'),
        child: Padding(
          padding: const EdgeInsets.all(8),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            mainAxisSize: MainAxisSize.min,
            children: [
              Row(
                children: [
                  Text(
                    'STEMS · DECK ${widget.deck}',
                    style: theme.textTheme.labelLarge,
                  ),
                ],
              ),
              for (final stem in StemRack.stems)
                Semantics(
                  label: 'stem-${widget.deck}-${stem.id}',
                  button: true,
                  child: KeyedSubtree(
                    key: Key('stem-${widget.deck}-${stem.id}'),
                    child: Row(
                      children: [
                        ExcludeSemantics(
                          child: SizedBox(
                            width: 88,
                            child: Text(
                              stem.label,
                              style: theme.textTheme.labelSmall,
                            ),
                          ),
                        ),
                        Expanded(
                          child: Semantics(
                            label: 'stem-${widget.deck}-${stem.id}-gain',
                            container: true,
                            child: Slider(
                              key: Key('stem-${widget.deck}-${stem.id}-gain'),
                              value: _gain[stem.id] ?? 0.5,
                              onChanged: (value) =>
                                  setState(() => _gain[stem.id] = value),
                              onChangeEnd: (value) =>
                                  unawaited(_send(stem.id, gain: value)),
                            ),
                          ),
                        ),
                        Semantics(
                          label: 'stem-${widget.deck}-${stem.id}-toggle',
                          button: true,
                          child: FilledButton.tonalIcon(
                            key: Key('stem-${widget.deck}-${stem.id}-toggle'),
                            onPressed: () => _toggle(stem.id),
                            icon: Icon(
                              _on.contains(stem.id)
                                  ? Icons.volume_up
                                  : Icons.volume_off,
                            ),
                            label: Text(_on.contains(stem.id) ? 'ON' : 'MUTE'),
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              if (_notice != null)
                Text(
                  _notice!,
                  key: Key('stem-notice-${widget.deck}'),
                  style: TextStyle(color: theme.colorScheme.secondary),
                ),
            ],
          ),
        ),
      ),
    );
  }
}
