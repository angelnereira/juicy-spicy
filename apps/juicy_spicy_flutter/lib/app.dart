import 'package:flutter/material.dart';

import 'features/ai/ai_panel.dart';
import 'features/decks/deck_page.dart';
import 'features/mcp/mcp_status.dart';
import 'theme.dart';

class JuicyApp extends StatelessWidget {
  const JuicyApp({super.key});

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'juicy-spicy',
      theme: JuicyTheme.dark,
      home: const JuicyHomePage(),
    );
  }
}

class JuicyHomePage extends StatefulWidget {
  const JuicyHomePage({super.key});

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
        children: const [DeckPage(), AiPanel(), McpStatusPage()],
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
        ],
      ),
    );
  }
}
