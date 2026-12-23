/// প্রথমবার PC-র সঙ্গে connect করা: QR scan, অথবা নিজে IP আর code বসানো।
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
  final TextEditingController _host = TextEditingController();
  final TextEditingController _port = TextEditingController(
    text: '$defaultPcPort',
  );
  final TextEditingController _code = TextEditingController();
  final TextEditingController _relayUrl = TextEditingController();

  /// কোন পথে connect হবে: একই Wi-Fi সরাসরি, নাকি বাইরে থেকে relay।
  ConnectionMode _mode = ConnectionMode.direct;
  bool _busy = false;

  /// পুরো চেষ্টাটা ব্যর্থ হলে (connect হলো না / code মিলল না) তার খবর।
  String? _error;

  /// কোন ঘরে কী ভুল, সেটা ওই ঘরের নিচেই দেখানো হয়।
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

  Future<void> _connectManual() async {
    final s = widget.controller.strings;
    final host = _host.text.trim();
    final code = normalizePairingCode(_code.text);
    final relayUrl = _relayUrl.text.trim();
    final port = int.tryParse(_port.text.trim());
    final isRelay = _mode == ConnectionMode.relay;

    // কোন ঘরে কী সমস্যা, আলাদা করে ওই ঘরের নিচে বলা হয়।
    // একসঙ্গে সব ভুল দেখানো হয়, একটা একটা করে না।
    final hostError = isRelay
        ? null
        : (host.isEmpty
              ? s.hostEmpty
              : (!isPlausibleHost(host) ? s.hostInvalid : null));
    final relayError = !isRelay
        ? null
        : (relayUrl.isEmpty
              ? s.relayUrlEmpty
              : (!_isPlausibleRelayUrl(relayUrl) ? s.relayUrlInvalid : null));
    final codeError = code.isEmpty ? s.codeEmpty : null;
    final portError = isRelay
        ? null
        : ((port == null || port < 1 || port > 65535) ? s.badPort : null);
    setState(() {
      _hostError = hostError;
      _codeError = codeError;
      _portError = portError;
      _relayError = relayError;
      _error = null;
    });
    if (hostError != null ||
        codeError != null ||
        portError != null ||
        relayError != null) {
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

  bool _isPlausibleRelayUrl(String raw) {
    var text = raw.trim();
    if (!text.contains('://')) text = 'https://$text';
    final uri = Uri.tryParse(text);
    return uri != null &&
        uri.host.contains('.') &&
        (uri.scheme == 'https' ||
            uri.scheme == 'http' ||
            uri.scheme == 'wss' ||
            uri.scheme == 'ws');
  }

  Future<void> _connect(PairingInfo info) async {
    final s = widget.controller.strings;
    setState(() {
      _busy = true;
      _error = null;
      _hostError = null;
      _codeError = null;
      _portError = null;
      _relayError = null;
    });
    final result = await widget.controller.tryPair(info);
    if (!mounted) return;
    setState(() {
      _busy = false;
      _error = switch (result) {
        PairResult.ok => null,
        PairResult.authFailed => s.authFailed,
        PairResult.relayNotReady => s.relayNote,
        PairResult.connectFailed => s.connectFailed,
        PairResult.pcOffline => s.pcOfflinePair,
      };
    });
    // সফল হলে app নিজেই home screen-এ চলে যাবে, pairing মনে রাখা হয়েছে।
  }

  @override
  Widget build(BuildContext context) {
    final controller = widget.controller;
    return ListenableBuilder(
      listenable: controller,
      builder: (context, _) {
        final s = controller.strings;
        return Scaffold(
          body: AmbientBackground(
            child: SafeArea(
              child: SingleChildScrollView(
                padding: const EdgeInsets.fromLTRB(20, 24, 20, 32),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    // Onboarding hero: the mascot introduces itself.
                    const Center(child: Mascot(size: 96)),
                    const SizedBox(height: 8),
                    const Center(child: SayDeskWordmark(fontSize: 28)),
                    const SizedBox(height: 24),
                    Text(
                      s.pairTitle,
                      style: Theme.of(context).textTheme.headlineSmall,
                    ),
                    const SizedBox(height: 8),
                    Text(
                      s.pairIntro,
                      style: const TextStyle(
                        color: SayDeskColors.textSecondary,
                        fontSize: 14,
                        height: 1.5,
                      ),
                    ),
                    const SizedBox(height: 24),
                    // QR scan-ই সবচেয়ে সহজ পথ, তাই সেটাই আগে আর বড় করে।
                    GlassCard(
                      accentBorder: true,
                      padding: const EdgeInsets.all(16),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          Row(
                            children: [
                              const IconChip(icon: Icons.qr_code_2),
                              const SizedBox(width: 12),
                              Expanded(
                                child: Text(
                                  s.qrEasiest,
                                  style: const TextStyle(
                                    fontSize: 16,
                                    fontWeight: FontWeight.w600,
                                  ),
                                ),
                              ),
                            ],
                          ),
                          const SizedBox(height: 12),
                          Text(
                            s.qrEasiestNote,
                            style: const TextStyle(
                              color: SayDeskColors.textSecondary,
                              height: 1.45,
                            ),
                          ),
                          const SizedBox(height: 16),
                          GradientButton(
                            onPressed: _busy ? null : _scanQr,
                            icon: Icons.qr_code_scanner,
                            label: s.scanQr,
                          ),
                        ],
                      ),
                    ),
                    const SizedBox(height: 24),
                    Row(
                      children: [
                        const Expanded(child: Divider()),
                        Padding(
                          padding: const EdgeInsets.symmetric(horizontal: 12),
                          child: Text(
                            s.orManual,
                            style: const TextStyle(
                              color: SayDeskColors.textSecondary,
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                        ),
                        const Expanded(child: Divider()),
                      ],
                    ),
                    const SizedBox(height: 24),
                    GlassCard(
                      padding: const EdgeInsets.all(16),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          SegmentedButton<ConnectionMode>(
                            segments: [
                              ButtonSegment(
                                value: ConnectionMode.direct,
                                icon: const Icon(Icons.wifi_outlined),
                                label: Text(s.modeDirect),
                              ),
                              ButtonSegment(
                                value: ConnectionMode.relay,
                                icon: const Icon(Icons.cloud_outlined),
                                label: Text(s.modeRelay),
                              ),
                            ],
                            selected: {_mode},
                            onSelectionChanged: _busy
                                ? null
                                : (selection) =>
                                      setState(() => _mode = selection.first),
                            showSelectedIcon: false,
                          ),
                          const SizedBox(height: 16),
                          if (_mode == ConnectionMode.relay)
                            TextField(
                              controller: _relayUrl,
                              keyboardType: TextInputType.url,
                              autocorrect: false,
                              onChanged: (_) {
                                if (_relayError != null) {
                                  setState(() => _relayError = null);
                                }
                              },
                              decoration: InputDecoration(
                                labelText: s.relayUrlLabel,
                                hintText: 'https://remote-pc-agent-signaling.ACCOUNT.workers.dev',
                                helperText: s.relayUrlHelper,
                                errorText: _relayError,
                                prefixIcon: const Icon(Icons.cloud_outlined),
                              ),
                            )
                          else
                            TextField(
                              controller: _host,
                              keyboardType: TextInputType.url,
                              autocorrect: false,
                              onChanged: (_) {
                                if (_hostError != null) {
                                  setState(() => _hostError = null);
                                }
                              },
                              decoration: InputDecoration(
                                labelText: s.hostLabel,
                                hintText: '192.168.0.130',
                                helperText: s.hostHelper,
                                errorText: _hostError,
                                prefixIcon: const Icon(Icons.wifi_outlined),
                              ),
                            ),
                          const SizedBox(height: 16),
                          Row(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              Expanded(
                                flex: 2,
                                child: TextField(
                                  controller: _code,
                                  // The code has letters, not only
                                  // digits: a number pad made manual
                                  // pairing impossible to type.
                                  keyboardType: TextInputType.text,
                                  textCapitalization:
                                      TextCapitalization.characters,
                                  autocorrect: false,
                                  onChanged: (_) {
                                    if (_codeError != null) {
                                      setState(() => _codeError = null);
                                    }
                                  },
                                  decoration: InputDecoration(
                                    labelText: s.codeLabel,
                                    hintText: s.codeHint,
                                    helperText: _mode == ConnectionMode.relay
                                        ? s.relayCodeHelper
                                        : s.codeHelper,
                                    errorText: _codeError,
                                    prefixIcon: const Icon(Icons.pin_outlined),
                                  ),
                                ),
                              ),
                              if (_mode == ConnectionMode.direct) ...[
                                const SizedBox(width: 12),
                                Expanded(
                                  child: TextField(
                                    controller: _port,
                                    keyboardType: TextInputType.number,
                                    inputFormatters: [
                                      FilteringTextInputFormatter.digitsOnly,
                                    ],
                                    onChanged: (_) {
                                      if (_portError != null) {
                                        setState(() => _portError = null);
                                      }
                                    },
                                    decoration: InputDecoration(
                                      labelText: s.portLabel,
                                      helperText: s.portHelper,
                                      errorText: _portError,
                                    ),
                                  ),
                                ),
                              ],
                            ],
                          ),
                          if (_error != null) ...[
                            const SizedBox(height: 16),
                            Row(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              children: [
                                const Icon(
                                  Icons.error_outline,
                                  color: Color(0xFFFCA5A5),
                                  size: 20,
                                ),
                                const SizedBox(width: 8),
                                Expanded(
                                  child: Text(
                                    _error!,
                                    style: const TextStyle(
                                      color: Color(0xFFFCA5A5),
                                      fontWeight: FontWeight.w600,
                                      height: 1.4,
                                    ),
                                  ),
                                ),
                              ],
                            ),
                          ],
                          const SizedBox(height: 24),
                          GradientButton(
                            onPressed: _busy ? null : _connectManual,
                            busy: _busy,
                            icon: Icons.link_outlined,
                            label: _busy ? s.connectingButton : s.connectButton,
                          ),
                        ],
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
        );
      },
    );
  }
}
