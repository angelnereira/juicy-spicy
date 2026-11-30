import 'package:flutter/material.dart';

/// Tokens y primitivas de UI compartidos por la mesa.
///
/// Las duraciones/curvas viven aquí para que `MediaQuery.disableAnimations`
/// pueda anularlas de forma consistente. La textura se deriva del
/// [ColorScheme] del tema: sin assets remotos ni colores literales nuevos.
abstract final class JuicyMotion {
  /// Microinteracción corta y acotada (nunca infinita: el estado sigue legible).
  static const Duration duration = Duration(milliseconds: 140);
  static const Duration instant = Duration.zero;
  static const Curve curve = Curves.easeOutCubic;
  static const double pressedScale = 0.96;

  /// Movimiento reducido del sistema => sin animación.
  static Duration of(BuildContext context) =>
      MediaQuery.disableAnimationsOf(context) ? instant : duration;
}

abstract final class JuicyMetrics {
  /// Centro del recorrido de perillas, crossfader y faders MIC/AUX (escala 0..1).
  static const double neutral = 0.5;

  /// Objetivo mínimo de interacción (Material 3 / WCAG 2.5.5).
  static const double minTouchTarget = 48.0;

  /// Paso del patrón de textura local, en píxeles lógicos.
  static const double textureStep = 12.0;
}

/// Realimentación de presión: escala sutil que respeta movimiento reducido.
///
/// No envuelve la semántica del hijo: botones y sus etiquetas siguen intactos.
class PressFeedback extends StatefulWidget {
  const PressFeedback({super.key, required this.child});

  final Widget child;

  @override
  State<PressFeedback> createState() => _PressFeedbackState();
}

class _PressFeedbackState extends State<PressFeedback> {
  bool _pressed = false;

  void _setPressed(bool value) {
    if (_pressed == value) return;
    setState(() => _pressed = value);
  }

  @override
  Widget build(BuildContext context) {
    return AnimatedScale(
      scale: _pressed ? JuicyMotion.pressedScale : 1.0,
      duration: JuicyMotion.of(context),
      curve: JuicyMotion.curve,
      child: Listener(
        onPointerDown: (_) => _setPressed(true),
        onPointerUp: (_) => _setPressed(false),
        onPointerCancel: (_) => _setPressed(false),
        child: widget.child,
      ),
    );
  }
}

/// Textura local y determinista, pintada detrás del contenido.
///
/// `CustomPaint` con hijo no cambia las restricciones del hijo: es seguro
/// insertarla dentro de las tarjetas de deck/mixer sin alterar el layout.
class SurfaceTexture extends StatelessWidget {
  const SurfaceTexture({super.key, required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) => CustomPaint(
    painter: _SurfaceTexturePainter(Theme.of(context).colorScheme),
    child: child,
  );
}

class _SurfaceTexturePainter extends CustomPainter {
  const _SurfaceTexturePainter(this.colors);

  final ColorScheme colors;

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty) return;
    final bounds = Offset.zero & size;

    // Lavado diagonal muy tenue, derivado del esquema de colores del tema.
    canvas.drawRect(
      bounds,
      Paint()
        ..shader = LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: <Color>[
            colors.primary.withValues(alpha: 0.035),
            colors.tertiary.withValues(alpha: 0.0),
          ],
        ).createShader(bounds),
    );

    // Rayado local: mismo patrón en todas las superficies, sin assets.
    final hatch = Paint()
      ..color = colors.onSurface.withValues(alpha: 0.035)
      ..strokeWidth = 1;
    for (var x = -size.height; x < size.width; x += JuicyMetrics.textureStep) {
      canvas.drawLine(
        Offset(x, size.height),
        Offset(x + size.height, 0),
        hatch,
      );
    }
  }

  @override
  bool shouldRepaint(covariant _SurfaceTexturePainter oldDelegate) =>
      oldDelegate.colors != colors;
}
