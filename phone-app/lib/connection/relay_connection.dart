/// বাইরে থেকে relay দিয়ে PC পর্যন্ত যাওয়ার পথ (mobile data-তেও চলবে)।
///
/// PC আর phone, দুইজনই নিজে থেকে relay server-এ (Cloudflare Worker)
/// WebSocket খোলে, relay দুইজনকে একই room-এ মিলিয়ে frame এপাশ-ওপাশ
/// পৌঁছে দেয়। বাসার shared IP (CGNAT) হলেও সমস্যা নেই, router-এ
/// কোনো setting লাগে না।
///
/// Pairing code relay server-এ কখনো যায় না। Code থেকে হিসাব করে
/// room নম্বর আর যাচাইয়ের proof বানানো হয়:
///   roomId   = SHA-256("rpca-relay-room-v1:" + code)     প্রথম 32 hex
///   verifier = SHA-256("rpca-relay-verifier-v1:" + code) পুরো 64 hex
///   proof    = HMAC-SHA256(verifier, "phone:" + ts + ":" + nonce)
/// Hello-তেও pairing code থাকে না — relay-র যাচাই-ই প্রমাণ যে phone
/// code জানে, PC-র দিকের bridge code-টা PC-র ভেতরেই বসিয়ে দেয়।
///
/// Message গুলো phone আর PC-র মধ্যে encrypt করা (secure_link.dart):
/// relay শুধু মাপ, সময় আর ঠিকানা দেখে, লেখা বা ছবি দেখে না।
library;

import 'dart:async';
import 'dart:convert';

import '../protocol.dart';
import 'digest.dart';
import 'pc_connection.dart';
import 'phone_wire.dart';
import 'secure_link.dart';
import 'socket_connection.dart';

/// Code থেকে room নম্বর। PC-র RelayClient.cs-এর সঙ্গে হুবহু মিলতে হবে।
String relayRoomIdForCode(String pairingCode) =>
    sha256Hex(utf8.encode('rpca-relay-room-v1:${pairingCode.trim()}'))
        .substring(0, 32);

/// Code থেকে verifier। এটা server-এ থাকে, code নিজে থাকে না।
String relayVerifierForCode(String pairingCode) =>
    sha256Hex(utf8.encode('rpca-relay-verifier-v1:${pairingCode.trim()}'));

/// Relay-র challenge-এর জবাবের proof।
String relayAuthProof({
  required String pairingCode,
  required String role,
  required int timestampMs,
  required String nonce,
}) {
  final key = hexToBytes(relayVerifierForCode(pairingCode));
  return bytesToHex(hmacSha256(key, utf8.encode('$role:$timestampMs:$nonce')));
}

class RelayConnection extends SocketConnection {
  RelayConnection({
    String? relayUrl,
    this.pingEvery = const Duration(seconds: 20),
    this.silenceLimit = const Duration(seconds: 45),
  }) : _relayUrlOverride = relayUrl;

  /// Pairing তথ্যে relay URL না থাকলে এখান থেকে নেওয়া হয় (test-এর জন্য)।
  final String? _relayUrlOverride;

  /// The relay answers every ping itself. When nothing at all arrives
  /// for [silenceLimit] the socket is dead, whatever Android says.
  final Duration pingEvery;
  final Duration silenceLimit;

  Timer? _keepaliveTimer;
  Completer<void>? _authed;
  bool _pcOnline = true;
  bool _secure = false;
  String _code = '';

  @override
  Future<void> connect(PairingInfo pairing) async {
    await closeSocket();
    _code = pairing.code;
    _secure = pairing.secure;
    _pcOnline = true;

    final uri = _phoneUri(_relayUrlOverride ?? pairing.relayUrl, pairing);
    if (uri == null) {
      // Relay URL-ই দেওয়া নেই: ভুয়া চেষ্টা না করে সৎভাবে জানানো হয়।
      throw const RelayNotReadyException();
    }
    wire = PhoneWire(
      code: pairing.code,
      secure: pairing.secure,
      // Without the pairing code: it must not pass through the relay.
      plainHello: {
        'type': 'hello',
        'app': 'remote-pc-agent',
        'role': 'phone',
        'version': appVersion,
        'via': 'relay',
      },
      write: write,
      emit: emit,
    );

    final authed = _authed = Completer<void>();
    // The error is reported below; it must not also count as unhandled.
    authed.future.ignore();
    await openSocket(uri, const Duration(seconds: 10));
    // Relay যাচাই শেষ না হলে connect সফল ধরা হয় না। ভুল code হলে
    // relay connection কেটে দেবে, এখানে exception আসবে।
    try {
      await authed.future.timeout(const Duration(seconds: 10));
    } catch (_) {
      await closeSocket();
      rethrow;
    }
    _keepaliveTimer = Timer.periodic(pingEvery, (_) {
      if (DateTime.now().difference(lastHeard) > silenceLimit) {
        handleDown('The relay did not answer.');
        return;
      }
      write(jsonEncode({'__relay': 'ping'}));
    });
    begin();
  }

