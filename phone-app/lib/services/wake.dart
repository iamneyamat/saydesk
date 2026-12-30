/// Wake a sleeping PC (Wake-on-LAN): its network card listens for its
/// own address, sent sixteen times over. Works only inside the same
/// network, and only when Windows and the card allow it.
library;

import 'dart:io';
import 'dart:typed_data';

/// The six bytes of "AA-BB-CC-DD-EE-FF", or null.
Uint8List? macBytes(String mac) {
  final hex = mac.replaceAll(RegExp('[^0-9A-Fa-f]'), '');
  if (hex.length != 12) return null;
  return Uint8List.fromList([
    for (var i = 0; i < 12; i += 2)
      int.parse(hex.substring(i, i + 2), radix: 16),
  ]);
}

Uint8List? wakePacket(String mac) {
  final address = macBytes(mac);
  if (address == null) return null;
  return Uint8List.fromList([
    ...List.filled(6, 0xff),
    for (var i = 0; i < 16; i++) ...address,
  ]);
}

/// The addresses that reach every device of the network [host] is in.
/// Phones block the general one now and then, so both are used.
List<String> wakeAddresses(String host) {
  final parts = host.split('.');
  return [
    '255.255.255.255',
    if (parts.length == 4) '${parts[0]}.${parts[1]}.${parts[2]}.255',
  ];
}

/// True when the signal went out. Nobody answers it.
Future<bool> sendWake(String mac, String host) async {
  final packet = wakePacket(mac);
  if (packet == null) return false;
  RawDatagramSocket? socket;
  try {
    socket = await RawDatagramSocket.bind(InternetAddress.anyIPv4, 0);
    socket.broadcastEnabled = true;
    var sent = 0;
    for (var round = 0; round < 3; round++) {
      for (final address in wakeAddresses(host)) {
        try {
          sent += socket.send(packet, InternetAddress(address), 9);
        } on SocketException {
          // This way is closed here; the other may work.
        }
      }
      await Future<void>.delayed(const Duration(milliseconds: 100));
    }
    return sent > 0;
  } on SocketException {
    return false;
  } finally {
    socket?.close();
  }
}
