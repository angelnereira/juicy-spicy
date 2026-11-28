import 'package:flutter_test/flutter_test.dart';
import 'package:juicy_spicy/app.dart';

void main() {
  testWidgets('la app muestra juicy-spicy', (tester) async {
    await tester.pumpWidget(const JuicyApp());
    expect(find.text('juicy-spicy'), findsWidgets);
  });
}
