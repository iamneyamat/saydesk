import 'dart:convert';

import 'package:flutter_test/flutter_test.dart';
import 'package:remote_pc_agent/protocol.dart';

void main() {
  group('pairing QR payload', () {
    test('JSON আকারের QR পড়া যায়', () {
      final pairing = parsePairingPayload(
        '{"app":"remote-pc-agent","host":"192.168.0.130","port":8765,'
        '"code":"123456","pcName":"Bashar PC"}',
      );
      expect(pairing, isNotNull);
      expect(pairing!.host, '192.168.0.130');
      expect(pairing.port, 8765);
      expect(pairing.code, '123456');
      expect(pairing.pcName, 'Bashar PC');
      expect(pairing.webSocketUri.toString(), 'ws://192.168.0.130:8765');
    });

    test('URI আকারের QR পড়া যায়', () {
      final pairing = parsePairingPayload(
        'rpca://pair?host=192.168.1.5&port=9000&code=654321',
      );
      expect(pairing, isNotNull);
      expect(pairing!.host, '192.168.1.5');
      expect(pairing.port, 9000);
      expect(pairing.code, '654321');
    });

    test('অন্য app-এর QR নেওয়া হয় না', () {
      expect(parsePairingPayload('https://example.com'), isNull);
      expect(parsePairingPayload('{"app":"other","host":"1.2.3.4"}'), isNull);
      expect(parsePairingPayload(''), isNull);
      expect(parsePairingPayload('এমনি লেখা'), isNull);
    });

    test('port না থাকলে default port বসে', () {
      final pairing = parsePairingPayload(
        '{"app":"remote-pc-agent","host":"192.168.0.2","code":"111111"}',
      );
      expect(pairing!.port, defaultPcPort);
    });

    test('URI আকারে pcName-ও আসে, port না থাকলে default বসে', () {
      final pairing = parsePairingPayload(
        'rpca://pair?host=192.168.1.5&code=654321&pcName=Bashar%20PC',
      );
      expect(pairing!.port, defaultPcPort);
      expect(pairing.pcName, 'Bashar PC');
    });

    test('host বা code না থাকলে QR নেওয়া হয় না', () {
      expect(
        parsePairingPayload('{"app":"remote-pc-agent","code":"123456"}'),
        isNull,
      );
      expect(
        parsePairingPayload(
          '{"app":"remote-pc-agent","host":"192.168.0.2","code":""}',
        ),
        isNull,
      );
      expect(parsePairingPayload('rpca://pair?host=192.168.1.5'), isNull);
      expect(parsePairingPayload('rpca://pair?code=654321'), isNull);
    });

    test('port লেখা হয়ে এলেও, code সংখ্যা হয়ে এলেও pairing হয়', () {
      final pairing = parsePairingPayload(
        '{"app":"remote-pc-agent","host":"192.168.0.2","port":"8765",'
        '"code":123456}',
      );
      expect(pairing!.port, 8765);
      expect(pairing.code, '123456');
    });

    test('ভুল port এলে default port বসে, ভাঙা JSON এলে null', () {
      final pairing = parsePairingPayload(
        '{"app":"remote-pc-agent","host":"192.168.0.2","port":99999,'
        '"code":"111111"}',
      );
      expect(pairing!.port, defaultPcPort);
      expect(parsePairingPayload('{"app":"remote-pc-agent",'), isNull);
    });
  });

  group('নিজে বসানো IP / host যাচাই', () {
    test('ঠিক IPv4 আর PC-র নাম চলে', () {
      expect(isPlausibleHost('192.168.0.130'), isTrue);
      expect(isPlausibleHost('10.0.0.5'), isTrue);
      expect(isPlausibleHost('DESKTOP-ABC'), isTrue);
      expect(isPlausibleHost('pc.local'), isTrue);
    });

    test('ভুল ফরম্যাট ধরা পড়ে', () {
      expect(isPlausibleHost(''), isFalse);
      expect(isPlausibleHost('192.168.0'), isFalse);
      expect(isPlausibleHost('192.168.0.999'), isFalse);
      expect(isPlausibleHost('192.168.0.130:8765'), isFalse);
      expect(isPlausibleHost('http://192.168.0.130'), isFalse);
      expect(isPlausibleHost('192.168. 0.130'), isFalse);
    });
  });

  group('PC থেকে আসা message', () {
    test('hello_ack পড়া যায়', () {
      final event = decodePcMessage(
        '{"type":"hello_ack","pcName":"Bashar PC","state":"awake"}',
      );
      expect(event, isA<HelloAck>());
      final ack = event! as HelloAck;
      expect(ack.pcName, 'Bashar PC');
      expect(ack.state, PcState.awake);
    });

    test('status sleeping পড়া যায়', () {
      final event = decodePcMessage('{"type":"status","state":"sleeping"}');
      expect(event, isA<StatusChanged>());
      expect((event! as StatusChanged).state, PcState.sleeping);
    });

    test('frame-এর base64 ছবি খোলা যায়', () {
      final bytes = [0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3];
      final event = decodePcMessage(
        jsonEncode({
          'type': 'frame',
          'format': 'jpeg',
          'width': 1920,
          'height': 1080,
          'data': base64Encode(bytes),
        }),
      );
      expect(event, isA<FrameReceived>());
      final frame = event! as FrameReceived;
      expect(frame.bytes, bytes);
      expect(frame.width, 1920);
      expect(frame.height, 1080);
    });

    test('result পড়া যায়', () {
      final event = decodePcMessage(
        '{"type":"result","id":"p1","ok":true,"message":"হয়ে গেছে"}',
      );
      expect(event, isA<ResultReceived>());
      final result = event! as ResultReceived;
      expect(result.ok, isTrue);
      expect(result.message, 'হয়ে গেছে');
    });

    test('result-এর suggestions পড়া যায়', () {
      final event = decodePcMessage(
        '{"type":"result","id":"p1","ok":false,'
        '"message":"এই command বুঝতে পারিনি",'
        '"suggestions":["Chrome খোলো","YouTube চালাও"]}',
      );
      final result = event! as ResultReceived;
      expect(result.suggestions, ['Chrome খোলো', 'YouTube চালাও']);
    });

    test('suggestions না থাকলে খালি থাকে, আগের result ভাঙে না', () {
      final event = decodePcMessage(
        '{"type":"result","id":"p1","ok":true,"message":"হয়ে গেছে"}',
      );
      expect((event! as ResultReceived).suggestions, isEmpty);
    });

    test('suggestions-এর অদ্ভুত আকারও সামলানো হয়', () {
      final event = decodePcMessage(
        jsonEncode({
          'type': 'result',
          'ok': false,
          'message': 'বুঝিনি',
          'suggestions': [
            {'text': 'Chrome খোলো'},
            {'command': 'গান চালাও'},
            '',
            42,
            'Chrome খোলো',
          ],
        }),
      );
      expect((event! as ResultReceived).suggestions, [
        'Chrome খোলো',
        'গান চালাও',
      ]);
    });

    test('notice পড়া যায়', () {
      final event = decodePcMessage(
        '{"type":"notice","message":"Routine বন্ধ হয়ে গেছে"}',
      );
      expect(event, isA<NoticeReceived>());
      expect((event! as NoticeReceived).message, 'Routine বন্ধ হয়ে গেছে');
    });

    test('vision click-এর needsConfirmation পড়া যায়', () {
      final event = decodePcMessage(
        '{"type":"result","id":"p2","ok":true,'
        '"message":"Save button পেয়েছি, click করব?",'
        '"needsConfirmation":true,"x":960,"y":540,"confidence":0.9,'
        '"expiresInSeconds":90}',
      );
      final result = event! as ResultReceived;
      expect(result.needsConfirmation, isTrue);
      expect(result.masked, isFalse);
    });

    test('masked result আর frame পড়া যায়', () {
      final result =
          decodePcMessage(
                '{"type":"result","ok":true,"message":"গোপন তথ্য ঢাকা আছে",'
                '"masked":true,"maskReason":"banking"}',
              )!
              as ResultReceived;
      expect(result.masked, isTrue);
      expect(result.maskReason, 'banking');

      final frame =
          decodePcMessage(
                '{"type":"frame","width":10,"height":10,"masked":true,'
                '"maskReason":"lock_screen","data":"aGk="}',
              )!
              as FrameReceived;
      expect(frame.masked, isTrue);
      expect(frame.maskReason, 'lock_screen');
    });

    test('confirm আর routine_proposal পড়া যায়', () {
      final confirm = decodePcMessage(
        '{"type":"confirm","id":"c1","message":"File মুছব?"}',
      );
      expect(confirm, isA<ConfirmRequested>());
      expect((confirm! as ConfirmRequested).id, 'c1');
      expect((confirm as ConfirmRequested).message, 'File মুছব?');

      final routine = decodePcMessage(
        '{"type":"routine_proposal","id":"r1","message":"রাতে PC বন্ধ করব?"}',
      );
      expect(routine, isA<RoutineProposal>());
      expect((routine! as RoutineProposal).id, 'r1');
    });

    test('ভাঙা বা অচেনা message-এ app ভেঙে পড়ে না', () {
      expect(decodePcMessage('এটা JSON না'), isNull);
      expect(decodePcMessage('{"type":"অচেনা"}'), isNull);
      expect(decodePcMessage('{"type":"frame","data":"!!!"}'), isNull);
      expect(decodePcMessage('[1,2,3]'), isNull);
    });
  });

  group('phone থেকে পাঠানো message', () {
    test('hello-তে pairing code থাকে', () {
      final hello = PhoneMessages.hello('123456');
      expect(hello['type'], 'hello');
      expect(hello['pairingCode'], '123456');
    });

    test('click-এর x, y 0..1-এর বাইরে যায় না', () {
      final click = PhoneMessages.click('p1', x: 1.5, y: -0.2, button: 'left');
      expect(click['x'], 1.0);
      expect(click['y'], 0.0);
      expect(click['action'], 'click');
    });

    test('command আর action ঠিক আকারে যায়', () {
      final command = PhoneMessages.command('p2', 'Chrome খোলো');
      expect(command['text'], 'Chrome খোলো');
      final action = PhoneMessages.action('p3', 'stop');
      expect(action['action'], 'stop');
    });

    test('grouped pairing code typed as shown still matches', () {
      // PC screen shows ABCD-EFGH-...; stored code has no dashes.
      expect(normalizePairingCode('abcd-efgh-jkmn'), 'ABCDEFGHJKMN');
      expect(normalizePairingCode(' ABCD EFGH '), 'ABCDEFGH');
    });

    test('confirmed lock action carries the flag, plain does not', () {
      expect(
        PhoneMessages.action('p4', 'lock', confirmed: true)['confirmed'],
        true,
      );
      expect(
        PhoneMessages.action('p5', 'lock').containsKey('confirmed'),
        isFalse,
      );
    });

    test('confirm আর routine-এর জবাব ঠিক আকারে যায়', () {
      expect(PhoneMessages.confirmResult('c1', true), {
        'type': 'confirm_result',
        'id': 'c1',
        'approved': true,
      });
      expect(PhoneMessages.routineResult('r1', false), {
        'type': 'routine_result',
        'id': 'r1',
        'approved': false,
      });
    });
  });
}