  /// Relay URL থেকে phone-এর WebSocket ঠিকানা বানানো।
  /// https://...workers.dev, wss://..., বা শুধু host — সবই চলবে।
  /// URL না থাকলে pairing-এর host-কে relay host ধরা হয় (পুরনো pairing)।
  Uri? _phoneUri(String? relayUrl, PairingInfo pairing) {
    var text = (relayUrl ?? '').trim();
    if (text.isEmpty &&
        pairing.mode == ConnectionMode.relay &&
        pairing.host.contains('.')) {
      text = pairing.host.trim();
    }
    if (text.isEmpty) return null;
    if (!text.contains('://')) text = 'https://$text';
    final base = Uri.tryParse(text);
    if (base == null || base.host.isEmpty) return null;
    final scheme = switch (base.scheme) {
      'https' || 'wss' => 'wss',
      'http' || 'ws' => 'ws',
      _ => null,
    };
    if (scheme == null) return null;
    return Uri(
      scheme: scheme,
      host: base.host,
      port: base.hasPort ? base.port : null,
      path: '/phone',
      queryParameters: {'room': relayRoomIdForCode(_code)},
    );
  }

  @override
  void onText(String raw) {
    // Relay-র নিজের খবরে "__relay" থাকে, আকারে ছোট। বাকি সব PC-র frame।
    if (raw.length <= 4096 && raw.startsWith('{"__relay"')) {
      try {
        final decoded = jsonDecode(raw);
        if (decoded is Map<String, dynamic>) _onRelayMessage(decoded);
      } on FormatException {
        // Not a relay message after all; nothing the PC would send.
      }
      return;
    }
    if (isOpen) wire?.onText(raw);
  }

  void _onRelayMessage(Map<String, dynamic> message) {
    switch (message['__relay']) {
      case 'challenge':
        final nonce = message['nonce'];
        if (nonce is! String) return;
        final ts = DateTime.now().millisecondsSinceEpoch;
        write(
          jsonEncode({
            'type': 'auth',
            'ts': ts,
            'proof': relayAuthProof(
              pairingCode: _code,
              role: 'phone',
              timestampMs: ts,
              nonce: nonce,
            ),
          }),
        );
      case 'authed':
        if (!(_authed?.isCompleted ?? true)) _authed!.complete();
      case 'peer_online':
        // The PC (re)joined the relay: a new session, so a new hello.
        _setPcOnline(true);
        if (isOpen) wire?.start();
      case 'peer_status':
        _setPcOnline(message['online'] == true);
      case 'peer_offline':
        _setPcOnline(false);
      case 'queued':
        emit(const CommandKept());
    }
  }

  /// The relay repeats itself (once per dropped voice frame), so only
  /// a change is passed on.
  void _setPcOnline(bool online) {
    if (_pcOnline == online) return;
    _pcOnline = online;
    emit(PcPresence(online: online));
  }

  @override
  bool send(Map<String, Object?> message) => _pcOnline && super.send(message);

  @override
  bool saveForLater(String id, String text) {
    if (!isOpen || _pcOnline) return false;
    return write(
      jsonEncode(
        _secure
            ? sealSavedCommand(code: _code, id: id, text: text)
            : PhoneMessages.command(id, text),
      ),
    );
  }

  @override
  void onClosed() {
    _keepaliveTimer?.cancel();
    final authed = _authed;
    _authed = null;
    if (authed != null && !authed.isCompleted) {
      authed.completeError(StateError('Relay connection closed before auth.'));
    }
  }
}
