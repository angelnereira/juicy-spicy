import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart' show listEquals;
import 'package:flutter/material.dart';

import '../../services/bridge.dart';
import '../../ui_tokens.dart';
import 'analog_knob.dart';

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
    this.year,
    this.key,
    this.dateAdded = '',
    this.releaseDate = '',
    this.rating = 0,
    this.path,
    this.lyrics = '',
    this.tags = '',
  });

  final String title;
  final String artist;
  final double bpm;

  /// Metadatos opcionales para la tabla estilo Mixxx.
  final String album;
  final String duration;
  final int? year;
  final String? key;
  final String dateAdded;
  final String releaseDate;
  final int rating;

  /// Ruta local que envía `library_load` / `db_track_update`.
  final String? path;

  /// Letra de la canción y etiquetas/metadatos libres publicados por `db_query`.
  final String lyrics;
  final String tags;

  /// Texto buscable completo: metadatos, etiquetas, letra y ruta.
  String get searchBlob => <String>[
    title,
    artist,
    album,
    key ?? '',
    duration,
    year?.toString() ?? '',
    dateAdded,
    releaseDate,
    rating.toString(),
    lyrics,
    tags,
    path ?? '',
  ].join(' ').toLowerCase();

  /// `db_query` publica `duration_secs`; la tabla muestra `m:ss`.
  static String formatSeconds(Object? value) {
    final seconds = switch (value) {
      num number => number.toDouble(),
      String text => double.tryParse(text),
      _ => null,
    };
    if (seconds == null) return '--:--';
    final total = seconds.round();
    return '${total ~/ 60}:${(total % 60).toString().padLeft(2, '0')}';
  }

  /// Convierte una fila de `db_query` (o de `library_scan`) sin asumir tipos.
  static LibraryTrack? fromJson(Object? value) {
    if (value is! Map) return null;
    final map = Map<String, dynamic>.from(value);
    final title = (map['title'] ?? map['name'] ?? 'Pista sin título')
        .toString();
    final artist = (map['artist'] ?? map['album_artist'] ?? 'Desconocido')
        .toString();
    final rawBpm = map['bpm'] ?? map['estimated_bpm'] ?? 0;
    final bpm = switch (rawBpm) {
      num number => number.toDouble(),
      String text => double.tryParse(text) ?? 0.0,
      _ => 0.0,
    };
    final rawYear = map['year'];
    final year = switch (rawYear) {
      num number => number.toInt(),
      String text => int.tryParse(text),
      _ => null,
    };
    final rawRating = map['rating'];
    final rating = switch (rawRating) {
      num number => number.round(),
      String text => int.tryParse(text) ?? 0,
      _ => 0,
    };
    // Cualquier etiqueta/metadato adicional entra en la búsqueda; la letra
    // viaja en `lyrics` / `lyric` / `comments`.
    final rawTags =
        map['tags'] ??
        map['genre'] ??
        map['label'] ??
        map['comment'] ??
        map['extra_json'] ??
        '';
    final tags = rawTags is List ? rawTags.join(' ') : rawTags.toString();
    final lyrics =
        (map['lyrics'] ?? map['lyric'] ?? map['comments'] ?? '').toString();
    return LibraryTrack(
      title: title,
      artist: artist,
      bpm: bpm,
      album: (map['album'] ?? '').toString(),
      duration:
          (map['duration'] ??
                  map['time'] ??
                  formatSeconds(map['duration_secs']))
              .toString(),
      year: year,
      key: map['key']?.toString(),
      dateAdded: (map['date_added'] ?? '').toString(),
      releaseDate: (map['release_date'] ?? map['release'] ?? '').toString(),
      rating: rating,
      path: map['path']?.toString(),
      lyrics: lyrics,
      tags: tags,
    );
  }
}

/// Columna de la tabla de biblioteca. `id` es la clave de ordenación y la
/// etiqueta semántica `library-col-<id>`.
@immutable
class LibraryColumn {
  const LibraryColumn(this.id, this.label, this.flex);

  final String id;
  final String label;
  final int flex;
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
    this.peaks,
  });

  final int id;
  final String label;
  final double progress;

  /// Altura de la franja. Las vistas WAVEFORMS usan una franja más amplia.
  final double height;

  /// Picos del análisis real (`get_analysis`), normalizados en 0..1. Con menos
  /// de 8 valores se conserva el fallback sintético derivado de [label]/[id].
  final List<double>? peaks;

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
            peaks: peaks,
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
    this.peaks,
  });

  final ColorScheme colors;
  final int seed;
  final double progress;
  final List<double>? peaks;

  /// Fallback determinista: sin análisis usable se dibuja igual que siempre.
  static double _amplitude(int index, int seed) {
    final value = math.sin((index + seed) * 12.9898) * 43758.5453;
    return 0.18 + (value - value.floor()) * 0.82;
  }

  /// Muestrea los picos reales en el número de barras que quepan en la franja,
  /// interpolando para que 64 picos no se pierdan en pantallas estrechas.
  double _peakAt(int index, int count) {
    final values = peaks!;
    if (values.length == 1 || count <= 1) {
      return values.first.clamp(0.0, 1.0).toDouble();
    }
    final position = index * (values.length - 1) / (count - 1);
    final lower = position.floor().clamp(0, values.length - 1);
    final upper = (lower + 1).clamp(0, values.length - 1);
    final fraction = position - lower;
    final from = values[lower].clamp(0.0, 1.0).toDouble();
    final to = values[upper].clamp(0.0, 1.0).toDouble();
    return from + (to - from) * fraction;
  }

  double _amplitudeAt(int index, int count) =>
      peaks != null && peaks!.length >= 8
          ? _peakAt(index, count)
          : _amplitude(index, seed);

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
      final height = _amplitudeAt(index, count) * size.height;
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
      oldDelegate.progress != progress ||
      !listEquals(oldDelegate.peaks, peaks);
}

/// Jog wheel circular. Un toque reproduce/pausa el deck, igual que en Mixxx.
class JogWheel extends StatelessWidget {
  const JogWheel({
    super.key,
    required this.id,
    required this.playing,
    required this.onTap,
    this.dimension = 96,
  });

  final int id;
  final bool playing;
  final VoidCallback onTap;

