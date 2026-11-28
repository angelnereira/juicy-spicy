import 'package:flutter/material.dart';

import 'features/ai/ai_panel.dart';
import 'features/decks/deck_page.dart';
import 'features/library/local_library_page.dart';
import 'features/library/ytmusic_page.dart';
import 'features/mcp/mcp_status.dart';
import 'features/projects/projects_page.dart';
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
  int _selected = 0;

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        title: const Text('juicy-spicy'),
        actions: const [
          Padding(
            padding: EdgeInsets.symmetric(horizontal: 16),
            child: Icon(Icons.local_fire_department),
          ),
        ],
      ),
      body: IndexedStack(
        index: _selected,
        children: [
          DeckPage(bridge: widget.bridge),
          AiPanel(bridge: widget.bridge),
          McpStatusPage(bridge: widget.bridge),
          YtMusicPage(),
          SettingsPage(bridge: widget.bridge),
          LocalLibraryPage(
            bridge: widget.bridge,
            onLoaded: () => setState(() => _selected = 0),
          ),
          ProjectsPage(
            bridge: widget.bridge,
            onLoaded: () => setState(() => _selected = 0),
          ),
        ],
      ),
      bottomNavigationBar: NavigationBar(
        selectedIndex: _selected,
        onDestinationSelected: (index) => setState(() => _selected = index),
        destinations: const [
          NavigationDestination(
            icon: Icon(Icons.audiotrack_outlined),
            selectedIcon: Icon(Icons.audiotrack),
            label: 'Decks',
          ),
          NavigationDestination(
            icon: Icon(Icons.auto_awesome_outlined),
            selectedIcon: Icon(Icons.auto_awesome),
            label: 'IA',
          ),
          NavigationDestination(
            icon: Icon(Icons.hub_outlined),
            selectedIcon: Icon(Icons.hub),
            label: 'MCP',
          ),
          const NavigationDestination(
            icon: Icon(Icons.music_note_outlined),
            selectedIcon: Icon(Icons.music_note),
            label: 'YT Music',
          ),
          const NavigationDestination(
            icon: Icon(Icons.settings_outlined),
            selectedIcon: Icon(Icons.settings),
            label: 'Ajustes',
          ),
          const NavigationDestination(
            icon: Icon(Icons.library_music_outlined),
            selectedIcon: Icon(Icons.library_music),
            label: 'Biblioteca',
          ),
          const NavigationDestination(
            icon: Icon(Icons.folder_open_outlined),
            selectedIcon: Icon(Icons.folder_open),
            label: 'Proyectos',
          ),
        ],
      ),
    );
  }
}
