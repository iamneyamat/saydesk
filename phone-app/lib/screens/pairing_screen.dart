/// The first screen: connect to a PC by its QR code, or by typing the
/// address and the code.
library;

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../protocol.dart';
import '../state/app_controller.dart';
import '../theme/app_theme.dart';
import '../widgets/brand_widgets.dart';
import 'qr_scan_screen.dart';

class PairingScreen extends StatefulWidget {
  const PairingScreen({super.key, required this.controller});

  final AppController controller;

  @override
  State<PairingScreen> createState() => _PairingScreenState();
}

class _PairingScreenState extends State<PairingScreen> {
  final _host = TextEditingController();
  final _port = TextEditingController(text: '$defaultPcPort');
  final _code = TextEditingController();
  final _relayUrl = TextEditingController();

  ConnectionMode _mode = ConnectionMode.direct;
  bool _typing = false;
  bool _busy = false;

  /// Why the whole attempt failed.
  String? _error;

  /// What is wrong in one field, shown under it.
  String? _hostError;
  String? _codeError;
  String? _portError;
  String? _relayError;

  @override
  void dispose() {
    _host.dispose();
    _port.dispose();
    _code.dispose();
    _relayUrl.dispose();
    super.dispose();
  }

  Future<void> _scanQr() async {
    final pairing = await Navigator.of(context).push<PairingInfo>(
      MaterialPageRoute(
        builder: (_) => QrScanScreen(strings: widget.controller.strings),
      ),
    );
    if (pairing == null || !mounted) return;
    _host.text = pairing.host;
    _port.text = '${pairing.port}';
    _code.text = pairing.code;
    _relayUrl.text = pairing.relayUrl ?? '';
    setState(() => _mode = pairing.mode);
    await _connect(pairing);
  }

  Future<void> _connectTyped() async {
    final s = widget.controller.strings;
    final host = _host.text.trim();
    final code = normalizePairingCode(_code.text);
    final relayUrl = _relayUrl.text.trim();
    final port = int.tryParse(_port.text.trim());
    final isRelay = _mode == ConnectionMode.relay;

    // All mistakes at once, each under its own field.
    setState(() {
      _error = null;
      _hostError = isRelay
          ? null
          : host.isEmpty
          ? s.hostEmpty
          : isPlausibleHost(host)
          ? null
          : s.hostInvalid;
      _portError = isRelay || (port != null && port >= 1 && port <= 65535)
          ? null
          : s.badPort;
      _relayError = !isRelay
          ? null
          : relayUrl.isEmpty
          ? s.relayUrlEmpty
          : _isPlausibleRelayUrl(relayUrl)
          ? null
          : s.relayUrlInvalid;
      _codeError = code.isEmpty ? s.codeEmpty : null;
    });
    if ((_hostError ?? _portError ?? _relayError ?? _codeError) != null) {
      return;
    }

    await _connect(
      PairingInfo(
        host: isRelay ? '' : host,
        port: port ?? defaultPcPort,
        code: code,
        mode: _mode,
        relayUrl: isRelay ? relayUrl : null,
      ),
    );
  }

  static bool _isPlausibleRelayUrl(String raw) {
    final uri = Uri.tryParse(raw.contains('://') ? raw : 'https://$raw');
    return uri != null &&
        uri.host.contains('.') &&
        const {'https', 'http', 'wss', 'ws'}.contains(uri.scheme);
  }

