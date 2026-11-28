import 'package:flutter/material.dart';

class JuicyTheme {
  const JuicyTheme._();

  static const Color seed = Color(0xFFFF5A36);

  static ThemeData get dark => ThemeData(
        useMaterial3: true,
        colorScheme: ColorScheme.fromSeed(
          seedColor: seed,
          brightness: Brightness.dark,
        ),
      );
}
