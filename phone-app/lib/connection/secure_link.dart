/// Encrypted link to the PC, the same on Wi-Fi and through the relay.
///
/// The PC side and the full description of the frames are in
/// windows-agent-rust/crates/agent-core/src/secure.rs. The pairing
/// code never leaves the phone; both sides only send a fresh random
/// number and derive the keys from it and the code.
library;

import 'dart:convert';
import 'dart:math';

import 'package:cryptography/cryptography.dart';
import 'package:cryptography/dart.dart';
import 'package:flutter/foundation.dart';

import 'digest.dart';

const List<int> _magic = [0x53, 0x44, 0x58, 0x31]; // "SDX1"
const int _header = 12;
const int _tag = 16;
const DartChacha20 _cipher = DartChacha20.poly1305Aead();

final Random _random = Random.secure();

Uint8List _randomBytes(int count) =>
    Uint8List.fromList(List.generate(count, (_) => _random.nextInt(256)));

/// A fresh random number for one handshake (32 hex characters).
String newLinkNonce() => bytesToHex(_randomBytes(16));

SecretKeyData _derive(String code, String label) {
  final master = sha256(utf8.encode('saydesk-secure-v1:${code.trim()}'));
  return SecretKeyData(hmacSha256(master, utf8.encode(label)));
}

class SecureLink {
  SecureLink._(this._sendKey, this._receiveKey);

  final SecretKeyData _sendKey;
  final SecretKeyData _receiveKey;
  int _sent = 0;
  int _received = 0;

  /// Keys from the PC's `secure_ready`; null when it is malformed.
  static SecureLink? fromReady(
    String code,
    String phoneNonce,
    Map<String, dynamic> ready,
  ) {
    final pc = ready['n'];
    if (pc is! String || !RegExp(r'^[0-9a-fA-F]{32}$').hasMatch(pc)) {
      return null;
    }
    return SecureLink._(
      _derive(code, 'phone:$phoneNonce:$pc'),
      _derive(code, 'pc:$phoneNonce:$pc'),
    );
  }

  /// The PC's end of the same link.
  @visibleForTesting
  static SecureLink pcSide(String code, String phoneNonce, String pcNonce) =>
      SecureLink._(
        _derive(code, 'pc:$phoneNonce:$pcNonce'),
        _derive(code, 'phone:$phoneNonce:$pcNonce'),
      );

  Uint8List sealText(String text) => _seal(0, utf8.encode(text));

  Uint8List sealBinary(Uint8List data) => _seal(1, data);

  Uint8List _seal(int kind, List<int> body) {
    final plain = Uint8List(body.length + 1)
      ..[0] = kind
      ..setRange(1, body.length + 1, body);
    _sent++;
    final box = _cipher.encryptSync(
      plain,
      secretKey: _sendKey,
      nonce: _nonce(_sent),
    );
    final out = Uint8List(_header + box.cipherText.length + _tag)
      ..setRange(0, 4, _magic)
      ..setRange(4, _header, _counterBytes(_sent))
      ..setRange(_header, _header + box.cipherText.length, box.cipherText);
    out.setRange(out.length - _tag, out.length, box.mac.bytes);
    return out;
  }

  /// A [String] (JSON message), a [Uint8List] (voice), or null when the
  /// frame is not from this PC, was changed on the way, or is a repeat.
  Object? open(Uint8List frame) {
    if (!isSealed(frame) || frame.length < _header + _tag + 1) return null;
    final view = ByteData.sublistView(frame);
    final counter =
        view.getUint32(4, Endian.little) +
        view.getUint32(8, Endian.little) * 0x100000000;
    if (counter <= _received) return null;
    final List<int> plain;
    try {
      plain = _cipher.decryptSync(
        SecretBox(
          Uint8List.sublistView(frame, _header, frame.length - _tag),
          nonce: _nonce(counter),
          mac: Mac(Uint8List.sublistView(frame, frame.length - _tag)),
        ),
        secretKey: _receiveKey,
      );
    } on SecretBoxAuthenticationError {
      return null;
    }
    _received = counter;
    final bytes = plain is Uint8List ? plain : Uint8List.fromList(plain);
    final body = Uint8List.sublistView(bytes, 1);
    switch (bytes[0]) {
      case 0:
        try {
          return utf8.decode(body);
        } on FormatException {
          return null;
        }
      case 1:
        return body;
      default:
        return null;
    }
  }

  static bool isSealed(Uint8List frame) {
    if (frame.length < 4) return false;
    for (var i = 0; i < 4; i++) {
      if (frame[i] != _magic[i]) return false;
    }
    return true;
  }

  static Uint8List _counterBytes(int counter) {
    final bytes = Uint8List(8);
    ByteData.sublistView(bytes)
      ..setUint32(0, counter & 0xffffffff, Endian.little)
      ..setUint32(4, counter ~/ 0x100000000, Endian.little);
    return bytes;
  }

  static Uint8List _nonce(int counter) =>
      Uint8List(12)..setRange(4, 12, _counterBytes(counter));
}

/// A command the relay keeps until the PC wakes up. The relay needs to
/// see the type and the id; the words are encrypted.
Map<String, Object?> sealSavedCommand({
  required String code,
  required String id,
  required String text,
  int? nowMs,
  Uint8List? nonce,
}) {
  final n = nonce ?? _randomBytes(12);
  final body = jsonEncode({
    'id': id,
    'text': text,
    'ts': nowMs ?? DateTime.now().millisecondsSinceEpoch,
  });
  final box = _cipher.encryptSync(
    utf8.encode(body),
    secretKey: _derive(code, 'saved-command'),
    nonce: n,
  );
  return {
    'type': 'command',
    'id': id,
    'sealed': bytesToHex([...n, ...box.cipherText, ...box.mac.bytes]),
  };
}