  /// En la mesa compacta de PC el jog baja a 56-60 lógicos.
  final double dimension;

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
            dimension: dimension,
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
        child: TweenAnimationBuilder<double>(
          tween: Tween<double>(
            begin: level.clamp(0.0, 1.0),
            end: level.clamp(0.0, 1.0),
          ),
          duration: JuicyMotion.of(context),
          curve: JuicyMotion.curve,
          builder: (context, animated, child) => CustomPaint(
            key: Key(label),
            painter: _VuPainter(colors: colors, level: animated),
            child: child,
          ),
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

    // Fondo local derivado del tema: textura sutil bajo los segmentos.
    canvas.drawRect(
      Offset.zero & size,
      Paint()..color = colors.onSurface.withValues(alpha: 0.06),
    );

    for (var index = 0; index < segments; index++) {
      final color = index >= lit
          ? colors.surfaceContainerHighest
          : (index >= segments - 3 ? colors.tertiary : colors.primary);
      canvas.drawRect(
        Rect.fromLTWH(
          index * step + 1,
          0,
          math.max(1.0, step - 2),
          size.height,
        ),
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
    this.compact = false,
    this.peaks,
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

  /// Versión condensada para la mesa de PC (todo cabe sin scroll externo).
  final bool compact;

  /// Picos reales del análisis de la pista; `null` conserva el fallback
  /// sintético de la forma de onda.
  final List<double>? peaks;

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
  Widget build(BuildContext context) =>
      compact ? _buildCompact(context) : _buildFull(context);

  /// Versión compacta: waveform corto, jog pequeño, transporte y bancos en
  /// una sola fila. Conserva todas las etiquetas semánticas críticas.
  Widget _buildCompact(BuildContext context) {
    final theme = Theme.of(context);
    final colors = theme.colorScheme;
    final buttonStyle = OutlinedButton.styleFrom(
      padding: EdgeInsets.zero,
      minimumSize: const Size(28, 24),
      tapTargetSize: MaterialTapTargetSize.shrinkWrap,
    );

    return Card(
      clipBehavior: Clip.antiAlias,
      child: SurfaceTexture(
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            Row(
              children: [
                Icon(Icons.album_outlined, size: 16, color: colors.primary),
                const SizedBox(width: 4),
                Text('Deck $id', style: theme.textTheme.titleSmall),
                const Spacer(),
                Semantics(
                  label: 'deck-$id-time',
                  container: true,
                  child: Text(
                    '0:00',
                    key: Key('deck-$id-time'),
                    style: theme.textTheme.labelSmall,
                  ),
                ),
                if (playing)
                  Icon(Icons.play_circle_fill, size: 16, color: colors.primary),
              ],
            ),
            Semantics(
              label: 'deck-$id-track',
              container: true,
              // Sin esto el label del Text se fusiona y el nombre exacto
              // `deck-N-track` no aparece en el árbol AT-SPI.
              explicitChildNodes: true,
              child: Text(
                trackLabel,
                key: Key('track-$id'),
                style: theme.textTheme.labelSmall,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
              ),
            ),
            Waveform(
              id: id,
              label: trackLabel,
              progress: playing ? 0.42 : 0.0,
              height: waveformHeight,
              peaks: peaks,
            ),
            Row(
              crossAxisAlignment: CrossAxisAlignment.center,
              children: [
                JogWheel(
                  id: id,
                  playing: playing,
                  onTap: onPlay,
                  dimension: 44,
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Row(
                        children: [
                          Expanded(
                            child: VuMeter(
                              id: id,
                              level: playing
                                  ? (bpm / 200).clamp(0.2, 1.0)
                                  : 0.0,
                            ),
                          ),
                          const SizedBox(width: 4),
                          KeyedSubtree(
                            key: Key('bpm-$id'),
                            child: Semantics(
                              label: 'deck-$id-bpm',
                              container: true,
                              child: ExcludeSemantics(
                                child: Text(
                                  '${bpm.round()} BPM',
                                  key: Key('deck-$id-bpm'),
                                  style: theme.textTheme.labelMedium,
                                ),
                              ),
                            ),
                          ),
                        ],
                      ),
                      Semantics(
                        label: 'deck-$id-rate',
                        container: true,
                        child: SizedBox(
                          height: 18,
                          child: Slider(
                            key: Key('bpm-slider-$id'),
                            value: bpm.clamp(60.0, 200.0),
                            min: 60,
                            max: 200,
                            onChanged: onRateChanged,
                            onChangeEnd: onRateChangeEnd,
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
              ],
            ),
            Row(
              children: [
                KeyedSubtree(
                  key: Key('play-$id'),
                  child: Semantics(
                    label: 'deck-$id-play',
                    button: true,
                    // El nodo etiquetado puede recibir do_action() desde AT-SPI;
                    // sin onTap, Flutter expone la etiqueta pero ninguna acción.
                    onTap: onPlay,
                    child: PressFeedback(
                      child: FilledButton.icon(
                        key: Key('deck-$id-play'),
                        onPressed: onPlay,
                        icon: Icon(
                          playing ? Icons.pause : Icons.play_arrow,
                          size: 16,
                        ),
                        label: Text(
                          playing ? 'PAUSE' : 'PLAY',
                          style: theme.textTheme.labelSmall,
                        ),
                        style: FilledButton.styleFrom(
                          padding: EdgeInsets.zero,
                          minimumSize: const Size(64, 24),
                          tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                        ),
                      ),
                    ),
                  ),
                ),
                const SizedBox(width: 4),
                Semantics(
                  label: 'deck-$id-cue',
                  button: true,
                  child: PressFeedback(
                    child: OutlinedButton.icon(
                      key: Key('deck-$id-cue'),
                      onPressed: onCue,
                      icon: const Icon(Icons.flash_on, size: 14),
                      label: Text('CUE', style: theme.textTheme.labelSmall),
                      style: buttonStyle,
                    ),
                  ),
                ),
                const SizedBox(width: 4),
                Semantics(
                  label: 'deck-$id-sync',
                  button: true,
                  child: PressFeedback(
                    child: OutlinedButton.icon(
                      key: Key('deck-$id-sync'),
                      onPressed: onSync,
                      icon: const Icon(Icons.sync, size: 14),
                      label: Text('SYNC', style: theme.textTheme.labelSmall),
                      style: buttonStyle,
                    ),
                  ),
                ),
              ],
            ),
            SingleChildScrollView(
              scrollDirection: Axis.horizontal,
              child: Row(
                children: [
                  Semantics(
                    label: 'loop-$id',
                    container: true,
                    child: ExcludeSemantics(
                      child: Text('LOOPS', style: theme.textTheme.labelSmall),
                    ),
                  ),
                  const SizedBox(width: 4),
                  for (var n = 1; n <= 8; n++)
                    Semantics(
                      label: 'hotcue-$id-$n',
                      button: true,
                      child: SizedBox(
                        width: 26,
                        height: 18,
                        child: OutlinedButton(
                          key: Key('hotcue-$id-$n'),
                          onPressed: () => onHotcue?.call(n),
                          style: buttonStyle,
                          child: Text('$n', style: theme.textTheme.labelSmall),
                        ),
                      ),
                    ),
                  const SizedBox(width: 4),
                  for (final beats in kLoopBeats)
                    Semantics(
                      label: 'loop-$id-$beats',
                      button: true,
                      child: SizedBox(
                        width: 26,
                        height: 18,
                        child: OutlinedButton(
                          key: Key('loop-$id-$beats'),
                          onPressed: () => onLoop?.call(beats),
                          style: buttonStyle,
                          child: Text(
                            '$beats',
                            style: theme.textTheme.labelSmall,
                          ),
                        ),
                      ),
                    ),
                  Semantics(
                    label: 'reloop-$id',
                    button: true,
                    child: SizedBox(
                      width: 26,
                      height: 18,
                      child: OutlinedButton(
                        key: Key('reloop-$id'),
                        onPressed: onReloop,
                        style: buttonStyle,
                        child: const Icon(Icons.replay, size: 12),
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ],
        ),
        ),
      ),
    );
  }

  Widget _buildFull(BuildContext context) {
    final theme = Theme.of(context);

    return Card(
      clipBehavior: Clip.antiAlias,
      child: SurfaceTexture(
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
                  Icon(
                    Icons.play_circle_fill,
                    color: theme.colorScheme.primary,
                  ),
              ],
            ),
            const SizedBox(height: 8),
            Semantics(
              label: 'deck-$id-track',
              container: true,
              explicitChildNodes: true,
              child: Text(
                trackLabel,
                key: Key('track-$id'),
                style: theme.textTheme.bodyMedium,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
              ),
            ),
            const SizedBox(height: 8),
            Waveform(
              id: id,
              label: trackLabel,
              progress: playing ? 0.42 : 0.0,
              height: waveformHeight,
              peaks: peaks,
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
                        level: playing ? (bpm / 200).clamp(0.2, 1.0) : 0.0,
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
                          onChanged: (value) =>
                              onRateChanged(referenceBpm * (1 + value / 100)),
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
                    // El nodo etiquetado puede recibir do_action() desde AT-SPI;
                    // sin onTap, Flutter expone la etiqueta pero ninguna acción.
                    onTap: onPlay,
                    child: PressFeedback(
                      child: FilledButton.icon(
                        key: Key('deck-$id-play'),
                        onPressed: onPlay,
                        icon: Icon(playing ? Icons.pause : Icons.play_arrow),
                        label: Text(playing ? 'PAUSE' : 'PLAY'),
                        style: FilledButton.styleFrom(
                          minimumSize: const Size(
                            64,
                            JuicyMetrics.minTouchTarget,
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
                KeyedSubtree(
                  key: Key('cue-$id'),
                  child: Semantics(
                    label: 'deck-$id-cue',
                    button: true,
                    child: PressFeedback(
                      child: OutlinedButton.icon(
                        key: Key('deck-$id-cue'),
                        onPressed: onCue,
                        icon: const Icon(Icons.flash_on),
                        label: const Text('CUE'),
                      ),
                    ),
                  ),
                ),
                KeyedSubtree(
                  key: Key('sync-$id'),
                  child: Semantics(
                    label: 'deck-$id-sync',
                    button: true,
                    child: PressFeedback(
                      child: FilledButton.tonalIcon(
                        key: Key('deck-$id-sync'),
                        onPressed: onSync,
                        icon: const Icon(Icons.sync),
                        label: const Text('SYNC'),
                      ),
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
    this.onFilter,
    this.onOutput,
    this.onFxSelect,
    this.compact = false,
  });

  final List<int> decks;
  final ValueChanged<double> onCrossfader;
  final void Function(int deck, double value) onChannel;
  final void Function(int deck, String band, double value) onEq;

  /// Callbacks opcionales de los controles añadidos.
  final void Function(int deck, double value)? onGain;

  /// Cutoff de filtro del canal: `set_effect {unit, effect, on, value}`.
  final void Function(int deck, double value)? onFilter;
  final void Function(String output, bool on)? onOutput;
  final void Function(int deck, int unit)? onFxSelect;

  /// Mesa de PC: EQ, faders y crossfader en una sola fila compacta.
  final bool compact;

  @override
  State<MixerSection> createState() => _MixerSectionState();
}

class _MixerSectionState extends State<MixerSection> {
  static const List<String> _bands = <String>['hi', 'mid', 'low'];
  static const List<String> _outputs = <String>['MAIN', 'BOOTH', 'HEAD'];
  static const List<int> _fxUnits = <int>[1, 2, 3, 4];

  // Todos los controles arrancan en el centro del recorrido. El protocolo
  // recibe el valor que el usuario elige; el neutro no se envía hasta que hay
  // interacción, igual que antes.
  double _crossfader = JuicyMetrics.neutral;
  final Map<int, double> _channels = <int, double>{
    1: JuicyMetrics.neutral,
    2: JuicyMetrics.neutral,
  };
  final Map<int, double> _gains = <int, double>{
    1: JuicyMetrics.neutral,
    2: JuicyMetrics.neutral,
  };
  final Map<String, double> _eq = <String, double>{};
  final Map<int, double> _filters = <int, double>{};
  final Set<String> _enabledOutputs = <String>{'MAIN'};
  final Map<int, int> _fxSelection = <int, int>{1: 1, 2: 1};

  double _eqValue(int deck, String band) =>
      _eq['$deck-$band'] ?? JuicyMetrics.neutral;

  double _filterValue(int deck) => _filters[deck] ?? JuicyMetrics.neutral;

  /// Perilla con la etiqueta/Key nueva (`knob-N-*`) y, cuando existía, la
  /// etiqueta/Key previa (`deck-N-gain`, `deck-N-eq-hi`, ...). Así se conserva
  /// la accesibilidad anterior sin renunciar a los identificadores nuevos.
  Widget _channelKnob(
    BuildContext context, {
    required int deck,
    required String band,
    required double value,
    required double dimension,
    required ValueChanged<double> onChanged,
    required ValueChanged<double> onCommit,
    String? caption,
    String? legacyLabel,
    Key? legacyKey,
  }) {
    final label = 'knob-$deck-$band';
    Widget body = AnalogKnob(
      key: Key(label),
      semanticsLabel: label,
      value: value,
      dimension: dimension,
      onChanged: onChanged,
      onChangeEnd: onCommit,
    );
    if (legacyLabel != null) {
      body = Semantics(
        label: legacyLabel,
        container: true,
        // Sin esto el label heredado se fusiona con el del knob y ninguna de
        // las dos etiquetas coincide exactamente en el árbol semántico.
        explicitChildNodes: true,
        child: legacyKey == null ? body : KeyedSubtree(key: legacyKey, child: body),
      );
    } else if (legacyKey != null) {
      body = KeyedSubtree(key: legacyKey, child: body);
    }
    return Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        body,
        if (caption != null)
          Text(caption, style: Theme.of(context).textTheme.labelSmall),
      ],
    );
  }

  Widget _channelStrip(int deck) {
    final theme = Theme.of(context);

    return Expanded(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text('CH $deck', style: theme.textTheme.titleSmall),
          const SizedBox(height: 4),
          // Wrap evita desbordamiento en la vista 4 DECKS (canales estrechos).
          Wrap(
            spacing: 4,
            runSpacing: 4,
            alignment: WrapAlignment.spaceEvenly,
            children: [
              _channelKnob(
                context,
                deck: deck,
                band: 'gain',
                caption: 'GAIN',
                value: _gains[deck] ?? JuicyMetrics.neutral,
                dimension: 40,
                legacyLabel: 'deck-$deck-gain',
                legacyKey: Key('deck-$deck-gain'),
                onChanged: (value) => setState(() => _gains[deck] = value),
                onCommit: (value) => widget.onGain?.call(deck, value),
              ),
              for (final band in _bands)
                _channelKnob(
                  context,
                  deck: deck,
                  band: band == 'hi' ? 'high' : band,
                  caption: band.toUpperCase(),
                  value: _eqValue(deck, band),
                  dimension: 40,
                  legacyLabel: 'deck-$deck-eq-$band',
                  legacyKey: Key('deck-$deck-eq-$band'),
                  onChanged: (value) =>
                      setState(() => _eq['$deck-$band'] = value),
                  // La clave semántica conserva `hi`; el protocolo Rust espera
                  // `high` (EqBand::parse acepta low|mid|high).
                  onCommit: (value) =>
                      widget.onEq(deck, band == 'hi' ? 'high' : band, value),
                ),
              _channelKnob(
                context,
                deck: deck,
                band: 'filter',
                caption: 'FILTER',
                value: _filterValue(deck),
                dimension: 40,
                onChanged: (value) => setState(() => _filters[deck] = value),
                onCommit: (value) => widget.onFilter?.call(deck, value),
              ),
            ],
          ),
          const SizedBox(height: 4),
          Semantics(
            label: 'deck-$deck-fader',
            container: true,
            child: Slider(
              key: Key('deck-$deck-fader'),
              value: _channels[deck] ?? JuicyMetrics.neutral,
              onChanged: (value) => setState(() => _channels[deck] = value),
              onChangeEnd: (value) => widget.onChannel(deck, value),
            ),
          ),
          Text('VOL', style: theme.textTheme.labelSmall),
          VuMeter(
            id: deck,
            level: _channels[deck] ?? JuicyMetrics.neutral,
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
                final next =
                    _fxUnits[(_fxUnits.indexOf(current) + 1) % _fxUnits.length];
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
  Widget build(BuildContext context) =>
      widget.compact ? _buildCompact(context) : _buildFull(context);

  /// Una fila con los canales y el crossfader; conserva `crossfader` y las
  /// etiquetas `deck-N-eq-<band>` / `deck-N-fader`.
  Widget _buildCompact(BuildContext context) {
    final theme = Theme.of(context);
    final sliderData = SliderTheme.of(context)
        .copyWith(overlayShape: SliderComponentShape.noOverlay, trackHeight: 2);

    Widget compactSlider({
      required Key key,
      required String label,
      required double value,
      required ValueChanged<double> onChanged,
      required ValueChanged<double> onChangeEnd,
    }) {
      return Semantics(
        label: label,
        container: true,
        child: SizedBox(
          height: 20,
          child: SliderTheme(
            data: sliderData,
            child: Slider(
              key: key,
              value: value,
              onChanged: onChanged,
              onChangeEnd: onChangeEnd,
            ),
          ),
        ),
      );
    }

    return Semantics(
      label: 'mixer-section',
      container: true,
      child: Card(
        key: const Key('mixer-section'),
        clipBehavior: Clip.antiAlias,
        child: SurfaceTexture(
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            mainAxisSize: MainAxisSize.min,
            children: [
              Row(
                children: [
                  Text('MIXER', style: theme.textTheme.labelSmall),
                  const Spacer(),
                  Text('EQ · FADER · CROSS', style: theme.textTheme.labelSmall),
                ],
              ),
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  for (final deck in widget.decks) ...[
                    if (deck != widget.decks.first) const SizedBox(width: 6),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Text('CH $deck', style: theme.textTheme.labelSmall),
                          const SizedBox(height: 2),
                          Row(
                            crossAxisAlignment: CrossAxisAlignment.center,
                            children: [
                              _channelKnob(
                                context,
                                deck: deck,
                                band: 'gain',
                                caption: 'GAIN',
                                value: _gains[deck] ?? JuicyMetrics.neutral,
                                dimension: 28,
                                legacyLabel: 'deck-$deck-gain',
                                legacyKey: Key('deck-$deck-gain'),
                                onChanged: (value) =>
                                    setState(() => _gains[deck] = value),
                                onCommit: (value) =>
                                    widget.onGain?.call(deck, value),
                              ),
                              for (final band in _bands) ...[
                                const SizedBox(width: 2),
                                _channelKnob(
                                  context,
                                  deck: deck,
                                  band: band == 'hi' ? 'high' : band,
                                  caption: band.toUpperCase(),
                                  value: _eqValue(deck, band),
                                  dimension: 28,
                                  legacyLabel: 'deck-$deck-eq-$band',
                                  legacyKey: Key('deck-$deck-eq-$band'),
                                  onChanged: (value) => setState(
                                    () => _eq['$deck-$band'] = value,
                                  ),
                                  onCommit: (value) => widget.onEq(
                                    deck,
                                    band == 'hi' ? 'high' : band,
                                    value,
                                  ),
                                ),
                              ],
                              const SizedBox(width: 2),
                              _channelKnob(
                                context,
                                deck: deck,
                                band: 'filter',
                                caption: 'FILT',
                                value: _filterValue(deck),
                                dimension: 28,
                                onChanged: (value) =>
                                    setState(() => _filters[deck] = value),
                                onCommit: (value) =>
                                    widget.onFilter?.call(deck, value),
                              ),
                              const SizedBox(width: 6),
                              Expanded(
                                child: compactSlider(
                                  key: Key('deck-$deck-fader'),
                                  label: 'deck-$deck-fader',
                                  value: _channels[deck] ?? JuicyMetrics.neutral,
                                  onChanged: (value) =>
                                      setState(() => _channels[deck] = value),
                                  onChangeEnd: (value) =>
                                      widget.onChannel(deck, value),
                                ),
                              ),
                            ],
                          ),
                        ],
                      ),
                    ),
                  ],
                  const SizedBox(width: 6),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Text('CROSS', style: theme.textTheme.labelSmall),
                        compactSlider(
                          key: const Key('crossfader'),
                          label: 'crossfader',
                          value: _crossfader,
                          onChanged: (value) =>
                              setState(() => _crossfader = value),
                          onChangeEnd: widget.onCrossfader,
                        ),
                      ],
                    ),
                  ),
                ],
              ),
            ],
          ),
        ),
        ),
      ),
    );
  }

  Widget _buildFull(BuildContext context) {
    final theme = Theme.of(context);

    return Semantics(
      label: 'mixer-section',
      container: true,
      child: Card(
        key: const Key('mixer-section'),
        clipBehavior: Clip.antiAlias,
        child: SurfaceTexture(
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
                  onChanged: (value) => setState(() => _crossfader = value),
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
      ),
    );
  }
}

/// Biblioteca inferior estilo Mixxx: árbol de carpetas a la izquierda,
/// búsqueda + tabla ordenable a la derecha. Consulta `db_query` cuando el
/// bridge lo expone y degrada a la lista local con un aviso si falla.
class LibraryPanel extends StatefulWidget {
  const LibraryPanel({
    super.key,
    required this.tracks,
    this.title = 'Biblioteca',
    this.onSearchChanged,
    this.onTrackSelected,
    this.bridge,
    this.compact = false,
  });

  final List<LibraryTrack> tracks;
  final String title;
  final ValueChanged<String>? onSearchChanged;
  final ValueChanged<int>? onTrackSelected;
  final BridgeLike? bridge;

  /// Alturas reducidas para la franja inferior de la mesa de PC.
  final bool compact;

  /// Columnas de la tabla, en el orden de la referencia Mixxx LateNight.
  static const List<LibraryColumn> columns = <LibraryColumn>[
    LibraryColumn('title', 'Título', 5),
    LibraryColumn('artist', 'Artista', 4),
    LibraryColumn('year', 'Año', 2),
    LibraryColumn('bpm', 'BPM', 2),
    LibraryColumn('key', 'Key', 2),
    LibraryColumn('duration', 'Tiempo/Duración', 3),
    LibraryColumn('date_added', 'Fecha de adición', 3),
    LibraryColumn('release_date', 'Fecha/Año de lanzamiento', 4),
    LibraryColumn('album', 'Álbum', 4),
    LibraryColumn('rating', 'Rating', 2),
  ];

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

  /// Valores iniciales de los campos de importación (editables en la UI).
  static const String defaultImportPath =
      '/home/angel-nereira/Github-local-angelnereira/juicy-spicy/assets/audio';
  static const String defaultPlaylistSource =
      'https://music.youtube.com/playlist?list=PLjuicy-spicy';

  @override
  State<LibraryPanel> createState() => _LibraryPanelState();
}

class _LibraryPanelState extends State<LibraryPanel> {
  final TextEditingController _search = TextEditingController();
  final TextEditingController _folderPath = TextEditingController(
    text: LibraryPanel.defaultImportPath,
  );
  final TextEditingController _playlistSource = TextEditingController(
    text: LibraryPanel.defaultPlaylistSource,
  );

  String? _selectedTree;
  int? _selectedRow;
  String? _sortColumn;
  bool _sortAscending = true;
  String? _notice;
  List<LibraryTrack>? _remoteTracks;

  /// Carpeta que el daemon no supo filtrar y que se aplica en local.
  String? _degradedFolder;
  StreamSubscription<Map<String, dynamic>>? _dbSub;

  /// Ruta de la carpeta seleccionada en el árbol; viaja en
  /// `db_query.filters.folder_path`.
  String? get _activeFolder {
    final item = _selectedTree;
    if (item == null) return null;
    if (item == 'Tracks' || item == 'Computer') {
      final path = _folderPath.text.trim();
      return path.isEmpty ? null : path;
    }
    return '${LibraryPanel.defaultImportPath}/${item.toLowerCase().replaceAll(' ', '_')}';
  }

  bool _matchesFolder(LibraryTrack track) {
    final folder = _degradedFolder;
    if (folder == null || folder.isEmpty) return true;
    final path = track.path ?? '';
    return path.startsWith(folder) || path.contains(folder);
  }

  @override
  void initState() {
    super.initState();
    unawaited(_queryTracks());
    // El agente IA puede escribir en la BD por MCP: la tabla se recarga sola.
    final source = widget.bridge?.dbChanges;
    if (source != null) {
      _dbSub = source.listen((_) {
        if (mounted) unawaited(_queryTracks());
      });
    }
  }

  @override
  void dispose() {
    _dbSub?.cancel();
    _search.dispose();
    _folderPath.dispose();
    _playlistSource.dispose();
    super.dispose();
  }

  /// Extrae la lista de pistas de un `result` de `db_query`, o `null` si el
  /// daemon es anterior y no la publica (se conserva la biblioteca local).
  static List? _rawTrackList(Object? result) {
    Object? raw = result;
    if (result is Map) {
      raw =
          result['tracks'] ??
          result['items'] ??
          result['files'] ??
          result['results'];
    }
    return raw is List ? raw : null;
  }

  /// Convierte el `result` de `db_query` en filas.
  List<LibraryTrack> _parseResult(Object? result) {
    final raw = _rawTrackList(result);
    if (raw == null) return const <LibraryTrack>[];
    final tracks = <LibraryTrack>[];
    for (final item in raw) {
      final track = LibraryTrack.fromJson(item);
      if (track != null) tracks.add(track);
    }
    return tracks;
  }

  Future<void> _queryTracks() async {
    final bridge = widget.bridge;
    if (bridge == null) return;
    final folder = _activeFolder;
    final filters = <String, dynamic>{'search': _search.text.trim()};
    if (folder != null && folder.isNotEmpty) {
      filters['folder_path'] = folder;
    }
    // `TrackFilters` de Rust usa `order_by` / `desc`, no `sort` / `ascending`.
    final column = _sortColumn;
    if (column != null) {
      filters['order_by'] = _orderByFor(column);
      filters['desc'] = !_sortAscending;
    }

    Future<Map<String, dynamic>> request(Map<String, dynamic> values) =>
        bridge.send('db_query', <String, dynamic>{'filters': values});

    try {
      final response = await request(filters);
      if (!mounted) return;
      final raw = _rawTrackList(response['result']);
      setState(() {
        if (raw != null) _remoteTracks = _parseResult(response['result']);
        _degradedFolder = null;
        _notice = null;
      });
    } catch (_) {
      // Un daemon anterior puede rechazar `folder_path`: se reintenta sin ese
      // filtro y la carpeta se aplica en local, sin excepción ni pérdida de filas.
      if (filters.containsKey('folder_path')) {
        final fallback = <String, dynamic>{...filters}..remove('folder_path');
        try {
          final response = await request(fallback);
          if (!mounted) return;
          final raw = _rawTrackList(response['result']);
          setState(() {
            if (raw != null) _remoteTracks = _parseResult(response['result']);
            _degradedFolder = folder;
            _notice = 'Filtro de carpeta aplicado localmente.';
          });
          return;
        } catch (_) {
          // Sin db_query utilizable se conserva la biblioteca local.
        }
      }
      if (!mounted) return;
      setState(
        () =>
            _notice = 'db_query no disponible: se muestra la biblioteca local.',
      );
    }
  }

  Future<void> _runImport(
    String method,
    Map<String, dynamic> params,
    String okMessage,
  ) async {
    final bridge = widget.bridge;
    if (bridge == null) return;
    try {
      await bridge.send(method, params);
      if (!mounted) return;
      setState(() => _notice = okMessage);
      unawaited(_queryTracks());
    } catch (_) {
      if (!mounted) return;
      setState(
        () => _notice =
            '$method no disponible en el daemon (biblioteca local activa).',
      );
    }
  }

  Future<void> _importFolder() async {
    final path = _folderPath.text.trim();
    if (path.isEmpty) {
      setState(() => _notice = 'Indica la ruta de la carpeta a importar.');
      return;
    }
    await _runImport('db_import_folder', <String, dynamic>{
      'path': path,
    }, 'Carpeta importada: $path');
  }

  Future<void> _importPlaylist() async {
    final source = _playlistSource.text.trim();
    if (source.isEmpty) {
      setState(() => _notice = 'Indica una URL o una ruta .mix.');
      return;
    }
    final params = source.toLowerCase().endsWith('.mix')
        ? <String, dynamic>{'path': source}
        : <String, dynamic>{'url': source};
    await _runImport('youtube_import', params, 'Playlist importada: $source');
  }

  Future<void> _loadTrack(LibraryTrack track, int deck) async {
    final bridge = widget.bridge;
    if (bridge == null) return;
    final path = track.path ?? 'library://${track.title}';
    try {
      await bridge.send('library_load', <String, dynamic>{
        'deck': deck,
        'path': path,
      });
      if (!mounted) return;
      setState(() => _notice = '«${track.title}» cargada en el deck $deck.');
    } catch (_) {
      if (!mounted) return;
      setState(() => _notice = 'No se pudo cargar en el deck $deck.');
    }
  }

  Future<void> _editTrack(LibraryTrack track) async {
    final bridge = widget.bridge;
    if (bridge == null) return;

    final editValues = await showDialog<Map<String, String>>(
      context: context,
      builder: (dialogContext) => _MetadataDialog(track: track),
    );
    if (editValues == null || !mounted) return;

    final changes = <String, dynamic>{
      'title': editValues['title'] ?? track.title,
      'artist': editValues['artist'] ?? track.artist,
      'year': int.tryParse(editValues['year'] ?? '') ?? track.year ?? 0,
      'bpm': double.tryParse(editValues['bpm'] ?? '') ?? track.bpm,
      'key': editValues['key'] ?? track.key ?? '',
    };
    try {
      await bridge.send('db_track_update', <String, dynamic>{
        'path': track.path ?? 'library://${track.title}',
        'changes': changes,
      });
      if (!mounted) return;
      setState(
        () => _notice = 'Metadatos actualizados: ${editValues['title']}',
      );
    } catch (_) {
      if (!mounted) return;
      setState(() => _notice = 'db_track_update no disponible en el daemon.');
    }
  }

  void _sortBy(String column) {
    setState(() {
      if (_sortColumn == column) {
        _sortAscending = !_sortAscending;
      } else {
        _sortColumn = column;
        _sortAscending = true;
      }
    });
    unawaited(_queryTracks());
  }

  List<LibraryTrack> get _visibleTracks {
    final query = _search.text.trim().toLowerCase();
    final source = _remoteTracks ?? widget.tracks;
    final tracks = source
        .where((track) {
          if (!_matchesFolder(track)) return false;
          if (query.isEmpty) return true;
          // Cubre título, artista, álbum, año, key, duración, fechas,
          // etiquetas, letra (`lyrics`) y cualquier metadato extra.
          return track.searchBlob.contains(query) ||
              track.title.toLowerCase().contains(query) ||
              track.artist.toLowerCase().contains(query) ||
              track.album.toLowerCase().contains(query) ||
              (track.key ?? '').toLowerCase().contains(query);
        })
        .toList();
    final column = _sortColumn;
    if (column == null) return tracks;
    tracks.sort((a, b) {
      final comparison = _compare(a, b, column);
      return _sortAscending ? comparison : -comparison;
    });
    return tracks;
  }

  /// Traduce la columna de la UI a los valores admitidos por `order_by`.
  static String _orderByFor(String column) => switch (column) {
    'title' => 'title',
    'artist' => 'artist',
    'album' => 'album',
    'year' => 'year',
    'bpm' => 'bpm',
    'duration' => 'duration_secs',
    'date_added' => 'date_added',
    _ => 'id',
  };

  int _compare(LibraryTrack a, LibraryTrack b, String column) {
    switch (column) {
      case 'year':
        return (a.year ?? 0).compareTo(b.year ?? 0);
      case 'bpm':
        return a.bpm.compareTo(b.bpm);
      case 'rating':
        return a.rating.compareTo(b.rating);
      default:
        return _cellOf(
          a,
          column,
        ).toLowerCase().compareTo(_cellOf(b, column).toLowerCase());
    }
  }

  String _cellOf(LibraryTrack track, String column) => switch (column) {
    'title' => track.title,
    'artist' => track.artist,
    'year' => track.year?.toString() ?? '—',
    'bpm' => track.bpm > 0 ? track.bpm.round().toString() : '—',
    'key' => track.key ?? '—',
    'duration' => track.duration,
    'date_added' => track.dateAdded.isEmpty ? '—' : track.dateAdded,
    'release_date' => track.releaseDate.isEmpty ? '—' : track.releaseDate,
    'album' => track.album,
    'rating' => track.rating > 0 ? track.rating.toString() : '—',
    _ => '',
  };

  Widget _tree(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final theme = Theme.of(context);
    return SizedBox(
      height: widget.compact ? 200 : 240,
      // Column dentro de scroll: las doce entradas del árbol siempre están
      // en el árbol de widgets (y accesibles para los tests/AT-SPI).
      child: SingleChildScrollView(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
          Semantics(
            label: 'folder-import',
            button: true,
            child: FilledButton.tonalIcon(
              key: const Key('folder-import'),
              onPressed: () => unawaited(_importFolder()),
              icon: const Icon(Icons.folder_open),
              label: const Text('Importar carpeta'),
            ),
          ),
          TextField(
            key: const Key('folder-import-path'),
            controller: _folderPath,
            decoration: const InputDecoration(
              labelText: 'Ruta de carpeta',
              isDense: true,
              prefixIcon: Icon(Icons.folder_outlined),
            ),
          ),
          Semantics(
            label: 'playlist-import',
            button: true,
            child: FilledButton.tonalIcon(
              key: const Key('playlist-import'),
              onPressed: () => unawaited(_importPlaylist()),
              icon: const Icon(Icons.playlist_play),
              label: const Text('Importar playlist'),
            ),
          ),
          TextField(
            key: const Key('playlist-import-source'),
            controller: _playlistSource,
            decoration: const InputDecoration(
              labelText: 'URL o ruta .mix',
              isDense: true,
              prefixIcon: Icon(Icons.queue_music_outlined),
            ),
          ),
          const Divider(),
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
                title: Text(item, style: theme.textTheme.bodySmall),
                onTap: () {
                  setState(() => _selectedTree = item);
                  unawaited(_queryTracks());
                },
              ),
            ),
        ],
      ),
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
            unawaited(_queryTracks());
          },
          decoration: const InputDecoration(
            labelText: 'Buscar: título, artista, etiquetas o letra…',
            border: OutlineInputBorder(),
            isDense: false,
            prefixIcon: Icon(Icons.search),
          ),
        ),
      ),
    );
  }

  Widget _table(BuildContext context) {
    final theme = Theme.of(context);
    final colors = theme.colorScheme;
    final tracks = _visibleTracks;
    // Botones de fila compactos: tres filas caben en la tabla de 130 px.
    final actionStyle = widget.compact
        ? OutlinedButton.styleFrom(
            padding: const EdgeInsets.symmetric(horizontal: 6),
            minimumSize: Size.zero,
            tapTargetSize: MaterialTapTargetSize.shrinkWrap,
          )
        : null;
    final actionTextStyle = widget.compact
        ? theme.textTheme.labelSmall
        : theme.textTheme.labelLarge;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        SingleChildScrollView(
          scrollDirection: Axis.horizontal,
          child: SizedBox(
            width: 1180,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Row(
                  children: [
                    for (final column in LibraryPanel.columns)
                      Expanded(
                        flex: column.flex,
                        child: Semantics(
                          label: 'library-col-${column.id}',
                          button: true,
                          child: InkWell(
                            key: Key('library-col-${column.id}'),
                            onTap: () => _sortBy(column.id),
                            // El contenido visible se excluye para que la
                            // etiqueta `library-col-<id>` no se mezcle con
                            // el texto de la cabecera en el árbol semántico.
                            child: ExcludeSemantics(
                              child: Row(
                                children: [
                                  Expanded(
                                    child: Text(
                                      column.label,
                                      style: theme.textTheme.labelLarge,
                                      overflow: TextOverflow.ellipsis,
                                      maxLines: 1,
                                    ),
                                  ),
                                  if (_sortColumn == column.id)
                                    Icon(
                                      _sortAscending
                                          ? Icons.arrow_upward
                                          : Icons.arrow_downward,
                                      size: 14,
                                    ),
                                ],
                              ),
                            ),
                          ),
                        ),
                      ),
                  ],
                ),
                const Divider(),
                SizedBox(
                  // En PC la tabla recibe espacio de sobra (>= 180 lógicos).
                  height: widget.compact ? 184 : 240,
                  child: Semantics(
                    label: 'library-table',
                    container: true,
                    child: ListView.builder(
                      key: const Key('library-table'),
                      itemCount: tracks.length,
                      itemBuilder: (context, index) {
                        final track = tracks[index];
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
                                    ? colors.primaryContainer
                                    : null,
                                child: Column(
                                  crossAxisAlignment: CrossAxisAlignment.start,
                                  children: [
                                    Row(
                                      children: [
                                        for (final column
                                            in LibraryPanel.columns)
                                          Expanded(
                                            flex: column.flex,
                                            child: Text(
                                              _cellOf(track, column.id),
                                              overflow: TextOverflow.ellipsis,
                                              maxLines: 1,
                                            ),
                                          ),
                                      ],
                                    ),
                                    Row(
                                      mainAxisSize: MainAxisSize.min,
                                      children: [
                                        for (final deck in const <int>[1, 2])
                                          Semantics(
                                            label:
                                                'library-load-deck-$deck-row-${index + 1}',
                                            button: true,
                                            child: Padding(
                                              padding: const EdgeInsets.only(
                                                right: 4,
                                              ),
                                              child: OutlinedButton.icon(
                                                key: Key(
                                                  'library-load-deck-$deck-row-${index + 1}',
                                                ),
                                                onPressed: () => unawaited(
                                                  _loadTrack(track, deck),
                                                ),
                                                icon: const Icon(
                                                  Icons.audiotrack_outlined,
                                                  size: 14,
                                                ),
                                                label: Text(
                                                  'Cargar en deck $deck',
                                                  style: actionTextStyle,
                                                ),
                                                style: actionStyle,
                                              ),
                                            ),
                                          ),
                                        Semantics(
                                          label: 'library-edit-${index + 1}',
                                          button: true,
                                          child: OutlinedButton.icon(
                                            key: Key(
                                              'library-edit-${index + 1}',
                                            ),
                                            onPressed: () =>
                                                unawaited(_editTrack(track)),
                                            icon: const Icon(
                                              Icons.edit_outlined,
                                              size: 14,
                                            ),
                                            label: Text(
                                              '+ Eliminar/Editar metadatos',
                                              style: actionTextStyle,
                                            ),
                                            style: actionStyle,
                                          ),
                                        ),
                                      ],
                                    ),
                                  ],
                                ),
                              ),
                            ),
                          ),
                        );
                      },
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = theme.colorScheme;

    return LayoutBuilder(
      builder: (context, constraints) {
        final narrow = constraints.maxWidth < 640;
        final folder = _activeFolder;
        final searchAndTable = Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            _searchField(),
            const SizedBox(height: 6),
            Row(
              children: [
                Semantics(
                  label: 'library-result-count',
                  container: true,
                  child: Text(
                    '${_visibleTracks.length} resultados',
                    key: const Key('library-result-count'),
                    style: theme.textTheme.labelSmall,
                  ),
                ),
                const Spacer(),
                if (folder != null)
                  Flexible(
                    child: Semantics(
                      label: 'library-folder-chip',
                      container: true,
                      child: Chip(
                        key: const Key('library-folder-chip'),
                        visualDensity: VisualDensity.compact,
                        avatar: const Icon(Icons.folder_outlined, size: 14),
                        label: Text(
                          folder,
                          overflow: TextOverflow.ellipsis,
                          maxLines: 1,
                        ),
                      ),
                    ),
                  ),
              ],
            ),
            const SizedBox(height: 6),
            _table(context),
          ],
        );

        final content = Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(widget.title, style: theme.textTheme.titleMedium),
            SizedBox(height: widget.compact ? 4 : 8),
            if (_notice != null)
              Padding(
                padding: const EdgeInsets.only(bottom: 8),
                child: Text(
                  _notice!,
                  key: const Key('library-notice'),
                  style: TextStyle(color: colors.secondary),
                ),
              ),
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
        );

        return Semantics(
          label: 'library-panel',
          container: true,
          child: Card(
            key: const Key('library-panel'),
            child: Padding(
              padding: widget.compact
                  ? const EdgeInsets.symmetric(horizontal: 8, vertical: 2)
                  : const EdgeInsets.all(16),
              // En la franja inferior de PC el desbordamiento se resuelve
              // dentro del propio panel, nunca con un scroll de página.
              child: widget.compact
                  ? SingleChildScrollView(child: content)
                  : content,
            ),
          ),
        );
      },
    );
  }
}

/// Diálogo de edición de metadatos. Posee sus propios controladores y los
/// libera al desmontarse, después de la animación de cierre del diálogo.
class _MetadataDialog extends StatefulWidget {
  const _MetadataDialog({required this.track});