  /// When it works the app shows its home screen by itself.
  Future<void> _connect(PairingInfo info) async {
    final s = widget.controller.strings;
    setState(() {
      _busy = true;
      _error = _hostError = _codeError = _portError = _relayError = null;
    });
    final result = await widget.controller.tryPair(info);
    if (!mounted) return;
    setState(() {
      _busy = false;
      _error = switch (result) {
        PairResult.ok => null,
        PairResult.authFailed => s.codeDidNotMatch,
        PairResult.relayNotReady => s.noRelay,
        PairResult.connectFailed => s.connectFailed,
        PairResult.pcOffline => s.pcOfflinePair,
      };
    });
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.controller,
    builder: (context, _) {
      final s = widget.controller.strings;
      final c = context.look;
      final type = Theme.of(context).textTheme;
      return Scaffold(
        body: SafeArea(
          child: ListView(
            padding: const EdgeInsets.fromLTRB(
              Gap.edge,
              Gap.xxl,
              Gap.edge,
              Gap.xxl,
            ),
            children: [
              const Align(
                alignment: Alignment.centerLeft,
                // The sign has 4 of air inside its square: the bubble
                // itself stands on the line of the words.
                child: Mark(size: 48, flush: true),
              ),
              const SizedBox(height: Gap.xl),
              Text(s.pairTitle, style: type.headlineSmall),
              const SizedBox(height: Gap.s),
              Text(s.pairIntro, style: type.bodyLarge!.copyWith(color: c.dim)),
              const SizedBox(height: Gap.xl),
              FilledButton.icon(
                onPressed: _busy ? null : _scanQr,
                icon: const Icon(Icons.qr_code_scanner),
                label: Text(_busy && !_typing ? s.connecting : s.scanQr),
              ),
              const SizedBox(height: Gap.s),
              if (!_typing)
                TextButton(
                  onPressed: _busy
                      ? null
                      : () => setState(() => _typing = true),
                  child: Text(s.orManual),
                ),
              if (_error != null) _errorText(type, c),
              if (_typing) ..._form(),
            ],
          ),
        ),
      );
    },
  );

  Widget _errorText(TextTheme type, Look c) => Padding(
    padding: const EdgeInsets.symmetric(vertical: Gap.m),
    child: Semantics(
      liveRegion: true,
      child: Text(
        _error!,
        style: type.bodyMedium!.copyWith(color: c.dangerText),
      ),
    ),
  );

  List<Widget> _form() {
    final s = widget.controller.strings;
    final relay = _mode == ConnectionMode.relay;
    return [
      const SizedBox(height: Gap.l),
      SegmentedButton<ConnectionMode>(
        showSelectedIcon: false,
        segments: [
          ButtonSegment(value: ConnectionMode.direct, label: Text(s.sameWifi)),
          ButtonSegment(
            value: ConnectionMode.relay,
            label: Text(s.fromAnywhere),
          ),
        ],
        selected: {_mode},
        onSelectionChanged: _busy
            ? null
            : (chosen) => setState(() => _mode = chosen.first),
      ),
      const SizedBox(height: Gap.l),
      if (relay)
        TextField(
          controller: _relayUrl,
          keyboardType: TextInputType.url,
          autocorrect: false,
          onChanged: (_) => setState(() => _relayError = null),
          decoration: InputDecoration(
            labelText: s.relayUrlLabel,
            helperText: s.relayUrlHelper,
            errorText: _relayError,
          ),
        )
      else
        TextField(
          controller: _host,
          keyboardType: TextInputType.url,
          autocorrect: false,
          onChanged: (_) => setState(() => _hostError = null),
          decoration: InputDecoration(
            labelText: s.hostLabel,
            hintText: '192.168.0.130',
            helperText: s.hostHelper,
            errorText: _hostError,
          ),
        ),
      const SizedBox(height: Gap.l),
      TextField(
        controller: _code,
        // The code has letters too, so no number pad.
        keyboardType: TextInputType.text,
        textCapitalization: TextCapitalization.characters,
        autocorrect: false,
        onChanged: (_) => setState(() => _codeError = null),
        decoration: InputDecoration(
          labelText: s.codeLabel,
          helperText: s.codeHelper,
          errorText: _codeError,
        ),
      ),
      if (!relay) ...[
        const SizedBox(height: Gap.l),
        TextField(
          controller: _port,
          keyboardType: TextInputType.number,
          inputFormatters: [FilteringTextInputFormatter.digitsOnly],
          onChanged: (_) => setState(() => _portError = null),
          decoration: InputDecoration(
            labelText: s.portLabel,
            errorText: _portError,
          ),
        ),
      ],
      const SizedBox(height: Gap.xl),
      OutlinedButton(
        onPressed: _busy ? null : _connectTyped,
        child: Text(_busy ? s.connecting : s.connect),
      ),
    ];
  }
}
