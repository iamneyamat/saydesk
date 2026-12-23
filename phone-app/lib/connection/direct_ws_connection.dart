/// The PC on the same Wi-Fi, over one WebSocket (ws://PC-address:port).
/// The messages inside are encrypted, see secure_link.dart.
library;

import '../protocol.dart';
import 'phone_wire.dart';
import 'socket_connection.dart';

class DirectWebSocketConnection extends SocketConnection {
  @override
  Future<void> connect(PairingInfo pairing) async {
    await closeSocket();
    wire = PhoneWire(
      code: pairing.code,
      secure: pairing.secure,
      plainHello: PhoneMessages.hello(pairing.code),
      write: write,
      emit: emit,
    );
    await openSocket(pairing.webSocketUri, const Duration(seconds: 8));
    begin();
  }

  @override
  void onText(String raw) => wire?.onText(raw);
}
