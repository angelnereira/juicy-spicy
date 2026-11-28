import 'dart:async';

import 'package:flutter/material.dart';

import '../../services/bridge.dart';

/// Pestaña de ajustes del puente y preferencias locales.
///
/// La persistencia la hace el daemon Rust: esta vista solo refleja el estado
/// que devuelve `settings_get` y envía `settings_set` al pulsar «Guardar».
/// El estado de OAuth se resume a «configurado / no configurado»; nunca se
/// leen ni se muestran tokens.
class SettingsPage extends StatefulWidget {
  SettingsPage({super.key, BridgeLike? bridge})
      : bridge = bridge ?? BridgeClient.instance;

  final BridgeLike bridge;

  @override
  State<SettingsPage> createState() => _SettingsPageState();
}

class _SettingsPageState extends State<SettingsPage> {
  final TextEditingController _host = TextEditingController(text: '127.0.0.1');
  final TextEditingController _port = TextEditingController(text: '8787');
  final TextEditingController _latency = TextEditingController(text: '0');
  final TextEditingController _lastProject = TextEditingController(
    text: 'projects/juicy-spicy.jsmx',
  );

  StreamSubscription<bool>? _connectionSub;
  bool _oauthConfigured = false;
  String? _message;
  bool _loading = true;

  @override
  void initState() {
    super.initState();
    _connectionSub = widget.bridge.connectionChanges.listen((_) {
      if (mounted) setState(() {});
    });
    unawaited(widget.bridge.connect());
    unawaited(_load());
  }

  @override
  void dispose() {
    _connectionSub?.cancel();
    _host.dispose();
    _port.dispose();
    _latency.dispose();
    _lastProject.dispose();
    super.dispose();
  }

  /// Pide el estado actual al daemon. Si no responde se conservan los valores
  /// prefijados y se avisa, sin bloquear la edición.
  Future<void> _load() async {
    try {
      final response = await widget.bridge.send('settings_get');
      if (!mounted) return;
      final result = response['result'];
      if (result is Map) {
        _apply(Map<String, dynamic>.from(result));
      }
      setState(() {
        _loading = false;
        _message = null;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _loading = false;
        _message = 'No se pudo leer la configuración del daemon: $error';
      });
    }
  }

  void _apply(Map<String, dynamic> result) {
    void setField(TextEditingController controller, Object? value) {
      if (value != null) controller.text = value.toString();
    }

    setField(_host, result['host'] ?? result['bridge_host']);
    setField(_port, result['port'] ?? result['bridge_port']);
    setField(
      _latency,
      result['audio_latency_ms'] ?? result['latency_ms'] ?? result['latency'],
    );
    setField(
      _lastProject,
      result['last_project'] ?? result['lastProject'],
    );

    // Solo un booleano: jamás se interpolan credenciales ni tokens.
    Object? configured;
    final oauth = result['youtube_oauth'];
    if (oauth is Map) {
      configured = oauth['configured'] ?? oauth['is_configured'];
    }
    configured ??= result['youtube_oauth_configured'];
    if (configured is bool) {
      _oauthConfigured = configured;
    } else if (configured is num) {
      _oauthConfigured = configured != 0;
    } else if (configured is String) {
      _oauthConfigured = configured.toLowerCase() == 'true';
    }
  }

  Future<void> _save() async {
    final port = int.tryParse(_port.text.trim());
    final latency = int.tryParse(_latency.text.trim());
    if (port == null || latency == null) {
      setState(() => _message = 'Puerto y latencia deben ser números enteros.');
      return;
    }

    // Se envían ambos nombres: el struct Rust usa `bridge_host`/`bridge_port`
    // y `host`/`port` se conservan como alias legibles para el protocolo.
    final host = _host.text.trim();
    final params = <String, dynamic>{
      'host': host,
      'bridge_host': host,
      'port': port,
      'bridge_port': port,
      'audio_latency_ms': latency,
      'last_project': _lastProject.text.trim(),
    };

    try {
      await widget.bridge.send('settings_set', params);
      if (!mounted) return;
      setState(() => _message = 'Configuración enviada; el daemon la persistió.');
    } catch (error) {
      if (!mounted) return;
      setState(() => _message = 'No se pudo guardar la configuración: $error');
    }
  }

