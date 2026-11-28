import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:juicy_spicy/app.dart';
import 'package:juicy_spicy/features/decks/deck_page.dart';
import 'package:juicy_spicy/features/library/ytmusic_page.dart';
import 'package:juicy_spicy/services/bridge.dart';
import 'package:juicy_spicy/services/ytmusic.dart';
import 'package:juicy_spicy/theme.dart';

/// Doble de [BridgeLike]: registra comandos y emite estados sin abrir sockets.
class FakeBridge implements BridgeLike {
  FakeBridge({Map<String, dynamic>? state, this.connected = true})
      : state = state ?? <String, dynamic>{};

  @override
  Map<String, dynamic>? state;

  @override
  bool connected;

  final StreamController<BridgeState> _states =
      StreamController<BridgeState>.broadcast();
  final StreamController<bool> _connections =
      StreamController<bool>.broadcast();
  final List<({String method, Map<String, dynamic>? params})> calls =
      <({String method, Map<String, dynamic>? params})>[];

  @override
  Stream<BridgeState> get states => _states.stream;

  @override
  Stream<bool> get connectionChanges => _connections.stream;

  @override
  Future<void> connect() async {
    if (!connected) {
      connected = true;
      _connections.add(true);
    }
  }

  @override
  Future<Map<String, dynamic>> send(
    String method, [
    Map<String, dynamic>? params,
  ]) async {
    calls.add((method: method, params: params));
    return <String, dynamic>{
      'id': 'fake',
      'ok': true,
      'result': state ?? <String, dynamic>{},
    };
  }

  void emit(Map<String, dynamic> next) {
    state = next;
    _states.add(next);
  }

  List<String> get methods => calls.map((call) => call.method).toList(growable: false);

  List<({String method, Map<String, dynamic>? params})> callsTo(String method) =>
      calls.where((call) => call.method == method).toList(growable: false);
}

Map<String, dynamic> snapshot({
  double bpm = 128,
  bool playing = false,
  Object? track,
}) {
  return <String, dynamic>{
    'product': 'juicy-spicy',
    'decks': <Map<String, dynamic>>[
      <String, dynamic>{
        'id': 1,
        'bpm': bpm,
        'playing': playing,
        'track': track,
      },
    ],
    'audio': playing ? 'playing' : 'stopped',
  };
}

Widget wrap(Widget child) => MaterialApp(
      theme: JuicyTheme.dark,
      home: Scaffold(body: child),
    );

void main() {
  testWidgets('la app muestra juicy-spicy sin daemon corriendo', (tester) async {
    await tester.pumpWidget(JuicyApp(bridge: FakeBridge()));
    expect(find.text('juicy-spicy'), findsWidgets);
  });

  testWidgets('el estado del fake se refleja en la UI', (tester) async {
    final fake = FakeBridge(
      state: snapshot(bpm: 145, playing: true, track: 'demo.wav'),
    );
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    expect(find.text('145 BPM'), findsOneWidget);
    expect(find.text('demo.wav'), findsOneWidget);
    expect(find.text('Conectado'), findsOneWidget);

    fake.emit(snapshot(bpm: 160, track: 'otra.wav'));
    await tester.pumpAndSettle();
    expect(find.text('160 BPM'), findsOneWidget);
    expect(find.text('otra.wav'), findsOneWidget);
  });

  testWidgets('pulsar Play envía el comando play con el deck', (tester) async {
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    expect(fake.methods, contains('status'));
    await tester.tap(find.byKey(const Key('play-1')));
    await tester.pumpAndSettle();

    final play = fake.callsTo('play');
    expect(play, hasLength(1));
    expect(play.single.params, <String, dynamic>{'deck': 1});
  });

  testWidgets('Cargar demo envía la ruta absoluta al daemon', (tester) async {
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    await tester.tap(find.byKey(const Key('load-demo')));
    await tester.pumpAndSettle();

    final load = fake.callsTo('load_track');
    expect(load, hasLength(1));
    expect(
      load.single.params,
      <String, dynamic>{'deck': 1, 'path': kDemoTrackPath},
    );
  });

  testWidgets('el slider de BPM envía set_bpm', (tester) async {
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    await tester.tap(find.byKey(const Key('bpm-slider-1')));
    await tester.pumpAndSettle();

    final setBpm = fake.callsTo('set_bpm');
    expect(setBpm, hasLength(1));
    expect(setBpm.single.params?['deck'], 1);
  });

  testWidgets('un fallo del bridge al importar YT se muestra sin excepción', (tester) async {
    final service = YtMusicService(bridge: _ThrowingYtBridge());
    await tester.pumpWidget(wrap(YtMusicPage(service: service)));
    await tester.pumpAndSettle();

    await tester.tap(find.byKey(const Key('ytmusic-import-button')));
    await tester.pumpAndSettle();

    expect(service.status, YtMusicStatus.error);
    expect(find.textContaining('sin token'), findsOneWidget);
  });
}

/// Doble que reproduce el BridgeException del daemon sin OAuth.
class _ThrowingYtBridge implements YtMusicBridge {
  const _ThrowingYtBridge();

  @override
  Future<Map<String, dynamic>> send(
    String method, [
    Map<String, dynamic> params = const <String, dynamic>{},
  ]) async {
    throw Exception('importación falló: sin token');
  }
}
