import 'dart:async';

import 'package:flutter/material.dart';

import '../../services/bridge.dart';

/// Pestañas de la barra superior, en el mismo orden que Mixxx.
const List<String> kMixxxTabs = <String>[
  'BIG LIBRARY',
  'WAVEFORMS',
  '4 DECKS',
  'MIXER',
  'EFFECTS',
  'SAMPLES',
  'MIC/AUX',
];

/// Páginas funcionales preexistentes, accesibles desde SETTINGS.
const List<String> kMixxxMenuPages = <String>[
  'Mesa',
  'Ajustes',
  'IA',
  'MCP',
  'YT Music',
  'Biblioteca',
  'Proyectos',
];

/// Barra superior tipo Mixxx: pestañas, reloj, carga de CPU, REC, ON AIR,
/// SETTINGS y logotipo. Todos los colores vienen del [ColorScheme] del tema.
class MixxxTopBar extends StatefulWidget {
  const MixxxTopBar({
    super.key,
    required this.bridge,
    required this.activeTab,
    required this.onTabSelected,
    required this.onMenuSelected,
  });

  final BridgeLike bridge;
  final String activeTab;
  final ValueChanged<String> onTabSelected;
  final ValueChanged<String> onMenuSelected;

  @override
  State<MixxxTopBar> createState() => _MixxxTopBarState();
}

class _MixxxTopBarState extends State<MixxxTopBar> {
  Timer? _clockTimer;
  DateTime _now = DateTime.now();
  bool _recording = false;

  @override
  void initState() {
    super.initState();
    _clockTimer = Timer.periodic(
      const Duration(seconds: 1),
      (_) {
        if (mounted) setState(() => _now = DateTime.now());
      },
    );
  }

  @override
  void dispose() {
    _clockTimer?.cancel();
    super.dispose();
  }

  String get _clockLabel {
    final hour24 = _now.hour;
    final hour = hour24 % 12 == 0 ? 12 : hour24 % 12;
    final minute = _now.minute.toString().padLeft(2, '0');
    return '$hour:$minute ${hour24 >= 12 ? 'PM' : 'AM'}';
  }

  Future<void> _toggleRecord() async {
    final next = !_recording;
    if (!mounted) return;
    setState(() => _recording = next);
    try {
      // El daemon puede aún no exponer grabación: el control sigue siendo
      // coherente en local y el fallo no rompe la mesa.
      await widget.bridge.send(next ? 'record_start' : 'record_stop');
    } catch (_) {
      if (mounted) setState(() => _recording = false);
    }
  }

  Widget _tabs() {
    final colors = Theme.of(context).colorScheme;
    return SingleChildScrollView(
      scrollDirection: Axis.horizontal,
      child: Row(
        children: [
          for (final tab in kMixxxTabs)
            Semantics(
              label: 'tab-$tab',
              button: true,
              selected: widget.activeTab == tab,
              child: Padding(
                padding: const EdgeInsets.symmetric(horizontal: 2),
                child: InkWell(
                  key: Key('tab-$tab'),
                  onTap: () => widget.onTabSelected(tab),
                  child: ExcludeSemantics(
                    child: Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 10,
                        vertical: 8,
                      ),
                      decoration: BoxDecoration(
                        color: widget.activeTab == tab
                            ? colors.primaryContainer
                            : colors.surfaceContainerHighest,
                      ),
                      child: Text(
                        tab,
                        style: Theme.of(context).textTheme.labelLarge?.copyWith(
                              color: widget.activeTab == tab
                                  ? colors.onPrimaryContainer
                                  : colors.onSurfaceVariant,
                            ),
                      ),
                    ),
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final theme = Theme.of(context);

    return Material(
      color: colors.surfaceContainerLow,
      child: SizedBox(
        height: 52,
        child: Row(
          children: [
            Expanded(child: _tabs()),
            const SizedBox(width: 8),
            Semantics(
              label: 'mixxx-clock',
              container: true,
              child: ExcludeSemantics(
                child: Text(
                  _clockLabel,
                  key: const Key('mixxx-clock'),
                  style: theme.textTheme.labelMedium,
                ),
              ),
            ),
            const SizedBox(width: 8),
            Semantics(
              label: 'mixxx-cpu',
              container: true,
              child: ExcludeSemantics(
                child: Row(
                  children: [
                    Icon(Icons.memory_outlined,
                        size: 16, color: colors.onSurfaceVariant),
                    const SizedBox(width: 2),
                    Text('CPU 0%', style: theme.textTheme.labelSmall),
                  ],
                ),
              ),
            ),
            const SizedBox(width: 8),
            Semantics(
              label: 'record-toggle',
              button: true,
              child: IconButton(
                key: const Key('record-toggle'),
                tooltip: 'REC',
                onPressed: () => unawaited(_toggleRecord()),
                icon: Icon(
                  _recording ? Icons.stop_circle : Icons.circle,
                  color: _recording ? colors.error : colors.onSurfaceVariant,
                ),
              ),
            ),
            Semantics(
              label: 'on-air',
              container: true,
              child: ExcludeSemantics(
                child: Row(
                  children: [
                    Icon(Icons.broadcast_on_personal,
                        size: 16, color: colors.primary),
                    const SizedBox(width: 2),
                    Text('ON AIR', style: theme.textTheme.labelSmall),
                  ],
                ),
              ),
            ),
            const SizedBox(width: 4),
            Semantics(
              label: 'settings-menu',
              button: true,
              container: true,
              child: ExcludeSemantics(
                child: PopupMenuButton<String>(
                  key: const Key('settings-menu'),
                  tooltip: 'SETTINGS',
                  onSelected: widget.onMenuSelected,
                  itemBuilder: (context) => [
                    for (final page in kMixxxMenuPages)
                      PopupMenuItem<String>(value: page, child: Text(page)),
                  ],
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Icon(Icons.settings_outlined,
                          size: 16, color: colors.onSurfaceVariant),
                      const SizedBox(width: 2),
                      Text('SETTINGS', style: theme.textTheme.labelSmall),
                    ],
                  ),
                ),
              ),
            ),
            const SizedBox(width: 8),
            Semantics(
              label: 'juicy-logo',
              container: true,
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Icon(Icons.local_fire_department, color: colors.primary),
                  const SizedBox(width: 4),
                  Text('juicy-spicy', style: theme.textTheme.labelMedium),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}
