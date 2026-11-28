import 'dart:async';

import 'package:flutter/material.dart';

import '../../services/bridge.dart';

class AiPanel extends StatefulWidget {
  AiPanel({super.key, BridgeLike? bridge})
      : bridge = bridge ?? BridgeClient.instance;

  /// Mismo cliente que usan Decks y MCP.
  final BridgeLike bridge;

  @override
  State<AiPanel> createState() => _AiPanelState();
}

class _AiPanelState extends State<AiPanel> {
  final TextEditingController _controller = TextEditingController();
  StreamSubscription<BridgeState>? _stateSub;
  StreamSubscription<bool>? _connectionSub;
  BridgeState? _state;
  String _response = 'Escribe una instrucción para el asistente.';

  @override
  void initState() {
    super.initState();
    _state = widget.bridge.state;
    _stateSub = widget.bridge.states.listen((state) {
      if (mounted) setState(() => _state = state);
    });
    _connectionSub = widget.bridge.connectionChanges.listen((_) {
      if (mounted) setState(() {});
    });
    unawaited(widget.bridge.connect());
  }

  @override
  void dispose() {
    _stateSub?.cancel();
    _connectionSub?.cancel();
    _controller.dispose();
    super.dispose();
  }

  /// Traduce instrucciones locales simples a comandos del contrato del daemon.
  (String, Map<String, dynamic>)? _commandFrom(String prompt) {
    final lower = prompt.toLowerCase();
    final deckMatch = RegExp(r'deck\s*(\d+)').firstMatch(lower);
    final deck = deckMatch != null ? int.tryParse(deckMatch.group(1)!) ?? 1 : 1;

    if (lower.contains('play') || lower.contains('reproduc')) {
      return ('play', <String, dynamic>{'deck': deck});
    }
    if (lower.contains('pause') || lower.contains('pausa')) {
      return ('pause', <String, dynamic>{'deck': deck});
    }
    final bpmMatch = RegExp(r'(\d{2,3})\s*bpm').firstMatch(lower);
    if (bpmMatch != null) {
      final bpm = double.tryParse(bpmMatch.group(1)!);
      if (bpm != null) {
        return ('set_bpm', <String, dynamic>{'deck': deck, 'bpm': bpm});
      }
    }
    return null;
  }

  Future<void> _ask() async {
    final prompt = _controller.text.trim();
    if (prompt.isEmpty) return;

    final command = _commandFrom(prompt);
    if (command == null) {
      setState(() => _response = 'juicy-ai (mock): $prompt');
      return;
    }

    try {
      await widget.bridge.send(command.$1, command.$2);
      if (!mounted) return;
      setState(() => _response = 'juicy-ai: ${command.$1} enviado al bridge.');
    } catch (error) {
      if (!mounted) return;
      setState(() => _response = 'juicy-ai: falló ${command.$1} ($error)');
    }
  }

  String _bridgeSummary() {
    final decks = _state?['decks'];
    final count = decks is List ? decks.length : 0;
    final audio = _state?['audio'] ?? 'desconocido';
    return 'Bridge: ${widget.bridge.connected ? 'conectado' : 'sin conexión'} · '
        '$count decks · audio: $audio';
  }

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.all(16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          TextField(
            controller: _controller,
            decoration: const InputDecoration(
              labelText: 'Prompt',
              border: OutlineInputBorder(),
            ),
          ),
          const SizedBox(height: 12),
          FilledButton.icon(
            onPressed: () => unawaited(_ask()),
            icon: const Icon(Icons.auto_awesome),
            label: const Text('Consultar'),
          ),
          const SizedBox(height: 20),
          Card(
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    'Contexto en vivo',
                    style: Theme.of(context).textTheme.titleSmall,
                  ),
                  const SizedBox(height: 8),
                  Text(
                    _bridgeSummary(),
                    key: const Key('ai-bridge-summary'),
                  ),
                  const SizedBox(height: 12),
                  Text(_response),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }
}
