import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../../ui_tokens.dart';

/// Perilla analógica normalizada (0..1) para la sección de ecualizador/filtro.
///
/// El dibujo sale de un [CustomPainter] y **toda** la paleta proviene del
/// [ColorScheme] del tema: no se declaran colores ni radios literales.
///
/// Gestos conservados: arrastre vertical (arriba aumenta), rueda del ratón y
/// doble toque para volver a [resetValue] (el centro del recorrido).
/// Alternativas no gestuales: acciones `Semantics` de subir/bajar, foco de
/// teclado (flechas, Inicio/Fin y Enter/Espacio para recentrar). No se añade
/// scrubbing: el valor sigue siendo un control discreto accesible.
class AnalogKnob extends StatefulWidget {
  const AnalogKnob({
    super.key,
    required this.value,
    required this.onChanged,
    this.onChangeEnd,
    this.semanticsLabel,
    this.dimension = 36,
    this.resetValue = JuicyMetrics.neutral,
  });

  /// Valor normalizado del control. Lo interpreta el padre (no se guarda
  /// internamente como fuente de verdad).
  final double value;

  /// Notificación continua durante el arrastre / la rueda / el reset.
  final ValueChanged<double> onChanged;

  /// Notificación al soltar, tras la rueda y tras el doble toque. Aquí es donde
  /// el mezclador envía el comando al bridge.
  final ValueChanged<double>? onChangeEnd;

  /// Etiqueta semántica parametrizable (por ejemplo `knob-1-high`).
  final String? semanticsLabel;

  /// Diámetro lógico; todos los radios del painter son fracciones del mismo.
  final double dimension;

  /// Valor al que vuelve el doble toque (neutro de ganancia/EQ/filtro).
  final double resetValue;

  /// Ángulo de la marca indicadora. Se expone para verificar sin goldens que
  /// el valor neutro cae exactamente en el centro del arco (12 en punto).
  static double indicatorAngle(double value) =>
      _AnalogKnobPainter.indicatorAngle(value);

  @override
  State<AnalogKnob> createState() => _AnalogKnobState();
}

class _AnalogKnobState extends State<AnalogKnob> {
  /// Nodo estable para que el foco de teclado sea verificable y persistente.
  final FocusNode _focusNode = FocusNode();

  /// Vista previa local: hace que la perilla responda aunque el padre no
  /// reconstruya durante el gesto. Se limpia cuando el padre publica su valor.
  double? _preview;
  double? _dragStartY;
  double? _dragStartValue;

  @override
  void dispose() {
    _focusNode.dispose();
    super.dispose();
  }

  double get _displayed => (_preview ?? widget.value).clamp(0.0, 1.0);

  double get _step => 1 / (widget.dimension * 2);

