/// The part of the conversation that is the same on Wi-Fi and through
/// the relay: saying hello, encrypting, and turning PC messages into
/// [PcEvent]s. The two connection classes only open sockets.
library;

import 'dart:convert';
import 'dart:typed_data';

import '../protocol.dart';
import 'secure_link.dart';

class PhoneWire {
  PhoneWire({
    required this.code,
    required bool secure,
    required this.plainHello,
    required this.write,
    required this.emit,
  }) : _mustEncrypt = secure;

  final String code;

  /// Who this phone is, told to the PC inside the encrypted hello.
  static Map<String, Object?> identity = const {};

  /// The language this phone shows; the PC answers in it.
  static String language = 'en';

  /// The first message for a PC that is not known to encrypt.
  final Map<String, Object?> plainHello;

  /// Puts a String or a Uint8List on the socket.
  final bool Function(Object data) write;
  final void Function(PcEvent event) emit;

  bool _mustEncrypt;
  LinkOffer? _offer;
  SecureLink? _link;
  int _unreadable = 0;

  /// Encrypted, or plain with an older PC app.
  bool get ready => _link != null || !_mustEncrypt;

  /// Say hello. Also called when the PC comes back on the relay: it
  /// has new keys then.
  void start() {
    _link = null;
    _unreadable = 0;
    if (!_mustEncrypt) {
      write(jsonEncode({...plainHello, 'lang': language}));
      return;
    }
    final offer = _offer = LinkOffer();
    // "type" must come first: the PC looks at the start of the text.
    write(
      jsonEncode({
        'type': 'secure_hello',
        'v': 1,
        'n': offer.nonce,
        'k': offer.publicKey,
      }),
    );
  }

  bool sendText(Map<String, Object?> message) {
    if (!ready) return false;
    final text = jsonEncode(message);
    return write(_link?.sealText(text) ?? text);
  }

  bool sendBinary(Uint8List data) {
    if (!ready) return false;
    return write(_link?.sealBinary(data) ?? data);
  }

  void onText(String raw) {
    if (raw.length <= 1024) {
      final small = _object(raw);
      switch (small?['type']) {
        case 'secure_ready' when _mustEncrypt && _link == null:
          _link = SecureLink.fromReady(code, _offer!, small!);
          if (_link != null) {
            sendText({
              'type': 'hello',
              'app': 'remote-pc-agent',
              'role': 'phone',
              'version': appVersion,
              'lang': language,
              ...identity,
            });
          }
          return;
        case 'secure_restart' when _mustEncrypt:
          start();
          return;
        case 'auth_error' when !_mustEncrypt && small!['secure'] == 1:
          // Paired by typing the code: the PC wants encryption.
          _mustEncrypt = true;
          start();
          return;
        case 'auth_error':
          emit(decodePcMessage(raw)!);
          return;
      }
    }
    // Once the PC encrypts, nothing readable is believed.
    if (_mustEncrypt) return;
    final event = decodePcMessage(raw);
    if (event is HelloAck && event.secure) {
      // First connection to a PC that can encrypt: switch now, on
      // this same socket. Its second hello_ack comes encrypted.
      _mustEncrypt = true;
      start();
      return;
    }
    // A new code counts only when it came encrypted.
    if (event != null && event is! CodeChanged) emit(event);
  }

  void onBinary(Uint8List data) {
    if (!SecureLink.isSealed(data)) {
      if (!_mustEncrypt) emit(VoiceAudioReceived(data));
      return;
    }
    switch (_link?.open(data)) {
      case String text:
        _unreadable = 0;
        final event = decodePcMessage(text);
        if (event is HelloAck && event.exchangesKeys && _link!.lasting) {
          // The PC can exchange keys, yet its key never came: someone
          // on the way took it out. Say nothing more on this link.
          _link = null;
          return;
        }
        if (event != null) emit(event);
      case Uint8List audio:
        _unreadable = 0;
        emit(VoiceAudioReceived(audio));
      default:
        // One stray frame can cross a restart; more means the keys
        // differ, so make new ones.
        if (_link != null && ++_unreadable >= 3) start();
    }
  }

  Map<String, dynamic>? _object(String raw) {
    try {
      final decoded = jsonDecode(raw);
      return decoded is Map<String, dynamic> ? decoded : null;
    } on FormatException {
      return null;
    }
  }
}
