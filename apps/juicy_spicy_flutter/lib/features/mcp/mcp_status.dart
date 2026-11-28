import 'dart:async';

import 'package:flutter/material.dart';

import '../../services/bridge.dart';

const List<(String, String)> kMcpTools = [
  ('juicy.status', 'Estado de decks y audio'),
  ('juicy.deck.set_bpm', 'Ajusta BPM de un deck'),
  ('juicy.deck.play', 'Reproduce un deck'),
  ('juicy.deck.load_track', 'Carga una pista en un deck'),
  ('juicy.ai.complete', 'Completa un prompt con IA'),
];

class McpStatusPage extends StatefulWidget {
  McpStatusPage({super.key, BridgeLike? bridge})
      : bridge = bridge ?? BridgeClient.instance;

  /// Mismo cliente que usan Decks e IA.
  final BridgeLike bridge;

  @override
  State<McpStatusPage> createState() => _McpStatusPageState();
}

class _McpStatusPageState extends State<McpStatusPage> {
  StreamSubscription<bool>? _connectionSub;

  @override
  void initState() {
    super.initState();
    _connectionSub = widget.bridge.connectionChanges.listen((_) {
      if (mounted) setState(() {});
    });
    unawaited(widget.bridge.connect());
  }

  @override
  void dispose() {
    _connectionSub?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final connected = widget.bridge.connected;

    return ListView(
      padding: const EdgeInsets.all(16),
      children: [
        Card(
          child: ListTile(
            leading: Icon(
              connected ? Icons.check_circle : Icons.cloud_off,
              color: connected ? colors.primary : colors.error,
            ),
            title: const Text('Servidor MCP'),
            subtitle: Text(
              connected
                  ? 'juicy-mcp · JSON-RPC por stdio · bridge activo'
                  : 'juicy-mcp · JSON-RPC por stdio · bridge sin conexión',
            ),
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
