/// Relay connection-এর পরীক্ষা: code থেকে room/verifier/proof হিসাব
/// PC (C#) আর relay (Worker)-এর সঙ্গে মেলে কিনা, আর নকল relay server
/// দাঁড় করিয়ে পুরো auth + hello + frame পথটা চলে কিনা।
library;

import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:remote_pc_agent/connection/pc_connection.dart';
import 'package:remote_pc_agent/connection/relay_connection.dart';
import 'package:remote_pc_agent/protocol.dart';

void main() {
  const code = 'test-pairing-code-0123456789abcdef';

  test('room আর verifier হিসাব C#/Worker-এর সঙ্গে মেলে', () {
    // এই মানগুলো node আর C# দিয়ে আলাদা করে হিসাব করে মেলানো হয়েছে।
    expect(relayRoomIdForCode(code), 'b7bdaf6d9a8f61bf8be48b19d57f0f03');
    expect(
      relayVerifierForCode(code),
      'd586acae01a2baff81342df2be3c99e68f7c1fd817b3944272cdd73831f49276',
    );
  });

  test('relay URL না থাকলে সৎভাবে RelayNotReady', () async {
    final connection = RelayConnection();
    await expectLater(
      connection.connect(
        const PairingInfo(
          host: '',
          port: defaultPcPort,
          code: code,
          mode: ConnectionMode.relay,
        ),
      ),
      throwsA(isA<RelayNotReadyException>()),
    );
    await connection.dispose();
  });

  test('নকল relay দিয়ে auth, hello, command, frame সব চলে', () async {
    final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    final receivedByRelay = <Map<String, dynamic>>[];
    WebSocket? phoneSocket;

    final serverSub = server.listen((request) async {
      expect(request.uri.path, '/phone');
      expect(request.uri.queryParameters['room'], relayRoomIdForCode(code));
      final socket = await WebSocketTransformer.upgrade(request);
      phoneSocket = socket;
      socket.add(
        jsonEncode({
          '__relay': 'challenge',
          'nonce': 'abc123',
          'role': 'phone',
        }),
      );
      socket.listen((dynamic raw) {
        final message = jsonDecode(raw as String) as Map<String, dynamic>;
        receivedByRelay.add(message);
        if (message['type'] == 'auth') {
          // Proof ঠিক আছে কিনা relay-র মতো করে যাচাই।
          final expected = relayAuthProof(
            pairingCode: code,
            role: 'phone',
            timestampMs: message['ts'] as int,
            nonce: 'abc123',
          );
          expect(message['proof'], expected);
          socket.add(jsonEncode({'__relay': 'authed', 'role': 'phone'}));
          socket.add(jsonEncode({'__relay': 'peer_status', 'online': true}));
        }
        if (message['type'] == 'hello') {
          // Hello-তে pairing code থাকা চলবে না।
          expect(message.containsKey('pairingCode'), isFalse);
          socket.add(
            jsonEncode({
              'type': 'hello_ack',
              'pcName': 'Relay PC',
              'state': 'locked',
            }),
          );
          socket.add(
            jsonEncode({
              'type': 'status',
              'state': 'awake',
              'pcName': 'Relay PC',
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

    final connection = RelayConnection(
      relayUrl: 'http://127.0.0.1:${server.port}',
    );
    final events = <PcEvent>[];
    final eventSub = connection.events.listen(events.add);

    await connection.connect(
      const PairingInfo(
        host: '',
        port: defaultPcPort,
        code: code,
        mode: ConnectionMode.relay,
        relayUrl: 'https://example.workers.dev',
      ),
    );
    expect(connection.isOpen, isTrue);

    await Future<void>.delayed(const Duration(milliseconds: 300));
    expect(events.whereType<HelloAck>().single.state, PcState.locked);
    // Status message এলে সঙ্গে সঙ্গে অবস্থা বদলায় (stale banner-এর ওষুধ)।
    expect(events.whereType<StatusChanged>().single.state, PcState.awake);

    final sent = connection.send(PhoneMessages.command('p1', 'Chrome খোলো'));
    expect(sent, isTrue);
    await Future<void>.delayed(const Duration(milliseconds: 300));
    expect(events.whereType<ResultReceived>().single.ok, isTrue);

    await phoneSocket?.close();
    await Future<void>.delayed(const Duration(milliseconds: 300));
    expect(events.whereType<TransportDown>(), isNotEmpty);
    expect(connection.isOpen, isFalse);

    await eventSub.cancel();
    await connection.dispose();
    await serverSub.cancel();
    await server.close(force: true);
  });
}
