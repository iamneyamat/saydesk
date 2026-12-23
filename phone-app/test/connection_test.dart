/// আসল WebSocket server দাঁড় করিয়ে phone-এর connection যাচাই করা:
/// hello যায় কিনা, PC-র জবাব ঠিকমতো পড়া হয় কিনা।
library;

import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:remote_pc_agent/connection/direct_ws_connection.dart';
import 'package:remote_pc_agent/protocol.dart';

void main() {
  test('PC agent-এর সঙ্গে hello, command, frame সব চলে', () async {
    final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    final receivedByPc = <Map<String, dynamic>>[];
    WebSocket? pcSocket;

    final serverSub = server.listen((request) async {
      final socket = await WebSocketTransformer.upgrade(request);
      pcSocket = socket;
      socket.listen((dynamic raw) {
        final message = jsonDecode(raw as String) as Map<String, dynamic>;
        receivedByPc.add(message);
        if (message['type'] == 'hello') {
          socket.add(
            jsonEncode({
              'type': 'hello_ack',
              'pcName': 'Test PC',
              'state': 'awake',
            }),
          );
          socket.add(
            jsonEncode({
              'type': 'frame',
              'format': 'jpeg',
              'width': 800,
              'height': 450,
              'data': base64Encode([0xFF, 0xD8, 0xFF]),
            }),
          );
        }
        if (message['type'] == 'command') {
          socket.add(
            jsonEncode({
              'type': 'result',
              'id': message['id'],
              'ok': true,
              'message': 'হয়ে গেছে',
            }),
          );
        }
      });
    });

    final connection = DirectWebSocketConnection();
    final events = <PcEvent>[];
    final eventSub = connection.events.listen(events.add);

    await connection.connect(
      PairingInfo(host: '127.0.0.1', port: server.port, code: '123456'),
    );
    expect(connection.isOpen, isTrue);

    // hello_ack আর frame আসা পর্যন্ত অপেক্ষা।
    await Future<void>.delayed(const Duration(milliseconds: 300));
    expect(receivedByPc.first['type'], 'hello');
    expect(receivedByPc.first['pairingCode'], '123456');
    expect(events.whereType<HelloAck>().single.pcName, 'Test PC');
    expect(events.whereType<FrameReceived>().single.width, 800);

    // Command পাঠালে result ফিরে আসে।
    final sent = connection.send(PhoneMessages.command('p1', 'Chrome খোলো'));
    expect(sent, isTrue);
    await Future<void>.delayed(const Duration(milliseconds: 300));
    final result = events.whereType<ResultReceived>().single;
    expect(result.ok, isTrue);
    expect(result.id, 'p1');

    // PC socket বন্ধ করে দিলে TransportDown আসে।
    await pcSocket?.close();
    await Future<void>.delayed(const Duration(milliseconds: 300));
    expect(events.whereType<TransportDown>(), isNotEmpty);
    expect(connection.isOpen, isFalse);
    expect(connection.send(PhoneMessages.ping('p2')), isFalse);

    await eventSub.cancel();
    await connection.dispose();
    await serverSub.cancel();
    await server.close(force: true);
  });

  test('PC বন্ধ থাকলে connect ব্যর্থ হয়, ভুয়া সফল হয় না', () async {
    // একটা port নিয়ে সঙ্গে সঙ্গে বন্ধ করে দেওয়া, ওখানে কেউ শুনছে না।
    final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    final port = server.port;
    await server.close();

    final connection = DirectWebSocketConnection();
    await expectLater(
      connection.connect(
        PairingInfo(host: '127.0.0.1', port: port, code: '123456'),
      ),
      throwsA(anything),
    );
    expect(connection.isOpen, isFalse);
    await connection.dispose();
  });
}
