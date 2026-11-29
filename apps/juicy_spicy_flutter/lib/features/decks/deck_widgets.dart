import 'dart:math' as math;

import 'package:flutter/material.dart';

/// Ids de los dos decks de la mesa. El snapshot del daemon puede traer más;
/// la UI renderiza todos los que vengan y garantiza estos dos como mínimo.
const List<int> kMixerDeckIds = <int>[1, 2];

/// Beats disponibles en los botones de loop, como en Mixxx.
const List<int> kLoopBeats = <int>[1, 2, 4, 8];

/// Fila de la biblioteca local del proyecto / playlist importada.
@immutable
class LibraryTrack {
  const LibraryTrack({
    required this.title,
    required this.artist,
    required this.bpm,
    this.album = '',
    this.duration = '--:--',
  });

  final String title;
  final String artist;
  final double bpm;

  /// Metadatos opcionales para la tabla estilo Mixxx.
  final String album;
  final String duration;
}

/// Forma de onda determinista. El color y el contraste vienen del
/// [ColorScheme] del tema; no se definen colores ni radios literales.
class Waveform extends StatelessWidget {
  const Waveform({
    super.key,
    required this.id,
    required this.label,
    required this.progress,
    this.height = 80,
  });

  final int id;
  final String label;
  final double progress;

  /// Altura de la franja. Las vistas WAVEFORMS usan una franja más amplia.
  final double height;

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final seed = label.codeUnits.fold<int>(0, (sum, code) => sum + code) + id;

    return Semantics(
      label: 'deck-$id-waveform',
      container: true,
      child: ExcludeSemantics(
        child: CustomPaint(
          key: Key('deck-$id-waveform'),
          painter: _WaveformPainter(
            colors: colors,
            seed: seed,
            progress: progress.clamp(0.0, 1.0),
          ),
          child: SizedBox(width: double.infinity, height: height),
        ),
      ),
    );
  }
}

class _WaveformPainter extends CustomPainter {
  const _WaveformPainter({
    required this.colors,
    required this.seed,
    required this.progress,
  });

  final ColorScheme colors;
  final int seed;
  final double progress;

  static double _amplitude(int index, int seed) {
    final value = math.sin((index + seed) * 12.9898) * 43758.5453;
    return 0.18 + (value - value.floor()) * 0.82;
  }

  @override
  void paint(Canvas canvas, Size size) {
    final count = math.max(8, (size.width / 6).floor());
    final step = size.width / count;
    final bounds = Rect.fromLTWH(0, 0, size.width, size.height);
    final played = Paint()
      ..shader = LinearGradient(
        begin: Alignment.bottomCenter,
        end: Alignment.topCenter,
        colors: <Color>[colors.primary, colors.tertiary],
      ).createShader(bounds);
    final pending = Paint()..color = colors.primaryContainer;

    for (var index = 0; index < count; index++) {
      final height = _amplitude(index, seed) * size.height;
      final rect = Rect.fromLTWH(
        index * step,
        (size.height - height) / 2,
        math.max(1.0, step - 1.0),
        height,
      );
      canvas.drawRect(rect, index / count < progress ? played : pending);
    }

    final playheadX = size.width * progress;
    canvas.drawLine(
      Offset(playheadX, 0),
      Offset(playheadX, size.height),
      Paint()
        ..color = colors.tertiary
        ..strokeWidth = 2,
    );
  }

  @override
  bool shouldRepaint(covariant _WaveformPainter oldDelegate) =>
      oldDelegate.colors != colors ||
      oldDelegate.seed != seed ||
      oldDelegate.progress != progress;
}

/// Jog wheel circular. Un toque reproduce/pausa el deck, igual que en Mixxx.
class JogWheel extends StatelessWidget {
  const JogWheel({
    super.key,
    required this.id,
    required this.playing,
    required this.onTap,
  });

  final int id;
  final bool playing;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;

    return Semantics(
      label: 'deck-$id-jog',
      button: true,
      child: GestureDetector(
        onTap: onTap,
        child: KeyedSubtree(
          key: Key('deck-$id-jog'),
          child: SizedBox.square(
            dimension: 96,
            child: CustomPaint(
              painter: _JogPainter(colors: colors, playing: playing),
            ),
          ),
        ),
      ),
    );
  }
}

class _JogPainter extends CustomPainter {
  const _JogPainter({required this.colors, required this.playing});

