import 'package:flutter/material.dart';

class AiPanel extends StatefulWidget {
  const AiPanel({super.key});

  @override
  State<AiPanel> createState() => _AiPanelState();
}

class _AiPanelState extends State<AiPanel> {
  final TextEditingController _controller = TextEditingController();
  String _response = 'Escribe una instrucción para el asistente.';

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  void _ask() {
    final prompt = _controller.text.trim();
    if (prompt.isEmpty) return;
    setState(() {
      _response = 'juicy-ai (mock): $prompt';
    });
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
            onPressed: _ask,
            icon: const Icon(Icons.auto_awesome),
            label: const Text('Consultar'),
          ),
          const SizedBox(height: 20),
          Card(
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Text(_response),
            ),
          ),
        ],
      ),
    );
  }
}