  final LibraryTrack track;

  static const List<(String, String)> fields = <(String, String)>[
    ('title', 'Título'),
    ('artist', 'Artista'),
    ('year', 'Año'),
    ('bpm', 'BPM'),
    ('key', 'Key'),
  ];

  @override
  State<_MetadataDialog> createState() => _MetadataDialogState();
}

class _MetadataDialogState extends State<_MetadataDialog> {
  late final Map<String, TextEditingController> _controllers;

  @override
  void initState() {
    super.initState();
    _controllers = <String, TextEditingController>{
      'title': TextEditingController(text: widget.track.title),
      'artist': TextEditingController(text: widget.track.artist),
      'year': TextEditingController(text: widget.track.year?.toString() ?? ''),
      'bpm': TextEditingController(text: widget.track.bpm.toString()),
      'key': TextEditingController(text: widget.track.key ?? ''),
    };
  }

  @override
  void dispose() {
    for (final controller in _controllers.values) {
      controller.dispose();
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return AlertDialog(
      title: const Text('Eliminar/Editar metadatos'),
      content: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            for (final field in _MetadataDialog.fields)
              TextField(
                key: Key('library-edit-${field.$1}'),
                controller: _controllers[field.$1],
                decoration: InputDecoration(labelText: field.$2),
              ),
          ],
        ),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('Cancelar'),
        ),
        FilledButton(
          key: const Key('library-edit-save'),
          onPressed: () => Navigator.of(context).pop(<String, String>{
            for (final field in _MetadataDialog.fields)
              field.$1: _controllers[field.$1]!.text,
          }),
          child: const Text('Guardar'),
        ),
      ],
    );
  }
}