  final ColorScheme colors;
  final bool playing;

  @override
  void paint(Canvas canvas, Size size) {
    final center = Offset(size.width / 2, size.height / 2);
    final radius = math.min(size.width, size.height) / 2;

    canvas.drawCircle(
      center,
      radius,
      Paint()..color = colors.surfaceContainerHighest,
    );
    canvas.drawCircle(
      center,
      radius * 0.94,
      Paint()
        ..color = colors.outline
        ..style = PaintingStyle.stroke
        ..strokeWidth = 2,
    );
    canvas.drawCircle(
      center,
      radius * 0.66,
      Paint()
        ..color = colors.onSurfaceVariant
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1,
    );
    canvas.drawArc(
      Rect.fromCircle(center: center, radius: radius * 0.78),
      -math.pi / 2,
      playing ? math.pi * 1.5 : math.pi / 4,
      false,
      Paint()
        ..color = colors.primary
        ..style = PaintingStyle.stroke
        ..strokeWidth = math.max(2.0, radius / 12),
    );
    canvas.drawCircle(center, radius * 0.12, Paint()..color = colors.primary);
  }

  @override
  bool shouldRepaint(covariant _JogPainter oldDelegate) =>
      oldDelegate.colors != colors || oldDelegate.playing != playing;
}

/// VU meter simple: segmentos encendidos según el nivel del canal.
class VuMeter extends StatelessWidget {
  const VuMeter({
    super.key,
    required this.id,
    required this.level,
    this.semanticLabel,
  });

  final int id;
  final double level;

  /// Los canales del mezclador usan su propia etiqueta para no duplicar la
  /// etiqueta del VU del deck en el árbol semántico.
  final String? semanticLabel;

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final label = semanticLabel ?? 'deck-$id-vu';
    return Semantics(
      label: label,
      container: true,
      child: ExcludeSemantics(
        child: CustomPaint(
          key: Key(label),
          painter: _VuPainter(colors: colors, level: level.clamp(0.0, 1.0)),
          child: const SizedBox(width: double.infinity, height: 12),
        ),
      ),
    );
  }
}

class _VuPainter extends CustomPainter {
  const _VuPainter({required this.colors, required this.level});

  final ColorScheme colors;
  final double level;

  @override
  void paint(Canvas canvas, Size size) {
    const segments = 10;
    final step = size.width / segments;
    final lit = (level * segments).round();

    for (var index = 0; index < segments; index++) {
      final color = index >= lit
          ? colors.surfaceContainerHighest
          : (index >= segments - 3 ? colors.tertiary : colors.primary);
      canvas.drawRect(
        Rect.fromLTWH(index * step + 1, 0, math.max(1.0, step - 2), size.height),
        Paint()..color = color,
      );
    }
  }

  @override
  bool shouldRepaint(covariant _VuPainter oldDelegate) =>
      oldDelegate.colors != colors || oldDelegate.level != level;
}

/// Un deck completo de la mesa: título, waveform amplio, jog, transporte,
/// 8 hotcues, loops, tempo y VU. Conserva las etiquetas semánticas previas.
class DeckPanel extends StatelessWidget {
  const DeckPanel({
    super.key,
    required this.id,
    required this.trackLabel,
    required this.bpm,
    required this.playing,
    required this.onPlay,
    required this.onCue,
    required this.onSync,
    required this.onRateChanged,
    required this.onRateChangeEnd,
    this.onHotcue,
    this.onLoop,
    this.onReloop,
    this.onRatePercent,
    this.waveformHeight = 80,
  });

  final int id;
  final String trackLabel;
  final double bpm;
  final bool playing;
  final VoidCallback onPlay;
  final VoidCallback onCue;
  final VoidCallback onSync;
  final ValueChanged<double> onRateChanged;
  final ValueChanged<double> onRateChangeEnd;

  /// Controles nuevos. Opcionales para no romper construcciones previas.
  final ValueChanged<int>? onHotcue;
  final ValueChanged<int>? onLoop;
  final VoidCallback? onReloop;
  final ValueChanged<double>? onRatePercent;
  final double waveformHeight;

  /// 128 BPM es el centro de la escala de rate (-8 / +8 %).
  static const double referenceBpm = 128.0;

  double get _ratePercent =>
      ((bpm / referenceBpm - 1.0) * 100).clamp(-8.0, 8.0).toDouble();