  Widget _field({
    required String label,
    required String semanticLabel,
    required String fieldKey,
    required TextEditingController controller,
    TextInputType keyboardType = TextInputType.text,
    IconData icon = Icons.tune,
  }) {
    return Semantics(
      label: semanticLabel,
      container: true,
      child: TextField(
        key: Key(fieldKey),
        controller: controller,
        keyboardType: keyboardType,
        decoration: InputDecoration(
          labelText: label,
          border: const OutlineInputBorder(),
          prefixIcon: Icon(icon),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final connected = widget.bridge.connected;

    return ListView(
      padding: const EdgeInsets.all(16),
      children: [
        Text('Ajustes', style: Theme.of(context).textTheme.titleLarge),
        const SizedBox(height: 4),
        Semantics(
          label: 'settings-connection',
          container: true,
          child: Text(
            connected ? 'Bridge conectado' : 'Bridge sin conexión',
            key: const Key('settings-connection'),
            style: TextStyle(
              color: connected ? colors.primary : colors.error,
            ),
          ),
        ),
        const SizedBox(height: 16),
        Card(
          child: Padding(
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Text('Puente', style: Theme.of(context).textTheme.titleMedium),
                const SizedBox(height: 12),
                _field(
                  label: 'Host del bridge',
                  semanticLabel: 'settings-host',
                  fieldKey: 'settings-host-field',
                  controller: _host,
                  icon: Icons.dns_outlined,
                ),
                const SizedBox(height: 12),
                _field(
                  label: 'Puerto del bridge',
                  semanticLabel: 'settings-port',
                  fieldKey: 'settings-port-field',
                  controller: _port,
                  keyboardType: TextInputType.number,
                  icon: Icons.numbers_outlined,
                ),
                const SizedBox(height: 12),
                _field(
                  label: 'Latencia de audio (ms)',
                  semanticLabel: 'settings-latency',
                  fieldKey: 'settings-latency-field',
                  controller: _latency,
                  keyboardType: TextInputType.number,
                  icon: Icons.speed_outlined,
                ),
                const SizedBox(height: 12),
                _field(
                  label: 'Último proyecto',
                  semanticLabel: 'settings-last-project',
                  fieldKey: 'settings-last-project-field',
                  controller: _lastProject,
                  icon: Icons.folder_open_outlined,
                ),
              ],
            ),
          ),
        ),
        const SizedBox(height: 12),
        Semantics(
          label: 'settings-save',
          button: true,
          child: FilledButton.icon(
            key: const Key('settings-save'),
            onPressed: () => unawaited(_save()),
            icon: const Icon(Icons.save_outlined),
            label: const Text('Guardar'),
          ),
        ),
        const SizedBox(height: 12),
        Card(
          child: Padding(
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text('Integraciones',
                    style: Theme.of(context).textTheme.titleMedium),
                const SizedBox(height: 8),
                Semantics(
                  label: 'settings-oauth',
                  container: true,
                  child: ListTile(
                    key: const Key('settings-oauth'),
                    leading: Icon(
                      _oauthConfigured ? Icons.check_circle_outline : Icons.cancel_outlined,
                      color: _oauthConfigured ? colors.primary : colors.outline,
                    ),
                    title: const Text('OAuth de YouTube'),
                    subtitle: Text(
                      _oauthConfigured ? 'configurado' : 'no configurado',
                    ),
                  ),
                ),
                Text(
                  'Solo se muestra si hay credenciales; nunca sus valores.',
                  style: Theme.of(context).textTheme.bodySmall,
                ),
              ],
            ),
          ),
        ),
        if (_message != null) ...[
          const SizedBox(height: 12),
          Text(
            _message!,
            key: const Key('settings-message'),
            style: TextStyle(color: colors.error),
          ),
        ],
        if (_loading) ...[
          const SizedBox(height: 12),
          const LinearProgressIndicator(),
        ],
      ],
    );
  }
}
