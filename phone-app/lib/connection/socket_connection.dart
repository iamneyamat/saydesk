/// What the Wi-Fi and the relay connection share: one WebSocket, the
/// event stream, sending, and closing without hanging.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:web_socket_channel/web_socket_channel.dart';

import '../protocol.dart';
import 'pc_connection.dart';
import 'phone_wire.dart';

abstract class SocketConnection implements PcConnection {
  final StreamController<PcEvent> _events =
      StreamController<PcEvent>.broadcast();

  WebSocketChannel? _channel;
  StreamSubscription<dynamic>? _subscription;
  bool _open = false;

  @protected
  PhoneWire? wire;

  /// When anything last arrived on this socket.
  @protected
  DateTime lastHeard = DateTime.now();

  @override
  Stream<PcEvent> get events => _events.stream;

  @override
  bool get isOpen => _open;

  @protected
  void emit(PcEvent event) {
    if (!_events.isClosed) _events.add(event);
  }

  @protected
  void onText(String raw);

  @protected
  void onBinary(Uint8List data) => wire?.onBinary(data);

  /// Called once per socket when it goes away, for any reason.
  @protected
  void onClosed() {}

  /// Open the socket. Throws when the other side cannot be reached.
  @protected
  Future<void> openSocket(Uri uri, Duration limit) async {
    final channel = WebSocketChannel.connect(uri);
    _channel = channel;
    try {
      await channel.ready.timeout(limit);
    } catch (_) {
      _channel = null;
      rethrow;
    }
    lastHeard = DateTime.now();
    _subscription = channel.stream.listen(
      (dynamic raw) {
        lastHeard = DateTime.now();
        if (raw is String) {
          onText(raw);
        } else if (raw is List<int>) {
          onBinary(raw is Uint8List ? raw : Uint8List.fromList(raw));
        }
      },
      onError: (Object error) => handleDown(error.toString()),
      onDone: () => handleDown(null),
      cancelOnError: true,
    );
  }

  /// The socket is ready for messages: say hello.
  @protected
  void begin() {
    _open = true;
    wire?.start();
    emit(const TransportUp());
  }

  @protected
  bool write(Object data) {
    final channel = _channel;
    if (channel == null) return false;
    try {
      channel.sink.add(data);
      return true;
    } catch (_) {
      return false;
    }
  }

  @override
  bool send(Map<String, Object?> message) =>
      _open && (wire?.sendText(message) ?? false);

  @override
  bool sendBinary(Uint8List frame) =>
      _open && (wire?.sendBinary(frame) ?? false);

  @override
  bool saveForLater(String id, String text) => false;

  @override
  Future<void> disconnect() => closeSocket();

  @protected
  void handleDown(String? reason) {
    if (!_open && _channel == null) return;
    _open = false;
    final channel = _channel;
    _channel = null;
    final subscription = _subscription;
    _subscription = null;
    unawaited(subscription?.cancel());
    unawaited(_closeQuietly(channel));
    onClosed();
    emit(TransportDown(reason));
  }

  @protected
  Future<void> closeSocket() async {
    final wasOpen = _open;
    _open = false;
    final subscription = _subscription;
    _subscription = null;
    final channel = _channel;
    _channel = null;
    onClosed();
    // Say so first: closing a dead socket can take seconds.
    if (wasOpen) emit(const TransportDown(null));
    await subscription?.cancel();
    await _closeQuietly(channel);
  }

  /// A socket that never opened, or whose other side is gone, can hang
  /// on close; two seconds is enough.
  static Future<void> _closeQuietly(WebSocketChannel? channel) async {
    try {
      await channel?.sink.close().timeout(
        const Duration(seconds: 2),
        onTimeout: () {},
      );
    } catch (_) {
      // Nothing to do about a socket that is already gone.
    }
  }

  @override
  Future<void> dispose() async {
    await closeSocket();
    await _events.close();
  }
}
