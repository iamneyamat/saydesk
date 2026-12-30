/// Keeps the pairing encrypted on the phone (Vault.kt, Android
/// Keystore) and knows who this phone is.
library;

import 'dart:convert';
import 'dart:math';

import 'package:flutter/services.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../protocol.dart';

class Vault {
  static const _channel = MethodChannel('remote_pc_agent/vault');
  static const _pairingKey = 'pairing';
  static const _sealedMark = 'sealed1:';

  static Future<String?> _ask(String method, [Object? argument]) async {
    try {
      return await _channel.invokeMethod<String>(method, argument);
    } on PlatformException {
      return null;
    } on MissingPluginException {
      // Tests, and platforms without a Keystore.
      return null;
    }
  }

  /// Null when there is none, or it cannot be read any more. The user
  /// scans the QR code again then.
  static Future<PairingInfo?> loadPairing() async {
    final prefs = await SharedPreferences.getInstance();
    final saved = prefs.getString(_pairingKey);
    if (saved == null) return null;
    final sealed = saved.startsWith(_sealedMark);
    final text = sealed
        ? await _ask('open', saved.substring(_sealedMark.length))
        : saved;
    if (text == null) return null;
    try {
      final decoded = jsonDecode(text);
      if (decoded is! Map<String, dynamic>) return null;
      final pairing = PairingInfo.fromJson(decoded);
      // Saved in the clear by an older version.
      if (!sealed && pairing != null) await savePairing(pairing);
      return pairing;
    } on FormatException {
      return null;
    }
  }

  static Future<void> savePairing(PairingInfo pairing) async {
    final text = jsonEncode(pairing.toJson());
    final sealed = await _ask('seal', text);
    final prefs = await SharedPreferences.getInstance();
    await prefs.setString(
      _pairingKey,
      sealed == null ? text : '$_sealedMark$sealed',
    );
  }

  static Future<void> forgetPairing() async {
    final prefs = await SharedPreferences.getInstance();
    await prefs.remove(_pairingKey);
  }

  /// How this phone appears in the PC's list of phones.
  static Future<Map<String, Object?>> identity() async {
    final prefs = await SharedPreferences.getInstance();
    var id = prefs.getString('deviceId');
    if (id == null) {
      final random = Random.secure();
      id = List.generate(
        16,
        (_) => random.nextInt(16).toRadixString(16),
      ).join();
      await prefs.setString('deviceId', id);
    }
    return {'device': id, 'deviceName': await _ask('deviceName') ?? 'Phone'};
  }
}
