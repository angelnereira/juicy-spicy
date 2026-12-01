import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:juicy_spicy/app.dart';
import 'package:juicy_spicy/features/decks/deck_page.dart';
import 'package:juicy_spicy/features/decks/deck_widgets.dart';
import 'package:juicy_spicy/features/effects/effects_page.dart';
import 'package:juicy_spicy/features/library/local_library_page.dart';
import 'package:juicy_spicy/features/library/ytmusic_page.dart';
import 'package:juicy_spicy/features/mixxx/mixxx_bar.dart';
import 'package:juicy_spicy/features/projects/projects_page.dart';
import 'package:juicy_spicy/features/settings/settings_page.dart';
import 'package:juicy_spicy/services/bridge.dart';
import 'package:juicy_spicy/services/ytmusic.dart';
import 'package:juicy_spicy/theme.dart';
import 'package:juicy_spicy/ui_tokens.dart';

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
  Stream<Map<String, dynamic>> get dbChanges =>
      const Stream<Map<String, dynamic>>.empty();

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

  List<({String method, Map<String, dynamic>? params})> callsTo(
    String method,
  ) => calls.where((call) => call.method == method).toList(growable: false);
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
  testWidgets('la app muestra juicy-spicy sin daemon corriendo', (
    tester,
  ) async {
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

    fake.emit(
      snapshot(bpm: 160, bpm2: 175, track: 'otra.wav', track2: 'otra2.wav'),
    );
    await tester.pumpAndSettle();
    expect(find.text('160 BPM'), findsOneWidget);
    expect(find.text('175 BPM'), findsOneWidget);
    expect(find.text('otra.wav'), findsOneWidget);
    expect(find.text('otra2.wav'), findsOneWidget);
  });

  testWidgets('Waveform con picos reales dibuja y conserva key y etiqueta', (
    tester,
  ) async {
    final peaks = List<double>.generate(
      64,
      (index) => 0.15 + 0.85 * ((index * 7) % 64) / 63,
    );
    final semantics = tester.ensureSemantics();
    await tester.pumpWidget(
      wrap(
        Waveform(id: 1, label: 'demo.wav', progress: 0.5, peaks: peaks),
      ),
    );
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
    expect(find.byKey(const Key('deck-1-waveform')), findsOneWidget);
    expect(find.bySemanticsLabel('deck-1-waveform'), findsOneWidget);
    semantics.dispose();
  });

  testWidgets('Waveform sin picos conserva el fallback sintético', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    await tester.pumpWidget(
      wrap(const Waveform(id: 2, label: 'sin-analisis.wav', progress: 0.25)),
    );
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
    expect(find.byKey(const Key('deck-2-waveform')), findsOneWidget);
    expect(find.bySemanticsLabel('deck-2-waveform'), findsOneWidget);
    semantics.dispose();
  });

  testWidgets('un get_analysis con waveform nulo degrada sin excepción', (
    tester,
  ) async {
    final fake = _NullWaveformBridge();
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
    expect(fake.callsTo('get_analysis'), hasLength(1));
    expect(fake.callsTo('get_analysis').single.params, <String, dynamic>{
      'path': '/tmp/demo.wav',
    });
    expect(find.byKey(const Key('deck-1-waveform')), findsOneWidget);
    expect(find.byKey(const Key('deck-2-waveform')), findsOneWidget);
  });

  testWidgets('un get_analysis con picos reales dibuja sin excepción', (
    tester,
  ) async {
    final fake = _WaveformBridge();
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
    expect(fake.callsTo('get_analysis'), hasLength(1));
    expect(find.byKey(const Key('deck-1-waveform')), findsOneWidget);
  });

  testWidgets('pulsar Play del deck 1 envía play con el deck 1', (
    tester,
  ) async {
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

  testWidgets('aparecen los dos decks y deck-2-play envía play con deck 2', (
    tester,
  ) async {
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
    expect(load.single.params, <String, dynamic>{
      'deck': 1,
      'path': kDemoTrackPath,
    });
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

  testWidgets('el crossfader envía set_crossfader por el bridge', (
    tester,
  ) async {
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

  testWidgets('un fallo del bridge al importar YT se muestra sin excepción', (
    tester,
  ) async {
    final service = YtMusicService(bridge: _ThrowingYtBridge());
    await tester.pumpWidget(wrap(YtMusicPage(service: service)));
    await tester.pumpAndSettle();

    await tester.tap(find.byKey(const Key('ytmusic-import-button')));
    await tester.pumpAndSettle();

    expect(service.status, YtMusicStatus.error);
    expect(find.textContaining('sin token'), findsOneWidget);
  });

  testWidgets('Ajustes lee settings_get y envía settings_set al guardar', (
    tester,
  ) async {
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

  testWidgets('Biblioteca envía library_scan con la ruta de la carpeta', (
    tester,
  ) async {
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

  testWidgets('Proyectos envía project_open con la ruta del .jsmx', (
    tester,
  ) async {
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

  testWidgets('la barra Mixxx expone pestañas, REC, ON AIR y SETTINGS', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(JuicyApp(bridge: fake));
    await tester.pumpAndSettle();

    for (final tab in kMixxxTabs) {
      expect(find.bySemanticsLabel('tab-$tab'), findsOneWidget);
    }
    expect(find.bySemanticsLabel('record-toggle'), findsOneWidget);
    expect(find.bySemanticsLabel('on-air'), findsOneWidget);
    expect(find.bySemanticsLabel('settings-menu'), findsOneWidget);
    expect(find.bySemanticsLabel('mixxx-clock'), findsOneWidget);
    expect(find.bySemanticsLabel('mixxx-cpu'), findsOneWidget);
    expect(find.text('juicy-spicy'), findsOneWidget);
    expect(find.bySemanticsLabel('library-search'), findsOneWidget);
    semantics.dispose();
  });

  testWidgets('BIG LIBRARY, EFFECTS, SAMPLES y MIC/AUX abren sus vistas', (
    tester,
  ) async {
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(JuicyApp(bridge: fake));
    await tester.pumpAndSettle();

    Future<void> open(String tab) async {
      final finder = find.byKey(Key('tab-$tab'));
      await tester.ensureVisible(finder);
      await tester.pumpAndSettle();
      await tester.tap(finder);
      await tester.pumpAndSettle();
    }

    await open('EFFECTS');
    expect(find.bySemanticsLabel('fx-1'), findsOneWidget);
    expect(find.bySemanticsLabel('fx-2'), findsOneWidget);

    await open('SAMPLES');
    for (var n = 1; n <= 8; n++) {
      expect(find.byKey(Key('sample-$n')), findsOneWidget);
    }

    await open('MIC/AUX');
    expect(find.byKey(const Key('mic-gain')), findsOneWidget);
    expect(find.byKey(const Key('aux-gain')), findsOneWidget);

    await open('BIG LIBRARY');
    expect(find.bySemanticsLabel('library-search'), findsOneWidget);
    expect(find.byKey(const Key('library-panel')), findsOneWidget);

    await open('4 DECKS');
    for (final id in const <int>[1, 2, 3, 4]) {
      expect(find.byKey(Key('deck-$id-play')), findsOneWidget);
    }
  });

  testWidgets('SETTINGS conserva accesibles las páginas funcionales previas', (
    tester,
  ) async {
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(JuicyApp(bridge: fake));
    await tester.pumpAndSettle();

    await tester.tap(find.byKey(const Key('settings-menu')));
    await tester.pumpAndSettle();
    expect(find.text('Ajustes'), findsOneWidget);
    await tester.tap(find.text('Ajustes'));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('settings-save')), findsOneWidget);
    expect(fake.methods, contains('settings_get'));

    await tester.tap(find.byKey(const Key('settings-menu')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('IA'));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('ai-bridge-summary')), findsOneWidget);

    await tester.tap(find.byKey(const Key('settings-menu')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Proyectos'));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('project-open')), findsOneWidget);
  });

  testWidgets('los hotcues de cada deck envían hotcue con deck y n', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    expect(find.bySemanticsLabel('hotcue-1-5'), findsOneWidget);
    expect(find.bySemanticsLabel('hotcue-2-8'), findsOneWidget);

    for (final target in const <(int, int)>[(1, 5), (2, 8)]) {
      final finder = find.byKey(Key('hotcue-${target.$1}-${target.$2}'));
      await tester.ensureVisible(finder);
      await tester.pumpAndSettle();
      await tester.tap(finder);
      await tester.pumpAndSettle();
    }

    final calls = fake.callsTo('hotcue');
    expect(calls, hasLength(2));
    expect(calls[0].params, <String, dynamic>{'deck': 1, 'n': 5});
    expect(calls[1].params, <String, dynamic>{'deck': 2, 'n': 8});
    semantics.dispose();
  });

  testWidgets('los loops de cada deck envían loop con deck y beats', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    expect(find.bySemanticsLabel('loop-1'), findsOneWidget);
    expect(find.bySemanticsLabel('loop-2'), findsOneWidget);
    expect(find.bySemanticsLabel('loop-1-4'), findsOneWidget);
    expect(find.bySemanticsLabel('loop-2-8'), findsOneWidget);

    for (final target in const <(int, int)>[(1, 4), (2, 8)]) {
      final finder = find.byKey(Key('loop-${target.$1}-${target.$2}'));
      await tester.ensureVisible(finder);
      await tester.pumpAndSettle();
      await tester.tap(finder);
      await tester.pumpAndSettle();
    }

    final calls = fake.callsTo('loop');
    expect(calls, hasLength(2));
    expect(calls[0].params, <String, dynamic>{'deck': 1, 'beats': 4});
    expect(calls[1].params, <String, dynamic>{'deck': 2, 'beats': 8});
    semantics.dispose();
  });

  testWidgets('FX 1 y FX 2 envían set_effect con unit, effect y on', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    final fake = FakeBridge();
    await tester.pumpWidget(wrap(EffectsPage(bridge: fake)));
    await tester.pumpAndSettle();

    expect(find.bySemanticsLabel('fx-1'), findsOneWidget);
    expect(find.bySemanticsLabel('fx-2'), findsOneWidget);
    await tester.tap(find.byKey(const Key('fx-1-toggle')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('fx-2-toggle')));
    await tester.pumpAndSettle();

    final calls = fake.callsTo('set_effect');
    expect(calls, hasLength(2));
    expect(calls[0].params, <String, dynamic>{
      'unit': 1,
      'effect': 'flanger',
      'on': true,
    });
    expect(calls[1].params, <String, dynamic>{
      'unit': 2,
      'effect': 'echo',
      'on': true,
    });
    semantics.dispose();
  });

  testWidgets('REC envía record_start y record_stop por el bridge', (
    tester,
  ) async {
    final fake = FakeBridge();
    await tester.pumpWidget(JuicyApp(bridge: fake));
    await tester.pumpAndSettle();

    await tester.tap(find.byKey(const Key('record-toggle')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('record-toggle')));
    await tester.pumpAndSettle();

    expect(fake.methods, contains('record_start'));
    expect(fake.methods, contains('record_stop'));
  });

  testWidgets('library-search filtra la tabla de pistas', (tester) async {
    final semantics = tester.ensureSemantics();
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    expect(find.bySemanticsLabel('library-search'), findsOneWidget);
    expect(find.byKey(const Key('library-track-3')), findsOneWidget);

    await tester.enterText(
      find.byKey(const Key('library-search')),
      'Rakatakata',
    );
    await tester.pumpAndSettle();

    expect(find.byKey(const Key('library-track-1')), findsOneWidget);
    expect(find.byKey(const Key('library-track-2')), findsNothing);
    semantics.dispose();
  });

  testWidgets('un daemon sin hotcue degrada sin lanzar excepciones', (
    tester,
  ) async {
    final fake = _UnsupportedHotcueBridge();
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    final finder = find.byKey(const Key('hotcue-1-1'));
    await tester.ensureVisible(finder);
    await tester.pumpAndSettle();
    await tester.tap(finder);
    await tester.pumpAndSettle();

    expect(fake.callsTo('hotcue'), hasLength(1));
    expect(find.byKey(const Key('mixer-notice')), findsOneWidget);
  });

  testWidgets(
    'los stems envían stem_set con deck, stem, gain, intensity y on',
    (tester) async {
      final semantics = tester.ensureSemantics();
      final fake = FakeBridge(state: snapshot());
      await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
      await tester.pumpAndSettle();

      expect(find.bySemanticsLabel('stem-1-voice'), findsOneWidget);
      expect(find.bySemanticsLabel('stem-2-percussion'), findsOneWidget);

      final finder = find.byKey(const Key('stem-1-voice-toggle'));
      await tester.ensureVisible(finder);
      await tester.pumpAndSettle();
      await tester.tap(finder);
      await tester.pumpAndSettle();

      final calls = fake.callsTo('stem_set');
      expect(calls, hasLength(1));
      expect(calls.single.params, <String, dynamic>{
        'deck': 1,
        'stem': 'voice',
        'gain': 0.5,
        'intensity': 0.5,
        'on': true,
      });

      final bass = find.byKey(const Key('stem-2-bass-toggle'));
      await tester.ensureVisible(bass);
      await tester.pumpAndSettle();
      await tester.tap(bass);
      await tester.pumpAndSettle();
      expect(fake.callsTo('stem_set').last.params?['stem'], 'bass');
      semantics.dispose();
    },
  );

  testWidgets('Importar carpeta envía db_import_folder con la ruta', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(
      wrap(
        LibraryPanel(
          tracks: const <LibraryTrack>[
            LibraryTrack(title: 'Local', artist: 'DJ', bpm: 120),
          ],
          bridge: fake,
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.bySemanticsLabel('folder-import'), findsOneWidget);
    final finder = find.byKey(const Key('folder-import'));
    await tester.ensureVisible(finder);
    await tester.pumpAndSettle();
    await tester.tap(finder);
    await tester.pumpAndSettle();

    final calls = fake.callsTo('db_import_folder');
    expect(calls, hasLength(1));
    expect(calls.single.params, <String, dynamic>{
      'path': LibraryPanel.defaultImportPath,
    });
    semantics.dispose();
  });

  testWidgets('la tabla de biblioteca muestra las diez columnas', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    expect(find.byKey(const Key('library-table')), findsOneWidget);
    expect(find.bySemanticsLabel('library-table'), findsOneWidget);
    for (final id in const <String>[
      'title',
      'artist',
      'year',
      'bpm',
      'key',
      'duration',
      'date_added',
      'release_date',
      'album',
      'rating',
    ]) {
      expect(find.bySemanticsLabel('library-col-$id'), findsOneWidget);
    }
    semantics.dispose();
  });

  testWidgets('Editar metadatos envía db_track_update con los cambios', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    final finder = find.byKey(const Key('library-edit-1'));
    await tester.ensureVisible(finder);
    await tester.pumpAndSettle();
    await tester.tap(finder);
    await tester.pumpAndSettle();

    await tester.enterText(find.byKey(const Key('library-edit-year')), '1999');
    await tester.enterText(find.byKey(const Key('library-edit-key')), 'Am');
    await tester.tap(find.byKey(const Key('library-edit-save')));
    await tester.pumpAndSettle();

    final calls = fake.callsTo('db_track_update');
    expect(calls, hasLength(1));
    expect(calls.single.params?['path'], isNotEmpty);
    final changes = calls.single.params?['changes'] as Map;
    expect(
      changes.keys,
      containsAll(<String>['year', 'key', 'bpm', 'title', 'artist']),
    );
    expect(changes['year'], 1999);
    expect(changes['key'], 'Am');
    semantics.dispose();
  });

  testWidgets('db_query recibe los filtros de búsqueda y de orden', (
    tester,
  ) async {
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    await tester.enterText(
      find.byKey(const Key('library-search')),
      'Rakatakata',
    );
    await tester.pumpAndSettle();
    final column = find.byKey(const Key('library-col-bpm'));
    await tester.ensureVisible(column);
    await tester.pumpAndSettle();
    await tester.tap(column);
    await tester.pumpAndSettle();

    final calls = fake.callsTo('db_query');
    expect(calls, isNotEmpty);
    final filters = calls.last.params?['filters'] as Map;
    expect(filters, containsPair('search', 'Rakatakata'));
    expect(filters, containsPair('order_by', 'bpm'));
    expect(filters, containsPair('desc', false));
  });

  testWidgets(
    'un db_query que falla degrada a biblioteca local sin excepción',
    (tester) async {
      final fake = _FailingDbQueryBridge();
      await tester.pumpWidget(
        wrap(
          LibraryPanel(
            tracks: const <LibraryTrack>[
              LibraryTrack(title: 'Local', artist: 'DJ', bpm: 120),
            ],
            bridge: fake,
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.byKey(const Key('library-notice')), findsOneWidget);
      expect(find.textContaining('db_query no disponible'), findsOneWidget);
      expect(find.byKey(const Key('library-table')), findsOneWidget);
    },
  );

  testWidgets('Importar playlist envía youtube_import con la URL', (
    tester,
  ) async {
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(
      wrap(
        LibraryPanel(
          tracks: const <LibraryTrack>[
            LibraryTrack(title: 'Local', artist: 'DJ', bpm: 120),
          ],
          bridge: fake,
        ),
      ),
    );
    await tester.pumpAndSettle();

    final finder = find.byKey(const Key('playlist-import'));
    await tester.ensureVisible(finder);
    await tester.pumpAndSettle();
    await tester.tap(finder);
    await tester.pumpAndSettle();

    final calls = fake.callsTo('youtube_import');
    expect(calls, hasLength(1));
    expect(calls.single.params?['url'], LibraryPanel.defaultPlaylistSource);
  });

  testWidgets(
    'a 1332x819 lógicos caben juntos decks, stems, mixer y biblioteca',
    (tester) async {
      // Ventana X11 real: 2664x1638 físicos a escala 2x = 1332x819 lógicos.
      tester.view.physicalSize = const Size(2664, 1638);
      tester.view.devicePixelRatio = 2;
      addTearDown(() {
        tester.view.resetPhysicalSize();
        tester.view.resetDevicePixelRatio();
      });
      final logical = tester.view.physicalSize / tester.view.devicePixelRatio;
      expect(logical, const Size(1332, 819));

      final fake = FakeBridge(state: snapshot());
      await tester.pumpWidget(JuicyApp(bridge: fake));
      await tester.pumpAndSettle();

      expect(tester.takeException(), isNull);
      expect(find.byKey(const Key('deck-1-play')), findsOneWidget);
      expect(find.byKey(const Key('deck-2-play')), findsOneWidget);
      expect(find.byKey(const Key('stem-1-voice')), findsOneWidget);
      expect(find.byKey(const Key('stem-2-voice')), findsOneWidget);

      // Todas las zonas deben quedar dentro del viewport lógico.
      for (final key in const <String>[
        'stem-rack-1',
        'stem-rack-2',
        'mixer-section',
        'library-panel',
        'library-table',
      ]) {
        final finder = find.byKey(Key(key));
        expect(finder, findsOneWidget, reason: '$key no está en el árbol');
        final rect = tester.getRect(finder);
        expect(
          rect.top,
          greaterThanOrEqualTo(0.0),
          reason: '$key empieza fuera del viewport: $rect',
        );
        expect(
          rect.bottom,
          lessThanOrEqualTo(logical.height + 0.5),
          reason: '$key termina fuera del viewport: $rect (alto $logical)',
        );
      }

      // El mezclador no debe quedar cortado por la franja de biblioteca.
      final mixer = tester.getRect(find.byKey(const Key('mixer-section')));
      final library = tester.getRect(find.byKey(const Key('library-panel')));
      expect(
        mixer.bottom,
        lessThanOrEqualTo(library.top + 0.5),
        reason: 'mixer ($mixer) solapa la biblioteca ($library)',
      );

      // La biblioteca es generosa (~45% de la altura) y su tabla >= 180.
      expect(
        library.height,
        greaterThanOrEqualTo(320.0),
        reason: 'biblioteca demasiado baja: $library',
      );
      final table = tester.getRect(find.byKey(const Key('library-table')));
      expect(
        table.height,
        greaterThanOrEqualTo(180.0),
        reason: 'tabla de biblioteca demasiado baja: $table',
      );
    },
  );

  testWidgets('el knob de GAIN arrastrado envía set_gain', (tester) async {
    final semantics = tester.ensureSemantics();
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    expect(find.bySemanticsLabel('knob-1-gain'), findsOneWidget);
    final finder = find.byKey(const Key('knob-1-gain'));
    expect(finder, findsOneWidget);
    await tester.ensureVisible(finder);
    await tester.pumpAndSettle();
    await tester.drag(finder, const Offset(0, -40));
    await tester.pumpAndSettle();

    final calls = fake.callsTo('set_gain');
    expect(calls, hasLength(1));
    expect(calls.single.params, containsPair('deck', 1));
    expect(calls.single.params?['value'], greaterThan(0.5));
    semantics.dispose();
  });

  testWidgets('el knob de HI envía set_eq con band high', (tester) async {
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    expect(find.bySemanticsLabel('knob-1-high'), findsOneWidget);
    final finder = find.byKey(const Key('knob-1-high'));
    await tester.ensureVisible(finder);
    await tester.pumpAndSettle();
    await tester.drag(finder, const Offset(0, -40));
    await tester.pumpAndSettle();

    final calls = fake.callsTo('set_eq');
    expect(calls, hasLength(1));
    expect(calls.single.params, containsPair('deck', 1));
    expect(calls.single.params, containsPair('band', 'high'));
    expect(calls.single.params?['value'], greaterThan(0.5));
  });

  testWidgets('el knob de FILTER envía set_effect filter por canal', (
    tester,
  ) async {
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    expect(find.bySemanticsLabel('knob-2-filter'), findsOneWidget);
    final finder = find.byKey(const Key('knob-2-filter'));
    await tester.ensureVisible(finder);
    await tester.pumpAndSettle();
    await tester.drag(finder, const Offset(0, -40));
    await tester.pumpAndSettle();

    final calls = fake.callsTo('set_effect');
    expect(calls, hasLength(1));
    final params = calls.single.params!;
    expect(params, containsPair('unit', 2));
    expect(params, containsPair('effect', 'filter'));
    expect(params, containsPair('on', true));
    expect(params['value'], greaterThan(0.5));
  });

  testWidgets('doble toque resetea el AnalogKnob al valor neutro', (
    tester,
  ) async {
    final values = <double>[];
    await tester.pumpWidget(
      wrap(
        SizedBox(
          width: 80,
          height: 80,
          child: AnalogKnob(
            key: const Key('knob-reset'),
            semanticsLabel: 'knob-reset',
            value: 0.8,
            onChanged: values.add,
            onChangeEnd: values.add,
          ),
        ),
      ),
    );
    expect(find.bySemanticsLabel('knob-reset'), findsOneWidget);

    final finder = find.byKey(const Key('knob-reset'));
    await tester.tap(finder);
    await tester.pump(const Duration(milliseconds: 50));
    await tester.tap(finder);
    await tester.pumpAndSettle();

    expect(values, isNotEmpty);
    expect(values.last, 0.5);
  });

  testWidgets('el knob de VOZ envía stem_set con intensity', (tester) async {
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    expect(find.bySemanticsLabel('stem-1-voice-gain'), findsOneWidget);
    final finder = find.byKey(const Key('stem-1-voice-gain'));
    await tester.ensureVisible(finder);
    await tester.pumpAndSettle();
    await tester.drag(finder, const Offset(0, -30));
    await tester.pumpAndSettle();

    final calls = fake.callsTo('stem_set');
    expect(calls, hasLength(1));
    expect(calls.single.params, containsPair('deck', 1));
    expect(calls.single.params, containsPair('stem', 'voice'));
    expect(calls.single.params?['intensity'], greaterThan(0.5));
    expect(calls.single.params?['gain'], calls.single.params?['intensity']);
  });

  testWidgets('la búsqueda envía folder_path y search en db_query', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    final folder = find.byKey(const Key('library-tree-Tracks'));
    await tester.ensureVisible(folder);
    await tester.pumpAndSettle();
    await tester.tap(folder);
    await tester.pumpAndSettle();

    await tester.enterText(
      find.byKey(const Key('library-search')),
      'Rakatakata',
    );
    await tester.pumpAndSettle();

    final calls = fake.callsTo('db_query');
    expect(calls, isNotEmpty);
    final filters = calls.last.params?['filters'] as Map;
    expect(filters, containsPair('search', 'Rakatakata'));
    expect(
      filters,
      containsPair('folder_path', LibraryPanel.defaultImportPath),
    );
    expect(find.byKey(const Key('library-folder-chip')), findsOneWidget);
    expect(find.byKey(const Key('library-result-count')), findsOneWidget);
    semantics.dispose();
  });

  testWidgets('un daemon sin folder_path degrada filtrando en local', (
    tester,
  ) async {
    final fake = _NoFolderBridge();
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    final folder = find.byKey(const Key('library-tree-Tracks'));
    await tester.ensureVisible(folder);
    await tester.pumpAndSettle();
    await tester.tap(folder);
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
    final calls = fake.callsTo('db_query');
    expect(calls, isNotEmpty);
    final filters = calls.last.params?['filters'] as Map;
    expect(filters, isNot(containsPair('folder_path', anything)));
    expect(find.byKey(const Key('library-notice')), findsOneWidget);
    expect(
      find.textContaining('Filtro de carpeta aplicado localmente'),
      findsOneWidget,
    );
    expect(find.byKey(const Key('library-table')), findsOneWidget);
  });

  testWidgets('la búsqueda local encuentra letra y etiquetas', (tester) async {
    final fake = FakeBridge();
    await tester.pumpWidget(
      wrap(
        LibraryPanel(
          tracks: const <LibraryTrack>[
            LibraryTrack(
              title: 'Ritmo',
              artist: 'DJ',
              bpm: 120,
              lyrics: 'estribillo del sol',
              tags: 'reggaeton sunset',
            ),
          ],
          bridge: fake,
        ),
      ),
    );
    await tester.pumpAndSettle();

    await tester.enterText(
      find.byKey(const Key('library-search')),
      'estribillo',
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('library-track-1')), findsOneWidget);

    await tester.enterText(
      find.byKey(const Key('library-search')),
      'reggaeton',
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('library-track-1')), findsOneWidget);
  });

  test('el neutro de la perilla cae exactamente en el centro del arco', () {
    final angle = AnalogKnob.indicatorAngle(JuicyMetrics.neutral);
    // Arco de 270° que empieza a 0.75π: su punto medio es 1.5π (12 en punto).
    expect(angle, closeTo(1.5 * math.pi, 1e-12));
    expect(math.cos(angle), closeTo(0.0, 1e-12));
    expect(math.sin(angle), closeTo(-1.0, 1e-12));
  });

  testWidgets('mixer y crossfader arrancan neutros; el teclado mueve el knob', (
    tester,
  ) async {
    final fake = FakeBridge(state: snapshot());
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    final cross = tester.widget<Slider>(find.byKey(const Key('crossfader')));
    expect(cross.value, JuicyMetrics.neutral);
    for (final id in const <int>[1, 2]) {
      final knob = tester.widget<AnalogKnob>(find.byKey(Key('knob-$id-gain')));
      expect(knob.value, JuicyMetrics.neutral);
      expect(knob.resetValue, JuicyMetrics.neutral);
    }

    // Alternativa no gestual: foco de teclado en el knob de GAIN.
    final finder = find.byKey(const Key('knob-1-gain'));
    await tester.ensureVisible(finder);
    await tester.pumpAndSettle();
    final focusFinder = find.descendant(
      of: finder,
      matching: find.byType(Focus),
    );
    expect(focusFinder, findsOneWidget);
    final node = tester.widget<Focus>(focusFinder).focusNode;
    expect(node, isNotNull);
    node!.requestFocus();
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowUp);
    await tester.pumpAndSettle();

    final calls = fake.callsTo('set_gain');
    expect(calls, isNotEmpty);
    expect(calls.last.params?['value'], greaterThan(JuicyMetrics.neutral));
  });

  testWidgets('el probe encuentra todos los alias semánticos', (tester) async {
    final semantics = tester.ensureSemantics();
    final fake = FakeBridge(
      state: snapshot(track: 'demo.wav', track2: 'otra.wav'),
    );
    await tester.pumpWidget(wrap(DeckPage(bridge: fake)));
    await tester.pumpAndSettle();

    for (final label in const <String>[
      'deck-1-play',
      'deck-2-play',
      'deck-1-bpm',
      'deck-2-bpm',
      'crossfader',
      'deck-1-track',
      'deck-2-track',
      'bridge-status',
      'bridge-connection',
      'load-demo',
    ]) {
      expect(
        find.bySemanticsLabel(label),
        findsOneWidget,
        reason: 'falta la etiqueta $label en el árbol semántico',
      );
    }
    semantics.dispose();
  });

  testWidgets('JuicyMotion anula las animaciones con movimiento reducido', (
    tester,
  ) async {
    Duration? captured;
    await tester.pumpWidget(
      MediaQuery(
        data: const MediaQueryData(disableAnimations: true),
        child: Builder(
          builder: (context) {
            captured = JuicyMotion.of(context);
            return const SizedBox.shrink();
          },
        ),
      ),
    );
    expect(captured, Duration.zero);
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

/// Doble que simula un daemon anterior a `hotcue` para probar la degradación.
class _UnsupportedHotcueBridge extends FakeBridge {
  _UnsupportedHotcueBridge() : super(state: snapshot());

  @override
  Future<Map<String, dynamic>> send(
    String method, [
    Map<String, dynamic>? params,
  ]) async {
    if (method == 'hotcue') {
      calls.add((method: method, params: params));
      throw Exception('metodo no disponible en el daemon');
    }
    return super.send(method, params);
  }
}

/// Doble con `get_analysis` sin análisis: la UI debe caer al waveform
/// sintético sin lanzar excepciones ni mostrar avisos.
class _NullWaveformBridge extends FakeBridge {
  _NullWaveformBridge()
    : super(state: snapshot(track: <String, dynamic>{'path': '/tmp/demo.wav'}));

  @override
  Future<Map<String, dynamic>> send(
    String method, [
    Map<String, dynamic>? params,
  ]) async {
    if (method == 'get_analysis') {
      calls.add((method: method, params: params));
      return <String, dynamic>{
        'id': 'fake',
        'ok': true,
        'result': <String, dynamic>{
          'waveform': null,
          'waveform_source': null,
        },
      };
    }
    return super.send(method, params);
  }
}

/// Doble que publica 64 picos reales para ejercitar la ruta de éxito.
class _WaveformBridge extends FakeBridge {
  _WaveformBridge()
    : super(state: snapshot(track: <String, dynamic>{'path': '/tmp/demo.wav'}));

  @override
  Future<Map<String, dynamic>> send(
    String method, [
    Map<String, dynamic>? params,
  ]) async {
    if (method == 'get_analysis') {
      calls.add((method: method, params: params));
      return <String, dynamic>{
        'id': 'fake',
        'ok': true,
        'result': <String, dynamic>{
          'waveform': List<double>.generate(64, (i) => 0.1 + 0.9 * i / 63),
          'waveform_source': 'analysis',
        },
      };
    }
    return super.send(method, params);
  }
}

/// Doble que simula un daemon sin `db_query` para probar la degradación local.
class _FailingDbQueryBridge extends FakeBridge {
  _FailingDbQueryBridge() : super(state: snapshot());

  @override
  Future<Map<String, dynamic>> send(
    String method, [
    Map<String, dynamic>? params,
  ]) async {
    if (method == 'db_query') {
      calls.add((method: method, params: params));
      throw Exception('db_query no disponible en el daemon');
    }
    return super.send(method, params);
  }
}

/// Doble que rechaza `folder_path`: obliga a la UI a filtrar en local.
class _NoFolderBridge extends FakeBridge {
  _NoFolderBridge() : super(state: snapshot());

  @override
  Future<Map<String, dynamic>> send(
    String method, [
    Map<String, dynamic>? params,
  ]) async {
    final filters = params?['filters'];
    if (method == 'db_query' &&
        filters is Map &&
        filters.containsKey('folder_path')) {
      calls.add((method: method, params: params));
      throw Exception('folder_path no soportado por el daemon');
    }
    return super.send(method, params);
  }
}