  Widget _hotcues(BuildContext context) {
    final theme = Theme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text('HOTCUES', style: theme.textTheme.labelSmall),
        const SizedBox(height: 4),
        Wrap(
          spacing: 4,
          runSpacing: 4,
          children: [
            for (var n = 1; n <= 8; n++)
              Semantics(
                label: 'hotcue-$id-$n',
                button: true,
                child: SizedBox(
                  width: 36,
                  height: 32,
                  child: OutlinedButton(
                    key: Key('hotcue-$id-$n'),
                    onPressed: () => onHotcue?.call(n),
                    style: OutlinedButton.styleFrom(padding: EdgeInsets.zero),
                    child: Text('$n', style: theme.textTheme.labelSmall),
                  ),
                ),
              ),
          ],
        ),
      ],
    );
  }

  Widget _loops(BuildContext context) {
    final theme = Theme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Semantics(
          label: 'loop-$id',
          container: true,
          child: ExcludeSemantics(
            child: Text('LOOP', style: theme.textTheme.labelSmall),
          ),
        ),
        const SizedBox(height: 4),
          Wrap(
            spacing: 4,
            runSpacing: 4,
            children: [
              for (final beats in kLoopBeats)
                Semantics(
                  label: 'loop-$id-$beats',
                  button: true,
                  child: OutlinedButton(
                    key: Key('loop-$id-$beats'),
                    onPressed: () => onLoop?.call(beats),
                    child: Text('$beats'),
                  ),
                ),
              Semantics(
                label: 'reloop-$id',
                button: true,
                child: OutlinedButton.icon(
                  key: Key('reloop-$id'),
                  onPressed: onReloop,
                  icon: const Icon(Icons.replay),
                  label: const Text('RELOOP'),
                ),
              ),
            ],
          ),
        ],
      );
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);

    return Card(
      clipBehavior: Clip.antiAlias,
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Row(
              children: [
                Icon(Icons.album_outlined, color: theme.colorScheme.primary),
                const SizedBox(width: 8),
                Expanded(
                  child: Text('Deck $id', style: theme.textTheme.headlineSmall),
                ),
                Semantics(
                  label: 'deck-$id-time',
                  container: true,
                  child: Text('0:00', key: Key('deck-$id-time')),
                ),
                if (playing)
                  Icon(Icons.play_circle_fill, color: theme.colorScheme.primary),
              ],
            ),
            const SizedBox(height: 8),
            Text(
              trackLabel,
              key: Key('track-$id'),
              style: theme.textTheme.bodyMedium,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
            ),
            const SizedBox(height: 8),
            Waveform(
              id: id,
              label: trackLabel,
              progress: playing ? 0.42 : 0.0,
              height: waveformHeight,
            ),
            const SizedBox(height: 12),
            Row(
              crossAxisAlignment: CrossAxisAlignment.center,
              children: [
                JogWheel(id: id, playing: playing, onTap: onPlay),
                const SizedBox(width: 12),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      VuMeter(
                        id: id,
                        level: playing
                            ? (bpm / 200).clamp(0.2, 1.0)
                            : 0.0,
                      ),
                      const SizedBox(height: 8),
                      KeyedSubtree(
                        key: Key('bpm-$id'),
                        child: Semantics(
                          label: 'deck-$id-bpm',
                          container: true,
                          child: ExcludeSemantics(
                            child: Text(
                              '${bpm.round()} BPM',
                              key: Key('deck-$id-bpm'),
                              style: theme.textTheme.titleLarge,
                            ),
                          ),
                        ),
                      ),
                      Semantics(
                        label: 'deck-$id-rate',
                        container: true,
                        child: Slider(
                          key: Key('bpm-slider-$id'),
                          value: bpm.clamp(60.0, 200.0),
                          min: 60,
                          max: 200,
                          onChanged: onRateChanged,
                          onChangeEnd: onRateChangeEnd,
                        ),
                      ),
                      Row(
                        mainAxisAlignment: MainAxisAlignment.spaceBetween,
                        children: [
                          Text('-8', style: theme.textTheme.labelSmall),
                          Text('RATE', style: theme.textTheme.labelSmall),
                          Text('+8', style: theme.textTheme.labelSmall),
                        ],
                      ),
                      Semantics(
                        label: 'deck-$id-rate-pct',
                        container: true,
                        child: Slider(
                          key: Key('rate-slider-$id'),
                          value: _ratePercent,
                          min: -8,
                          max: 8,
                          divisions: 16,
                          onChanged: (value) => onRateChanged(
                            referenceBpm * (1 + value / 100),
                          ),
                          onChangeEnd: (value) => onRatePercent?.call(value),
                        ),
                      ),
                    ],
                  ),
                ),
              ],
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: [
                KeyedSubtree(
                  key: Key('play-$id'),
                  child: Semantics(
                    label: 'deck-$id-play',
                    button: true,
                    child: FilledButton.icon(
                      key: Key('deck-$id-play'),
                      onPressed: onPlay,
                      icon: Icon(playing ? Icons.pause : Icons.play_arrow),
                      label: Text(playing ? 'PAUSE' : 'PLAY'),
                    ),
                  ),
                ),
                KeyedSubtree(
                  key: Key('cue-$id'),
                  child: Semantics(
                    label: 'deck-$id-cue',
                    button: true,
                    child: OutlinedButton.icon(
                      key: Key('deck-$id-cue'),
                      onPressed: onCue,
                      icon: const Icon(Icons.flash_on),
                      label: const Text('CUE'),
                    ),
                  ),
                ),
                KeyedSubtree(
                  key: Key('sync-$id'),
                  child: Semantics(
                    label: 'deck-$id-sync',
                    button: true,
                    child: FilledButton.tonalIcon(
                      key: Key('deck-$id-sync'),
                      onPressed: onSync,
                      icon: const Icon(Icons.sync),
                      label: const Text('SYNC'),
                    ),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 12),
            _hotcues(context),
            const SizedBox(height: 8),
            _loops(context),
          ],
        ),
      ),
    );
  }
}

