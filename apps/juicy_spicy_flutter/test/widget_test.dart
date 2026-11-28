import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:juicy_spicy/app.dart';
import 'package:juicy_spicy/features/decks/deck_page.dart';
import 'package:juicy_spicy/features/library/local_library_page.dart';
import 'package:juicy_spicy/features/library/ytmusic_page.dart';
import 'package:juicy_spicy/features/projects/projects_page.dart';
import 'package:juicy_spicy/features/settings/settings_page.dart';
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

  List<String> get methods =>
      calls.map((call) => call.method).toList(growable: false);

  List<({String method, Map<String, dynamic>? params})> callsTo(String method) =>
      calls.where((call) => call.method == method).toList(growable: false);
}

/// Snapshot con dos decks (ids 1 y 2), como el que publica el daemon.
Map<String, dynamic> snapshot({
  double bpm = 128,
  double bpm2 = 128,
  bool playing = false,
  bool playing2 = false,
  Object? track,
  Object? track2,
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
      <String, dynamic>{
        'id': 2,
        'bpm': bpm2,
        'playing': playing2,
        'track': track2,
      },
    ],
    'audio': playing || playing2 ? 'playing' : 'stopped',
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

  testWidgets('el estado del fake se refleja en ambos decks', (tester) async {
    final fake = FakeBridge(
      state: snapshot(bpm: 145, playing: true, track: 'demo.wav'),
    );
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    expect(find.text('145 BPM'), findsOneWidget);
    expect(find.text('demo.wav'), findsOneWidget);
    expect(find.text('Conectado'), findsOneWidget);

    fake.emit(snapshot(
      bpm: 160,
      bpm2: 175,
      track: 'otra.wav',
      track2: 'otra2.wav',
    ));
    await tester.pumpAndSettle();
    expect(find.text('160 BPM'), findsOneWidget);
    expect(find.text('175 BPM'), findsOneWidget);
    expect(find.text('otra.wav'), findsOneWidget);
    expect(find.text('otra2.wav'), findsOneWidget);
  });

  testWidgets('pulsar Play del deck 1 envía play con el deck 1', (tester) async {
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    expect(fake.methods, contains('status'));
    await tester.tap(find.byKey(const Key('deck-1-play')));
    await tester.pumpAndSettle();

    final play = fake.callsTo('play');
    expect(play, hasLength(1));
    expect(play.single.params, <String, dynamic>{'deck': 1});
  });

  testWidgets('aparecen los dos decks y deck-2-play envía play con deck 2',
      (tester) async {
    final semantics = tester.ensureSemantics();
    final fake = FakeBridge(
      state: snapshot(track: 'demo.wav', track2: 'otra.wav'),
    );
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    // Ambos decks se renderizan desde state['decks'].
    expect(find.byKey(const Key('deck-1-play')), findsOneWidget);
    expect(find.byKey(const Key('deck-2-play')), findsOneWidget);
    expect(find.byKey(const Key('deck-1-bpm')), findsOneWidget);
    expect(find.byKey(const Key('deck-2-bpm')), findsOneWidget);
    expect(find.text('demo.wav'), findsOneWidget);
    expect(find.text('otra.wav'), findsOneWidget);

    // Etiquetas legibles por AT-SPI.
    expect(find.bySemanticsLabel('deck-1-play'), findsOneWidget);
    expect(find.bySemanticsLabel('deck-2-play'), findsOneWidget);
    expect(find.bySemanticsLabel('deck-1-bpm'), findsOneWidget);
    expect(find.bySemanticsLabel('deck-2-bpm'), findsOneWidget);
    expect(find.bySemanticsLabel('crossfader'), findsOneWidget);

    await tester.ensureVisible(find.byKey(const Key('deck-2-play')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('deck-2-play')));
    await tester.pumpAndSettle();

    final play = fake.callsTo('play');
    expect(play, hasLength(1));
    expect(play.single.params, <String, dynamic>{'deck': 2});
    semantics.dispose();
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

  testWidgets('el slider de BPM envía set_bpm al deck 1', (tester) async {
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    await tester.tap(find.byKey(const Key('bpm-slider-1')));
    await tester.pumpAndSettle();

    final setBpm = fake.callsTo('set_bpm');
    expect(setBpm, hasLength(1));
    expect(setBpm.single.params?['deck'], 1);
  });

  testWidgets('el crossfader envía set_crossfader por el bridge', (tester) async {
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    await tester.ensureVisible(find.byKey(const Key('crossfader')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('crossfader')));
    await tester.pumpAndSettle();

    final crossfader = fake.callsTo('set_crossfader');
    expect(crossfader, hasLength(1));
    expect(crossfader.single.params?.containsKey('value'), isTrue);
  });

  testWidgets('un fallo del bridge al importar YT se muestra sin excepción',
      (tester) async {
    final service = YtMusicService(bridge: _ThrowingYtBridge());
    await tester.pumpWidget(wrap(YtMusicPage(service: service)));
    await tester.pumpAndSettle();

    await tester.tap(find.byKey(const Key('ytmusic-import-button')));
    await tester.pumpAndSettle();

    expect(service.status, YtMusicStatus.error);
    expect(find.textContaining('sin token'), findsOneWidget);
  });

  testWidgets('Ajustes lee settings_get y envía settings_set al guardar',
      (tester) async {
    final semantics = tester.ensureSemantics();
    final fake = FakeBridge(
      state: <String, dynamic>{
        'host': '127.0.0.1',
        'port': 8787,
        'audio_latency_ms': 12,
        'last_project': kDefaultProjectPath,
        'youtube_oauth': <String, dynamic>{'configured': false},
      },
    );
    await tester.pumpWidget(wrap(SettingsPage(bridge: fake)));
    await tester.pumpAndSettle();

    expect(fake.methods, contains('settings_get'));
    expect(find.text('no configurado'), findsOneWidget);

    expect(find.bySemanticsLabel('settings-save'), findsOneWidget);
    await tester.tap(find.byKey(const Key('settings-save')));
    await tester.pumpAndSettle();

    final calls = fake.callsTo('settings_set');
    expect(calls, hasLength(1));
    expect(calls.single.params?['host'], '127.0.0.1');
    expect(calls.single.params?['bridge_host'], '127.0.0.1');
    expect(calls.single.params?['port'], 8787);
    expect(calls.single.params?['bridge_port'], 8787);
    expect(calls.single.params?['audio_latency_ms'], 12);
    expect(calls.single.params?['last_project'], kDefaultProjectPath);
    semantics.dispose();
  });

  testWidgets('Biblioteca envía library_scan con la ruta de la carpeta',
      (tester) async {
    final semantics = tester.ensureSemantics();
    final fake = FakeBridge();
    await tester.pumpWidget(wrap(LocalLibraryPage(bridge: fake)));
    await tester.pumpAndSettle();

    expect(find.bySemanticsLabel('library-scan'), findsOneWidget);
    await tester.tap(find.byKey(const Key('library-scan')));
    await tester.pumpAndSettle();

    final calls = fake.callsTo('library_scan');
    expect(calls, hasLength(1));
    expect(calls.single.params?['path'], kDefaultLibraryPath);
    semantics.dispose();
  });

  testWidgets('Proyectos envía project_open con la ruta del .jsmx',
      (tester) async {
    final semantics = tester.ensureSemantics();
    final fake = FakeBridge();
    await tester.pumpWidget(wrap(ProjectsPage(bridge: fake)));
    await tester.pumpAndSettle();

    expect(find.bySemanticsLabel('project-open'), findsOneWidget);
    await tester.tap(find.byKey(const Key('project-open')));
    await tester.pumpAndSettle();

    final calls = fake.callsTo('project_open');
    expect(calls, hasLength(1));
    expect(calls.single.params?['path'], kDefaultProjectPath);
    semantics.dispose();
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
