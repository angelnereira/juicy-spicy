import 'dart:async';

import 'package:flutter/material.dart';

import '../../services/bridge.dart';

/// Vista EFFECTS: dos unidades FX y la lista de efectos disponibles.
class EffectsPage extends StatefulWidget {
  EffectsPage({super.key, BridgeLike? bridge})
      : bridge = bridge ?? BridgeClient.instance;

  final BridgeLike bridge;

  /// Nombres del protocolo del daemon Rust (`EffectKind::parse`).
  static const List<String> availableEffects = <String>[
    'flanger',
    'echo',
    'reverb',
    'filter',
  ];
  static const List<int> units = <int>[1, 2];

  /// Etiqueta legible sin cambiar el valor enviado al bridge.
  static String labelOf(String effect) =>
      effect.isEmpty ? effect : effect[0].toUpperCase() + effect.substring(1);

  @override
  State<EffectsPage> createState() => _EffectsPageState();
}

class _EffectsPageState extends State<EffectsPage> {
  final Map<int, String> _selected = <int, String>{1: 'flanger', 2: 'echo'};
  final Set<int> _enabled = <int>{};
  String? _notice;

  Future<void> _setEffect(int unit, bool on) async {
    setState(() {
      if (on) {
        _enabled.add(unit);
      } else {
        _enabled.remove(unit);
      }
    });
    try {
      // El daemon está incorporando `set_effect`; si aún no lo expone, el
      // estado local se mantiene y se avisa sin lanzar excepciones.
      await widget.bridge.send('set_effect', <String, dynamic>{
        'unit': unit,
        'effect': _selected[unit] ?? EffectsPage.availableEffects.first,
        'on': on,
      });
      if (mounted && _notice != null) setState(() => _notice = null);
    } catch (_) {
      if (mounted) {
        setState(() => _notice = 'Efectos: set_effect no disponible en el daemon.');
      }
    }
  }

  Widget _effectList(BuildContext context) {
    final theme = Theme.of(context);
    return SizedBox(
      width: 200,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text('Efectos', style: theme.textTheme.titleMedium),
          const SizedBox(height: 8),
          Expanded(
            child: ListView(
              children: [
                for (final effect in EffectsPage.availableEffects)
                  Semantics(
                    label: 'effect-$effect',
                    button: true,
                    child: ListTile(
                      key: Key('effect-$effect'),
                      dense: true,
                      title: Text(EffectsPage.labelOf(effect)),
                      onTap: () => setState(() => _selected[1] = effect),
                    ),
                  ),
              ],
            ),
          ),
        ],
      ),
    );
  }

  Widget _unitCard(BuildContext context, int unit) {
    final theme = Theme.of(context);
    final colors = Theme.of(context).colorScheme;
    final value = _selected[unit] ?? EffectsPage.availableEffects.first;
    final on = _enabled.contains(unit);

    return Card(
      key: Key('fx-$unit'),
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Row(
              children: [
                Semantics(
                  label: 'fx-$unit',
                  container: true,
                  child: ExcludeSemantics(
                    child: Icon(Icons.tune, color: colors.primary),
                  ),
                ),
                const SizedBox(width: 8),
                Text('FX $unit', style: theme.textTheme.titleLarge),
                const Spacer(),
                Semantics(
                  label: 'fx-$unit-toggle',
                  button: true,
                  child: FilledButton.tonalIcon(
                    key: Key('fx-$unit-toggle'),
                    onPressed: () => unawaited(_setEffect(unit, !on)),
                    icon: Icon(on ? Icons.power : Icons.power_off),
                    label: Text(on ? 'ON' : 'OFF'),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 12),
            DropdownButton<String>(
              key: Key('fx-$unit-select'),
              value: value,
              isExpanded: true,
              items: [
                for (final effect in EffectsPage.availableEffects)
                  DropdownMenuItem<String>(
                    value: effect,
                    child: Text(EffectsPage.labelOf(effect)),
                  ),
              ],
              onChanged: (next) {
                if (next != null) setState(() => _selected[unit] = next);
              },
            ),
            const SizedBox(height: 8),
            Slider(
              key: Key('fx-$unit-mix'),
              value: on ? 0.6 : 0.0,
              onChanged: (value) {
                if (!on && value > 0) unawaited(_setEffect(unit, true));
              },
            ),
          ],
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;

    return Padding(
      padding: const EdgeInsets.all(16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Expanded(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                _effectList(context),
                const SizedBox(width: 16),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      for (final unit in EffectsPage.units) ...[
                        if (unit > 1) const SizedBox(height: 12),
                        _unitCard(context, unit),
                      ],
                    ],
                  ),
                ),
              ],
            ),
          ),
          if (_notice != null) ...[
            const SizedBox(height: 12),
            Text(
              _notice!,
              key: const Key('effects-notice'),
              style: TextStyle(color: colors.secondary),
            ),
          ],
        ],
      ),
    );
  }
}