/// Sección de mezcla: ganancia, EQ y fader por canal, salidas
/// MAIN/BOOTH/HEAD, selector FX y crossfader.
class MixerSection extends StatefulWidget {
  const MixerSection({
    super.key,
    required this.decks,
    required this.onCrossfader,
    required this.onChannel,
    required this.onEq,
    this.onGain,
    this.onOutput,
    this.onFxSelect,
  });

  final List<int> decks;
  final ValueChanged<double> onCrossfader;
  final void Function(int deck, double value) onChannel;
  final void Function(int deck, String band, double value) onEq;

  /// Callbacks opcionales de los controles añadidos.
  final void Function(int deck, double value)? onGain;
  final void Function(String output, bool on)? onOutput;
  final void Function(int deck, int unit)? onFxSelect;

  @override
  State<MixerSection> createState() => _MixerSectionState();
}

class _MixerSectionState extends State<MixerSection> {
  static const List<String> _bands = <String>['hi', 'mid', 'low'];
  static const List<String> _outputs = <String>['MAIN', 'BOOTH', 'HEAD'];
  static const List<int> _fxUnits = <int>[1, 2, 3, 4];

  double _crossfader = 0.5;
  final Map<int, double> _channels = <int, double>{1: 0.8, 2: 0.8};
  final Map<int, double> _gains = <int, double>{1: 0.5, 2: 0.5};
  final Map<String, double> _eq = <String, double>{};
  final Set<String> _enabledOutputs = <String>{'MAIN'};
  final Map<int, int> _fxSelection = <int, int>{1: 1, 2: 1};

  double _eqValue(int deck, String band) => _eq['$deck-$band'] ?? 0.5;

