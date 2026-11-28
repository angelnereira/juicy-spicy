import 'package:flutter/material.dart';

const List<(String, String)> kMcpTools = [
  ('juicy.status', 'Estado de decks y audio'),
  ('juicy.deck.set_bpm', 'Ajusta BPM de un deck'),
  ('juicy.ai.complete', 'Completa un prompt con IA'),
];

class McpStatusPage extends StatelessWidget {
  const McpStatusPage({super.key});

  @override
  Widget build(BuildContext context) {
    return ListView(
      padding: const EdgeInsets.all(16),
      children: [
        Card(
          child: ListTile(
            leading: const Icon(Icons.check_circle, color: Colors.greenAccent),
            title: const Text('Servidor MCP'),
            subtitle: const Text('juicy-mcp · JSON-RPC por stdio'),
          ),
        ),
        const SizedBox(height: 12),
        Text('Herramientas', style: Theme.of(context).textTheme.titleMedium),
        for (final tool in kMcpTools)
          ListTile(
            leading: const Icon(Icons.terminal),
            title: Text(tool.$1),
            subtitle: Text(tool.$2),
          ),
      ],
    );
  }
}
