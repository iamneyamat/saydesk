/// Scan the pairing code on the PC. Closes with what it says; any other
/// QR code is named as such and scanning goes on.
library;

import 'package:flutter/material.dart';
import 'package:mobile_scanner/mobile_scanner.dart';

import '../l10n/strings.dart';
import '../protocol.dart';
import '../theme/app_theme.dart';

class QrScanScreen extends StatefulWidget {
  const QrScanScreen({super.key, required this.strings});

  final AppStrings strings;

  @override
  State<QrScanScreen> createState() => _QrScanScreenState();
}

class _QrScanScreenState extends State<QrScanScreen> {
  final _scanner = MobileScannerController(
    formats: const [BarcodeFormat.qrCode],
  );
  bool _handled = false;
  bool _wrongCode = false;

  @override
  void dispose() {
    _scanner.dispose();
    super.dispose();
  }

  void _onDetect(BarcodeCapture capture) {
    if (_handled) return;
    for (final barcode in capture.barcodes) {
      final raw = barcode.rawValue;
      final pairing = raw == null ? null : parsePairingPayload(raw);
      if (pairing != null) {
        _handled = true;
        Navigator.of(context).pop(pairing);
        return;
      }
    }
    if (!_wrongCode) setState(() => _wrongCode = true);
  }

  @override
  Widget build(BuildContext context) {
    final s = widget.strings;
    final type = Theme.of(context).textTheme;
    return Scaffold(
      appBar: AppBar(title: Text(s.scanQr)),
      body: Column(
        children: [
          Expanded(
            child: Stack(
              fit: StackFit.expand,
              children: [
                MobileScanner(
                  controller: _scanner,
                  onDetect: _onDetect,
                  errorBuilder: (context, error) => Center(
                    child: Padding(
                      padding: const EdgeInsets.all(Gap.xl),
                      child: Text(
                        s.cameraNeeded,
                        textAlign: TextAlign.center,
                        style: type.bodyLarge,
                      ),
                    ),
                  ),
                ),
                IgnorePointer(
                  child: Center(
                    child: Container(
                      width: 240,
                      height: 240,
                      decoration: BoxDecoration(
                        border: Border.all(color: Colors.white, width: 3),
                        borderRadius: BorderRadius.circular(Corner.card),
                      ),
                    ),
                  ),
                ),
              ],
            ),
          ),
          SafeArea(
            top: false,
            child: Padding(
              padding: const EdgeInsets.all(Gap.edge),
              child: Text(
                _wrongCode ? s.qrInvalid : s.qrHint,
                textAlign: TextAlign.center,
                style: type.bodyLarge!.copyWith(
                  color: _wrongCode ? context.look.dangerText : null,
                ),
              ),
            ),
          ),
        ],
      ),
    );
  }
}