  Widget _channelStrip(int deck) {
    final theme = Theme.of(context);

    return Expanded(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text('CH $deck', style: theme.textTheme.titleSmall),
          const SizedBox(height: 4),
          Semantics(
            label: 'deck-$deck-gain',
            container: true,
            child: Slider(
              key: Key('deck-$deck-gain'),
              value: _gains[deck] ?? 0.5,
              onChanged: (value) =>
                  setState(() => _gains[deck] = value),
              onChangeEnd: (value) => widget.onGain?.call(deck, value),
            ),
          ),
          Text('GAIN', style: theme.textTheme.labelSmall),
          for (final band in _bands)
            Semantics(
              label: 'deck-$deck-eq-$band',
              container: true,
              child: Slider(
                key: Key('deck-$deck-eq-$band'),
                value: _eqValue(deck, band),
                onChanged: (value) =>
                    setState(() => _eq['$deck-$band'] = value),
                // La clave semántica conserva `hi`; el protocolo Rust espera
                // `high` (EqBand::parse acepta low|mid|high).
                onChangeEnd: (value) => widget.onEq(
                  deck,
                  band == 'hi' ? 'high' : band,
                  value,
                ),
              ),
            ),
          Semantics(
            label: 'deck-$deck-fader',
            container: true,
            child: Slider(
              key: Key('deck-$deck-fader'),
              value: _channels[deck] ?? 0.8,
              onChanged: (value) =>
                  setState(() => _channels[deck] = value),
              onChangeEnd: (value) => widget.onChannel(deck, value),
            ),
          ),
          Text('VOL', style: theme.textTheme.labelSmall),
          VuMeter(
            id: deck,
            level: _channels[deck] ?? 0.8,
            semanticLabel: 'channel-$deck-vu',
          ),
        ],
      ),
    );
  }

  Widget _outputsRow() {
    return Wrap(
      spacing: 8,
      runSpacing: 8,
      children: [
        for (final output in _outputs)
          Semantics(
            label: 'mixer-${output.toLowerCase()}',
            button: true,
            child: FilledButton.tonalIcon(
              key: Key('mixer-${output.toLowerCase()}'),
              onPressed: () {
                final on = !_enabledOutputs.contains(output);
                setState(() {
                  if (on) {
                    _enabledOutputs.add(output);
                  } else {
                    _enabledOutputs.remove(output);
                  }
                });
                widget.onOutput?.call(output, on);
              },
              icon: Icon(
                _enabledOutputs.contains(output)
                    ? Icons.volume_up
                    : Icons.volume_off,
              ),
              label: Text(output),
            ),
          ),
      ],
    );
  }

  Widget _fxSelectors() {
    return Wrap(
      spacing: 8,
      runSpacing: 8,
      children: [
        for (final deck in widget.decks)
          Semantics(
            label: 'fx-select-$deck',
            button: true,
            child: OutlinedButton(
              key: Key('fx-select-$deck'),
              onPressed: () {
                final current = _fxSelection[deck] ?? 1;
                final next = _fxUnits[
                    (_fxUnits.indexOf(current) + 1) % _fxUnits.length];
                setState(() => _fxSelection[deck] = next);
                widget.onFxSelect?.call(deck, next);
              },
              child: Text('FX ${_fxSelection[deck] ?? 1} · CH $deck'),
            ),
          ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);

    return Semantics(
      label: 'mixer-section',
      container: true,
      child: Card(
        key: const Key('mixer-section'),
        child: Padding(
          padding: const EdgeInsets.all(16),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Text('MIXER', style: theme.textTheme.titleMedium),
              const SizedBox(height: 8),
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  for (var index = 0; index < widget.decks.length; index++) ...[
                    if (index > 0) const SizedBox(width: 12),
                    _channelStrip(widget.decks[index]),
                  ],
                ],
              ),
              const Divider(),
              Text('CROSSFADER', style: theme.textTheme.labelLarge),
              Semantics(
                label: 'crossfader',
                container: true,
                child: Slider(
                  key: const Key('crossfader'),
                  value: _crossfader,
                  onChanged: (value) =>
                      setState(() => _crossfader = value),
                  onChangeEnd: widget.onCrossfader,
                ),
              ),
              const Divider(),
              _outputsRow(),
              const SizedBox(height: 8),
              _fxSelectors(),
            ],
          ),
        ),
      ),
    );
  }
}

/// Biblioteca inferior estilo Mixxx: barra de búsqueda, árbol lateral y
/// tabla de pistas seleccionable con Título, Artista, Álbum, BPM y Duración.
class LibraryPanel extends StatefulWidget {
  const LibraryPanel({
    super.key,
    required this.tracks,
    this.title = 'Biblioteca',
    this.onSearchChanged,
    this.onTrackSelected,
  });

  final List<LibraryTrack> tracks;
  final String title;
  final ValueChanged<String>? onSearchChanged;
  final ValueChanged<int>? onTrackSelected;

  static const List<String> treeItems = <String>[
    'Tracks',
    'Auto DJ',
    'Playlists',
    'Crates',
    'Computer',
    'Recordings',
    'History',
    'Analyze',
    'Rhythmbox',
    'iTunes',
    'Rekordbox',
    'Serato',
  ];

  @override
  State<LibraryPanel> createState() => _LibraryPanelState();
}

class _LibraryPanelState extends State<LibraryPanel> {
  final TextEditingController _search = TextEditingController();
  String? _selectedTree;
  int? _selectedRow;

  @override
  void dispose() {
    _search.dispose();
    super.dispose();
  }

