/// PC পর্যন্ত পৌঁছানোর পথের interface।
///
/// App-এর বাকি অংশ শুধু এই interface-টাই চেনে। এখন দুটো পথ আছে:
/// - [DirectWebSocketConnection]: একই Wi-Fi-তে সরাসরি, আসলেই চলে।
/// - RelayConnection: বাইরে থেকে outbound relay দিয়ে (mobile data)।
///   Relay URL বসানো না থাকলে ওটা [RelayNotReadyException] ছোড়ে,
///   app সেটা সৎভাবে জানিয়ে দেয়।
library;

import 'dart:typed_data';

import '../protocol.dart';

/// Relay URL বসানো নেই বলে relay দিয়ে connect করা যাচ্ছে না।
class RelayNotReadyException implements Exception {
  const RelayNotReadyException();

  @override
  String toString() => 'Relay URL is not set.';
}

abstract interface class PcConnection {
  /// PC থেকে আসা সব খবর (frame, result, status, connection ওঠা-নামা)।
  Stream<PcEvent> get events;

  /// Socket খোলা আছে কিনা। Pairing মেনেছে কিনা সেটা HelloAck দিয়ে বোঝা যায়।
  bool get isOpen;

  /// Connect শুরু করা। Socket খুলে hello পাঠানো পর্যন্ত অপেক্ষা করে।
  /// PC pairing মানল কিনা তা [events]-এ HelloAck / AuthError হয়ে আসবে।
  /// Socket-ই খুলতে না পারলে exception ছোড়ে।
  Future<void> connect(PairingInfo pairing);

  /// নিজে থেকে connection কাটা।
  Future<void> disconnect();

  /// PC-তে একটা message পাঠানো। Socket খোলা না থাকলে false ফেরত দেয়,
  /// ভুয়া সফল দেখায় না।
  bool send(Map<String, Object?> message);

  /// Binary frame পাঠানো (voice audio, দেখুন VoiceFrame)।
  /// Socket খোলা না থাকলে false। পুরনো PC/relay binary frame
  /// চুপচাপ ফেলে দেয়, তাই পুরনো version-এ কিছু ভাঙে না।
  bool sendBinary(Uint8List frame);

  /// Leave a command with the relay for a PC that is off or asleep.
  /// False when nobody can keep it (Wi-Fi, or no connection).
  bool saveForLater(String id, String text);

  Future<void> dispose();
}