  @override
  void didUpdateWidget(covariant AnalogKnob oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.value != widget.value) _preview = null;
  }

  void _apply(double next, {bool commit = false}) {
    final clamped = next.clamp(0.0, 1.0);
    // setState sólo desde gestores, nunca desde build.
    setState(() => _preview = clamped);
    widget.onChanged(clamped);
    if (commit) widget.onChangeEnd?.call(clamped);
  }

  void _onDragStart(DragStartDetails details) {
    _dragStartY = details.globalPosition.dy;
    _dragStartValue = _displayed;
  }

  void _onDragUpdate(DragUpdateDetails details) {
    final startY = _dragStartY;
    final startValue = _dragStartValue;
    if (startY == null || startValue == null) return;
    // Un recorrido de tres diámetros barre todo el rango 0..1.
    final travel = widget.dimension * 3;
    _apply(startValue + (startY - details.globalPosition.dy) / travel);
  }

  void _onDragEnd(DragEndDetails details) {
    if (_dragStartY == null) return;
    _dragStartY = null;
    _dragStartValue = null;
    widget.onChangeEnd?.call(_displayed);
  }

  void _onPointerSignal(PointerSignalEvent event) {
    if (event is! PointerScrollEvent) return;
    final dy = event.scrollDelta.dy;
    if (dy == 0) return;
    // Rueda arriba (dy negativo) aumenta, igual que el arrastre vertical.
    final direction = dy < 0 ? 1.0 : -1.0;
    _apply(_displayed + direction * _step, commit: true);
  }

  void _onDoubleTap() =>
      _apply(widget.resetValue.clamp(0.0, 1.0), commit: true);

  /// Control por teclado: misma semántica que el arrastre, sin puntero.
  KeyEventResult _onKeyEvent(FocusNode node, KeyEvent event) {
    if (event is! KeyDownEvent && event is! KeyRepeatEvent) {
      return KeyEventResult.ignored;
    }
    final key = event.logicalKey;
    if (key == LogicalKeyboardKey.arrowUp ||
        key == LogicalKeyboardKey.arrowRight) {
      _apply(_displayed + _step, commit: true);
    } else if (key == LogicalKeyboardKey.arrowDown ||
        key == LogicalKeyboardKey.arrowLeft) {
      _apply(_displayed - _step, commit: true);
    } else if (key == LogicalKeyboardKey.home) {
      _apply(0.0, commit: true);
    } else if (key == LogicalKeyboardKey.end) {
      _apply(1.0, commit: true);
    } else if (key == LogicalKeyboardKey.enter ||
        key == LogicalKeyboardKey.space) {
      _onDoubleTap();
    } else {
      return KeyEventResult.ignored;
    }
    return KeyEventResult.handled;
  }

  @override
  Widget build(BuildContext context) {
    final value = _displayed;
    final label = widget.semanticsLabel ?? 'analog-knob';
    final percent = (value * 100).round();

    return Semantics(
      label: label,
      value: '$percent%',
      increasedValue: '${(((value + _step).clamp(0.0, 1.0)) * 100).round()}%',
      decreasedValue: '${(((value - _step).clamp(0.0, 1.0)) * 100).round()}%',
      slider: true,
      onIncrease: () => _apply(value + _step, commit: true),
      onDecrease: () => _apply(value - _step, commit: true),
      child: Listener(
        onPointerSignal: _onPointerSignal,
        child: Focus(
          focusNode: _focusNode,
          onKeyEvent: _onKeyEvent,
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onVerticalDragStart: _onDragStart,
            onVerticalDragUpdate: _onDragUpdate,
            onVerticalDragEnd: _onDragEnd,
            onDoubleTap: _onDoubleTap,
            child: SizedBox.square(
              dimension: widget.dimension,
              // Suavizado acotado: respeta `MediaQuery.disableAnimations`.
              child: TweenAnimationBuilder<double>(
                tween: Tween<double>(begin: value, end: value),
                duration: JuicyMotion.of(context),
                curve: JuicyMotion.curve,
                builder: (context, animated, child) => CustomPaint(
                  painter: _AnalogKnobPainter(
                    colors: Theme.of(context).colorScheme,
                    value: animated,
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Aro metálico, arco de indicación, marca de valor y sombra sutil.
/// Todas las medidas son fracciones del radio calculado desde [size].
class _AnalogKnobPainter extends CustomPainter {
  const _AnalogKnobPainter({required this.colors, required this.value});

  /// Arco de 270° empezando abajo-izquierda, como una perilla de mezclador.
  static const double _startAngle = math.pi * 0.75;
  static const double _sweepAngle = math.pi * 1.5;

  /// El neutro (0.5) cae a 1.5π: marca vertical hacia arriba, centro del arco.
  static double indicatorAngle(double value) =>
      _startAngle + _sweepAngle * value.clamp(0.0, 1.0);

  final ColorScheme colors;
  final double value;

  @override
  void paint(Canvas canvas, Size size) {
    final center = Offset(size.width / 2, size.height / 2);
    final radius = math.min(size.width, size.height) / 2;
    final fraction = value.clamp(0.0, 1.0);

    final body = Rect.fromCircle(center: center, radius: radius);

    // Sombra sutil: mismo color que el tema, con opacidad derivada.
    canvas.drawCircle(
      center + Offset(0, radius * 0.06),
      radius * 0.92,
      Paint()..color = colors.onSurface.withValues(alpha: 0.16),
    );

    // Aro metálico: degradado construido sólo con colores del ColorScheme.
    canvas.drawCircle(
      center,
      radius * 0.92,
      Paint()
        ..shader = LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: <Color>[
            colors.surfaceContainerHighest,
            colors.onSurfaceVariant,
            colors.surfaceContainerLowest,
          ],
        ).createShader(body),
    );
    final face = radius * 0.84;
    canvas.drawCircle(
      center,
      face,
      Paint()..color = colors.surfaceContainerHigh,
    );
    canvas.drawCircle(
      center,
      face,
      Paint()
        ..color = colors.outline
        ..style = PaintingStyle.stroke
        ..strokeWidth = radius * 0.05,
    );

    // Pista y arco de indicación.
    final arcRect = Rect.fromCircle(center: center, radius: radius * 0.7);
    final arcPaint = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = radius * 0.12
      ..strokeCap = StrokeCap.round;
    canvas.drawArc(
      arcRect,
      _startAngle,
      _sweepAngle,
      false,
      arcPaint..color = colors.surfaceContainerHighest,
    );
    canvas.drawArc(
      arcRect,
      _startAngle,
      _sweepAngle * fraction,
      false,
      arcPaint..color = colors.primary,
    );

    // Marca de valor (misma función que expone [AnalogKnob.indicatorAngle]).
    final angle = indicatorAngle(fraction);
    final direction = Offset(math.cos(angle), math.sin(angle));
    canvas.drawLine(
      center + direction * (radius * 0.34),
      center + direction * (radius * 0.56),
      Paint()
        ..color = colors.tertiary
        ..strokeWidth = radius * 0.12
        ..strokeCap = StrokeCap.round,
    );

    // Tapa central.
    final cap = radius * 0.3;
    canvas.drawCircle(
      center,
      cap,
      Paint()..color = colors.surfaceContainerLowest,
    );
    canvas.drawCircle(
      center,
      cap,
      Paint()
        ..color = colors.outline
        ..style = PaintingStyle.stroke
        ..strokeWidth = radius * 0.04,
    );
  }

  @override
  bool shouldRepaint(covariant _AnalogKnobPainter oldDelegate) =>
      oldDelegate.value != value || oldDelegate.colors != colors;
}
