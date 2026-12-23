/// PC-র screen-এর pairing QR code scan করা।
///
/// Scan হয়ে গেলে pairing তথ্য ফেরত দিয়ে screen বন্ধ হয়।
/// SayDesk-এর QR না হলে সেটা জানিয়ে আবার scan করতে দেয়।
library;

import 'package:flutter/material.dart';
import 'package:mobile_scanner/mobile_scanner.dart';

import '../l10n/strings.dart';
import '../protocol.dart';
import '../theme/app_theme.dart';
import '../widgets/brand_widgets.dart';

class QrScanScreen extends StatefulWidget {
  const QrScanScreen({super.key, required this.strings});

  final AppStrings strings;

  @override
  State<QrScanScreen> createState() => _QrScanScreenState();
}

class _QrScanScreenState extends State<QrScanScreen> {
  final MobileScannerController _scanner = MobileScannerController(
    formats: const [BarcodeFormat.qrCode],
  );
  bool _handled = false;
  bool _showInvalid = false;

  @override
  void dispose() {
    _scanner.dispose();
    super.dispose();
  }

  void _onDetect(BarcodeCapture capture) {
    if (_handled) return;
    for (final barcode in capture.barcodes) {
      final raw = barcode.rawValue;
      if (raw == null) continue;
      final pairing = parsePairingPayload(raw);
      if (pairing != null) {
        _handled = true;
        Navigator.of(context).pop(pairing);
        return;
      }
    }
    if (!_showInvalid) {
      setState(() => _showInvalid = true);
    }
  }

  @override
  Widget build(BuildContext context) {
    final s = widget.strings;
    return Scaffold(
      appBar: AppBar(
        title: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            const Mascot(size: 30),
            const SizedBox(width: 8),
            Text(s.qrTitle),
          ],
        ),
      ),
      body: Column(
        children: [
          Expanded(
            child: Stack(
              fit: StackFit.expand,
              children: [
                MobileScanner(
                  controller: _scanner,
                  onDetect: _onDetect,
                  errorBuilder: (context, error) {
                    return Center(
                      child: Padding(
                        padding: const EdgeInsets.all(24),
                        child: Text(
                          s.cameraPermissionNote,
                          textAlign: TextAlign.center,
                          style: Theme.of(context).textTheme.bodyLarge,
                        ),
                      ),
                    );
                  },
                ),
                // Scan frame: gradient corners over the camera view.
                const Center(child: _ScanFrame()),
              ],
            ),
          ),
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 16, 16, 24),
            child: GlassCard(
              padding: const EdgeInsets.all(16),
              child: Column(
                children: [
                  Text(
                    s.qrHint,
                    textAlign: TextAlign.center,
                    style: const TextStyle(
                      fontSize: 16,
                      fontWeight: FontWeight.w600,
                      height: 1.4,
                    ),
                  ),
                  const SizedBox(height: 8),
                  Text(
                    s.cameraPermissionNote,
                    textAlign: TextAlign.center,
                    style: const TextStyle(
                      color: SayDeskColors.textSecondary,
                      fontSize: 13,
                      height: 1.4,
                    ),
                  ),
                  if (_showInvalid) ...[
                    const SizedBox(height: 12),
                    Text(
                      s.qrInvalid,
                      textAlign: TextAlign.center,
                      style: const TextStyle(
                        color: Color(0xFFFCA5A5),
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                  ],
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }
}

/// Rounded square frame with mascot-gradient corners, centred on
/// the camera view so the user knows where to aim the QR code.
class _ScanFrame extends StatelessWidget {
  const _ScanFrame();

  @override
  Widget build(BuildContext context) {
    const size = 248.0;
    const corner = 44.0;
    const thickness = 5.0;
    Widget bracket(Alignment alignment, BorderRadius radius, Border border) {
      return Align(
        alignment: alignment,
        child: Container(
          width: corner,
          height: corner,
          decoration: BoxDecoration(border: border, borderRadius: radius),
        ),
      );
    }

    const side = BorderSide(color: SayDeskColors.cyan, width: thickness);
    const violetSide = BorderSide(
      color: SayDeskColors.violet,
      width: thickness,
    );
    return IgnorePointer(
      child: SizedBox(
        width: size,
        height: size,
        child: Stack(
          children: [
            bracket(
              Alignment.topLeft,
              const BorderRadius.only(topLeft: Radius.circular(24)),
              const Border(top: side, left: side),
            ),
            bracket(
              Alignment.topRight,
              const BorderRadius.only(topRight: Radius.circular(24)),
              const Border(top: side, right: violetSide),
            ),
            bracket(
              Alignment.bottomLeft,
              const BorderRadius.only(bottomLeft: Radius.circular(24)),
              const Border(bottom: violetSide, left: side),
            ),
            bracket(
              Alignment.bottomRight,
              const BorderRadius.only(bottomRight: Radius.circular(24)),
              const Border(bottom: violetSide, right: violetSide),
            ),
          ],
        ),
      ),
    );
  }
}
