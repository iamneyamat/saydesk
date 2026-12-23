/// The phone half of a check over the relay that is really running.
/// Skipped unless SAYDESK_RELAY_TEST_CODE holds the throwaway code that
/// the PC half (`real_relay_pc_side` in agent-core) was started with.
library;

import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:remote_pc_agent/connection/relay_connection.dart';
import 'package:remote_pc_agent/protocol.dart';

void main() {
  final code = Platform.environment['SAYDESK_RELAY_TEST_CODE'] ?? '';
  final url = Platform.environment['SAYDESK_RELAY_TEST_URL'] ?? '';

  test('a command goes through the real relay, encrypted, twice', () async {
    for (var round = 0; round < 2; round++) {
      final phone = RelayConnection(relayUrl: url);
      final events = <PcEvent>[];
      phone.events.listen(events.add);
      Future<T> wait<T extends PcEvent>() async {
        for (var i = 0; i < 150; i++) {
          final found = events.whereType<T>();
          if (found.isNotEmpty) return found.first;
          await Future<void>.delayed(const Duration(milliseconds: 100));
        }
        throw StateError('no $T, only $events');
      }

      final clock = Stopwatch()..start();
      await phone.connect(
        PairingInfo(
          host: '',
          port: defaultPcPort,
          code: code,
          mode: ConnectionMode.relay,
          relayUrl: url,
          secure: true,
        ),
      );
      final hello = await wait<HelloAck>();
      expect(hello.secure, isTrue);
      final connected = clock.elapsedMilliseconds;
      clock.reset();
      expect(phone.send(PhoneMessages.command('t$round', 'help')), isTrue);
      final result = await wait<ResultReceived>();
      expect(result.id, 't$round');
      // ignore: avoid_print
      print(
        'connected in $connected ms, answer in ${clock.elapsedMilliseconds} ms',
      );
      await phone.dispose();
    }
  }, skip: code.isEmpty || url.isEmpty ? 'needs the real relay' : false);
}
