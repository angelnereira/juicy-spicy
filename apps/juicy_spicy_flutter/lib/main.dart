import 'package:flutter/material.dart';
import 'package:flutter/semantics.dart';

import 'app.dart';

/// El handle debe permanecer vivo: si se recolecta, Flutter desactiva el
/// árbol semántico y AT-SPI deja de ver los controles de la mesa.
// Se conserva a propósito mientras la app vive; AT-SPI lo necesita.
// ignore: unused_element
late final SemanticsHandle _semanticsHandle;

void main() {
  WidgetsFlutterBinding.ensureInitialized();
  _semanticsHandle = SemanticsBinding.instance.ensureSemantics();
  runApp(const JuicyApp());
}