  List<LibraryTrack> get _visibleTracks {
    final query = _search.text.trim().toLowerCase();
    if (query.isEmpty) return widget.tracks;
    return widget.tracks
        .where((track) =>
            track.title.toLowerCase().contains(query) ||
            track.artist.toLowerCase().contains(query) ||
            track.album.toLowerCase().contains(query))
        .toList(growable: false);
  }

  Widget _tree(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    return SizedBox(
      height: 240,
      child: ListView(
        children: [
          for (final item in LibraryPanel.treeItems)
            Semantics(
              label: 'library-tree-$item',
              button: true,
              child: ListTile(
                key: Key('library-tree-$item'),
                dense: true,
                selected: _selectedTree == item,
                selectedTileColor: colors.primaryContainer,
                leading: const Icon(Icons.chevron_right),
                title: Text(item),
                onTap: () => setState(() => _selectedTree = item),
              ),
            ),
        ],
      ),
    );
  }

  Widget _searchField() {
    return Semantics(
      label: 'library-search',
      textField: true,
      container: true,
      // El texto visible del TextField se excluye para que la etiqueta
      // semántica requerida no se mezcle con «Search...».
      child: ExcludeSemantics(
        child: TextField(
          key: const Key('library-search'),
          controller: _search,
          onChanged: (value) {
            setState(() {});
            widget.onSearchChanged?.call(value);
          },
          decoration: const InputDecoration(
            labelText: 'Search...',
            border: OutlineInputBorder(),
            prefixIcon: Icon(Icons.search),
          ),
        ),
      ),
    );
  }

  Widget _table(BuildContext context) {
    final theme = Theme.of(context);
    final tracks = _visibleTracks;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        ExcludeSemantics(
          child: Row(
            children: [
              Expanded(
                  flex: 4,
                  child: Text('Título', style: theme.textTheme.labelLarge)),
              Expanded(
                  flex: 3,
                  child: Text('Artista', style: theme.textTheme.labelLarge)),
              Expanded(
                  flex: 3,
                  child: Text('Álbum', style: theme.textTheme.labelLarge)),
              Expanded(
                  flex: 1,
                  child: Text('BPM', style: theme.textTheme.labelLarge)),
              Expanded(
                  flex: 2,
                  child: Text('Duración', style: theme.textTheme.labelLarge)),
            ],
          ),
        ),
        const Divider(),
        SizedBox(
          height: 240,
          child: ListView.builder(
            itemCount: tracks.length,
            itemBuilder: (context, index) {
              final track = tracks[index];
              final row = Row(
                children: [
                  Expanded(flex: 4, child: Text(track.title)),
                  Expanded(flex: 3, child: Text(track.artist)),
                  Expanded(flex: 3, child: Text(track.album)),
                  Expanded(flex: 1, child: Text(track.bpm.round().toString())),
                  Expanded(flex: 2, child: Text(track.duration)),
                ],
              );
              return Semantics(
                label: 'library-track-${index + 1}',
                container: true,
                child: KeyedSubtree(
                  key: Key('library-track-${index + 1}'),
                  child: InkWell(
                    onTap: () {
                      setState(() => _selectedRow = index);
                      widget.onTrackSelected?.call(index);
                    },
                    child: Container(
                      color: _selectedRow == index
                          ? Theme.of(context).colorScheme.primaryContainer
                          : null,
                      child: row,
                    ),
                  ),
                ),
              );
            },
          ),
        ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);

    return LayoutBuilder(
      builder: (context, constraints) {
        final narrow = constraints.maxWidth < 640;
        final searchAndTable = Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            _searchField(),
            const SizedBox(height: 8),
            _table(context),
          ],
        );

        return Semantics(
          label: 'library-panel',
          container: true,
          child: Card(
            key: const Key('library-panel'),
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                mainAxisSize: MainAxisSize.min,
                children: [
                  Text(widget.title, style: theme.textTheme.titleMedium),
                  const SizedBox(height: 8),
                  if (narrow) ...[
                    SizedBox(height: 160, child: _tree(context)),
                    const SizedBox(height: 8),
                    searchAndTable,
                  ] else
                    Row(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        SizedBox(width: 180, child: _tree(context)),
                        const SizedBox(width: 12),
                        Expanded(child: searchAndTable),
                      ],
                    ),
                ],
              ),
            ),
          ),
        );
      },
    );
  }
}
