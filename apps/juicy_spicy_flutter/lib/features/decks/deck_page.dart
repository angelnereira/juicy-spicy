import 'package:flutter/material.dart';

class DeckPage extends StatefulWidget {
  const DeckPage({super.key});

  @override
  State<DeckPage> createState() => _DeckPageState();
}

class _DeckPageState extends State<DeckPage> {
  double _bpm = 128;

  @override
  Widget build(BuildContext context) {
    return ListView(
      padding: const EdgeInsets.all(16),
      children: [
        Card(
          child: Padding(
            padding: const EdgeInsets.all(20),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text('Deck 1', style: Theme.of(context).textTheme.headlineSmall),
                const SizedBox(height: 12),
                Container(
                  height: 72,
                  decoration: BoxDecoration(
                    borderRadius: BorderRadius.circular(12),
                    gradient: const LinearGradient(
                      colors: [Color(0xFFFF5A36), Color(0xFFFFD84D)],
                    ),
                  ),
                ),
                const SizedBox(height: 12),
                Text('${_bpm.round()} BPM'),
                Slider(
                  value: _bpm,
                  min: 60,
                  max: 200,
                  onChanged: (value) => setState(() => _bpm = value),
                ),
                Row(
                  children: [
                    FilledButton.icon(
                      onPressed: () {},
                      icon: const Icon(Icons.play_arrow),
                      label: const Text('Play'),
                    ),
                    const SizedBox(width: 12),
                    OutlinedButton.icon(
                      onPressed: () {},
                      icon: const Icon(Icons.flash_on),
                      label: const Text('Cue'),
                    ),
                  ],
                ),
              ],
            ),
          ),
        ),
        const SizedBox(height: 12),
        Card(
          child: ListTile(
            leading: const Icon(Icons.graphic_eq),
            title: const Text('Deck 2'),
            subtitle: const Text('Listo para asignar controlador'),
            trailing: TextButton(
              onPressed: () {},
              child: const Text('Cargar pista'),
            ),
          ),
        ),
      ],
    );
  }
}
