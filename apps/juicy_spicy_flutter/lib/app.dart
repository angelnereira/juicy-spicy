import 'package:flutter/material.dart';

import 'features/ai/ai_panel.dart';
import 'features/decks/deck_page.dart';
import 'features/effects/effects_page.dart';
import 'features/library/local_library_page.dart';
import 'features/library/ytmusic_page.dart';
import 'features/mcp/mcp_status.dart';
import 'features/mixxx/mixxx_bar.dart';
import 'features/mixxx/mixxx_views.dart';
import 'features/projects/projects_page.dart';
import 'features/samples/samples_page.dart';
import 'features/settings/settings_page.dart';
import 'services/bridge.dart';
import 'theme.dart';

class JuicyApp extends StatelessWidget {
  const JuicyApp({super.key, BridgeLike? bridge}) : _bridge = bridge;

  /// `null` usa el cliente real compartido; los tests inyectan un fake.
  final BridgeLike? _bridge;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'juicy-spicy',
      theme: JuicyTheme.dark,
      home: JuicyHomePage(bridge: _bridge ?? BridgeClient.instance),
    );
  }
}

class JuicyHomePage extends StatefulWidget {
  const JuicyHomePage({super.key, required this.bridge});

  final BridgeLike bridge;

  @override
  State<JuicyHomePage> createState() => _JuicyHomePageState();
}

class _JuicyHomePageState extends State<JuicyHomePage> {
  /// MIXER es la vista inicial, la mesa completa de dos decks.
  int _tabIndex = 3;

  /// Cuando no es null se muestra una página funcional previa (IA, MCP, …).
  String? _menuPage;

  void _selectTab(String tab) {
    setState(() {
      final index = kMixxxTabs.indexOf(tab);
      if (index >= 0) _tabIndex = index;
      _menuPage = null;
    });
  }

  void _selectMenu(String page) => setState(() => _menuPage = page);

  Widget _mixxxView() {
    return switch (kMixxxTabs[_tabIndex]) {
      'BIG LIBRARY' => BigLibraryView(bridge: widget.bridge),
      'WAVEFORMS' => WaveformsView(bridge: widget.bridge),
      '4 DECKS' => FourDecksView(bridge: widget.bridge),
      'MIXER' => DeckPage(bridge: widget.bridge),
      'EFFECTS' => EffectsPage(bridge: widget.bridge),
      'SAMPLES' => SamplesPage(bridge: widget.bridge),
      'MIC/AUX' => MicAuxPage(bridge: widget.bridge),
      _ => DeckPage(bridge: widget.bridge),
    };
  }

  /// Las pestañas funcionales ya existentes no se pierden: SETTINGS las
  /// expone en su menú y «Mesa» devuelve a la vista de mesa activa.
  Widget _menuView() {
    return switch (_menuPage!) {
      'Ajustes' => SettingsPage(bridge: widget.bridge),
      'IA' => AiPanel(bridge: widget.bridge),
      'MCP' => McpStatusPage(bridge: widget.bridge),
      'YT Music' => YtMusicPage(),
      'Biblioteca' => LocalLibraryPage(
        bridge: widget.bridge,
        onLoaded: _selectTabMixxx,
      ),
      'Proyectos' => ProjectsPage(
        bridge: widget.bridge,
        onLoaded: _selectTabMixxx,
      ),
      _ => _mixxxView(),
    };
  }

  void _selectTabMixxx() => setState(() => _menuPage = null);

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      body: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          MixxxTopBar(
            bridge: widget.bridge,
            activeTab: kMixxxTabs[_tabIndex],
            onTabSelected: _selectTab,
            onMenuSelected: _selectMenu,
          ),
          Expanded(child: _menuPage == null ? _mixxxView() : _menuView()),
        ],
      ),
    );
  }
}
