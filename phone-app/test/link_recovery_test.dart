/// The whole phone side against a stand-in PC on a real socket:
/// encryption, dropped connections, choosing Wi-Fi or relay, and an
/// honest status.
library;

import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:remote_pc_agent/connection/relay_connection.dart';
import 'package:remote_pc_agent/connection/secure_link.dart';
import 'package:remote_pc_agent/protocol.dart';
import 'package:remote_pc_agent/services/voice_service.dart';
import 'package:remote_pc_agent/state/app_controller.dart';
import 'package:remote_pc_agent/state/command_delivery.dart';
import 'package:shared_preferences/shared_preferences.dart';

const code = 'TESTCODE1234567890AB';

/// Speaks like the PC app: encrypted link, acks, ids run once.
class FakeSpeech implements VoiceService {
  void Function(String, bool)? _words;
  void Function()? _done;

  @override
  bool isListening = false;

  @override
  Future<bool> init() async => true;

  @override
  Future<String?> start({
    required String localeId,
    required void Function(String words, bool isFinal) onWords,
    required void Function() onDone,
  }) async {
    isListening = true;
    _words = onWords;
    _done = onDone;
    return localeId;
  }

  @override
  Future<void> stop() async => isListening = false;

  void say(String words) {
    _words!(words, true);
    _done!();
    _done!();
  }
}

class FakePc {
  FakePc(this.server);

  static Future<FakePc> start() async {
    final pc = FakePc(await HttpServer.bind(InternetAddress.loopbackIPv4, 0));
    pc.server.listen(pc._serve);
    return pc;
  }

  final HttpServer server;
  final List<WebSocket> sockets = [];
  final List<Map<String, dynamic>> commands = [];
  final List<String> readable = [];
  final List<Map<String, dynamic>> answersGiven = [];
  final List<List<int>> heard = [];
  final List<String> filesPut = [];
  void Function(Map<String, Object?>)? sayNow;
  final Set<String> ran = {};
  bool asRelay = false;
  bool pcOnline = true;
  bool answers = true;
  bool exchangesKeys = true;
  Map<String, Object?> helloExtras = {};

  int get port => server.port;
  int count(String text) => commands.where((c) => c['text'] == text).length;

  Future<void> _serve(HttpRequest request) async {
    final socket = await WebSocketTransformer.upgrade(request);
    sockets.add(socket);
    SecureLink? link;
    void say(Map<String, Object?> m) =>
        socket.add(link!.sealText(jsonEncode(m)));
    sayNow = say;
    if (asRelay) {
      socket.add('{"__relay":"challenge","nonce":"00","role":"phone"}');
    }
    socket.listen((dynamic raw) {
      if (raw is String) {
        final message = jsonDecode(raw) as Map<String, dynamic>;
        if (message['type'] == 'auth') {
          socket.add('{"__relay":"authed","role":"phone"}');
          socket.add('{"__relay":"peer_status","online":$pcOnline}');
          return;
        }
        if (message.containsKey('__relay')) return;
        if (message['type'] == 'secure_hello') {
          if (asRelay && !pcOnline) return;
          final offer = LinkOffer();
          link = SecureLink.pcSide(
            code,
            message['n'] as String,
            offer,
            phoneKey: exchangesKeys ? message['k'] as String : null,
          );
          socket.add(
            jsonEncode({
              'type': 'secure_ready',
              'v': 1,
              'n': offer.nonce,
              if (exchangesKeys) 'k': offer.publicKey,
            }),
          );
          return;
        }
        readable.add(raw);
        if (asRelay && !pcOnline) {
          socket.add('{"__relay":"queued","count":1}');
          return;
        }
        // Like the real PC: a plain hello is answered, and says that
        // this PC can encrypt.
        if (message['type'] == 'hello') {
          socket.add(
            jsonEncode({
              'type': 'hello_ack',
              'pcName': 'PC',
              'state': 'awake',
              'acks': true,
              'secure': 1,
            }),
          );
        }
        return;
      }
      final opened = link!.open(Uint8List.fromList(raw as List<int>));
      if (opened is! String) {
        // Microphone sound, behind its header of 16 bytes.
        heard.add((opened! as List<int>).sublist(16));
        return;
      }
      final message = jsonDecode(opened) as Map<String, dynamic>;
      switch (message['type']) {
        case 'hello':
          say({
            'type': 'hello_ack',
            'pcName': 'PC',
            'state': 'awake',
            'acks': true,
            'secure': 1,
            ...helloExtras,
          });
        case 'confirm_result':
          answersGiven.add(message);
        case 'file_put':
          filesPut.add(message['name'] as String);
        case 'ping' when answers:
          say({'type': 'pong', 'id': message['id']});
        case 'command' when message['needAck'] == true:
          commands.add(message);
          if (!answers) return;
          ran.add(message['id'] as String);
          say({'type': 'ack', 'id': message['id'], 'state': 'received'});
          say({
            'type': 'result',
            'id': message['id'],
            'ok': true,
            'message': 'Done: ${message['text']}',
          });
      }
    });
  }

  Future<void> dropAll() async {
    for (final socket in sockets) {
      await socket.close();
    }
    sockets.clear();
  }

  Future<void> stop() async {
    await dropAll();
    await server.close(force: true);
  }
}

Future<void> until(
  String what,
  bool Function() check, {
  int seconds = 9,
}) async {
  final watch = Stopwatch()..start();
  while (!check()) {
    if (watch.elapsed.inSeconds >= seconds) fail('never happened: $what');
    await Future<void>.delayed(const Duration(milliseconds: 20));
  }
}

PairingInfo wifi(FakePc pc, {bool secure = true, String? relayUrl}) =>
    PairingInfo(
      host: '127.0.0.1',
      port: pc.port,
      code: code,
      secure: secure,
      relayUrl: relayUrl,
      mode: relayUrl == null ? ConnectionMode.direct : ConnectionMode.relay,
    );

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  // Real sockets, not the test framework's fake HTTP client.
  HttpOverrides.global = null;
  // The floating bubble does not exist in a test.
  setUp(() {
    SharedPreferences.setMockInitialValues({});
    for (final name in [
      'remote_pc_agent/overlay',
      'remote_pc_agent/overlay_events',
    ]) {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(MethodChannel(name), (_) async => null);
    }
  });

  test('pairs encrypted, and learns the relay and the new address', () async {
    final pc = await FakePc.start();
    pc.helloExtras = {
      'lanHost': '192.168.0.77',
      'lanPort': 8766,
      'relayUrl': 'https://relay.example',
    };
    final app = AppController();
    expect(await app.tryPair(wifi(pc)), PairResult.ok);
    expect(app.pairing!.host, '192.168.0.77');
    expect(app.pairing!.port, 8766);
    expect(app.pairing!.hasRelay, isTrue);
    expect(app.sendCommand('open notepad'), SendResult.sent);
    await until(
      'the result',
      () => app.log.any((e) => e.text == 'Done: open notepad'),
    );
    expect(pc.readable, isEmpty, reason: 'nothing readable on the wire');
    app.dispose();
    await pc.stop();
  });

  test('an older PC without a key exchange still pairs', () async {
    final pc = await FakePc.start()
      ..exchangesKeys = false;
    final app = AppController();
    expect(await app.tryPair(wifi(pc)), PairResult.ok);
    app.dispose();
    await pc.stop();
  });

  test('a key exchange taken out on the way is noticed', () async {
    final pc = await FakePc.start()
      ..exchangesKeys = false
      ..helloExtras = {'kx': 1};
    final app = AppController();
    unawaited(app.tryPair(wifi(pc)));
    await until('the hello', () => pc.sayNow != null);
    await Future<void>.delayed(const Duration(milliseconds: 500));
    expect(app.isConnected, isFalse);
    app.dispose();
    await pc.stop();
  });

  test('a question from the PC is shown and answered on the bubble', () async {
    debugDefaultTargetPlatformOverride = TargetPlatform.android;
    addTearDown(() => debugDefaultTargetPlatformOverride = null);
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    final onBubble = <Map<Object?, Object?>>[];
    final notifications = <Object?>[];
    messenger.setMockMethodCallHandler(
      const MethodChannel('remote_pc_agent/overlay'),
      (call) async {
        if (call.method == 'setQuestion') {
          onBubble.add(call.arguments as Map<Object?, Object?>);
        }
        if (call.method == 'showNoticeNotification') {
          notifications.add((call.arguments as Map)['body']);
        }
        return null;
      },
    );
    Future<void> tapped(String event) => messenger.handlePlatformMessage(
      'remote_pc_agent/overlay_events',
      const StandardMethodCodec().encodeSuccessEnvelope({
        'event': event,
        'mode': 'bubble',
      }),
      (_) {},
    );
    final pc = await FakePc.start();
    final app = AppController();
    await app.init();
    expect(await app.tryPair(wifi(pc)), PairResult.ok);

    // Another app is in front: the bubble and a notification.
    app.appInFront = false;
    pc.sayNow!({
      'type': 'confirm',
      'id': 'q1',
      'message': 'Shut down the PC now?',
    });
    await until('the question', () => onBubble.isNotEmpty);
    expect(onBubble.last, {'text': 'Shut down the PC now?', 'yesNo': true});
    expect(notifications, ['Shut down the PC now?']);
    await tapped('confirmNo');
    await until('the answer', () => pc.answersGiven.isNotEmpty);
    expect(pc.answersGiven.single['approved'], isFalse);
    expect(app.pendingConfirm, isNull);
    await until('gone from the bubble', () => onBubble.last['text'] == null);

    // Out of time, or answered at the PC: it goes away here too.
    app.appInFront = true;
    pc.sayNow!({'type': 'confirm', 'id': 'q2', 'message': 'Close the tab?'});
    await until('the second question', () => app.pendingConfirm != null);
    pc.sayNow!({'type': 'question_closed', 'id': 'q2'});
    await until(
      'closed',
      () => app.pendingConfirm == null && onBubble.last['text'] == null,
    );
    expect(notifications, hasLength(1), reason: 'the app itself was in front');
    app.dispose();
    await pc.stop();
    debugDefaultTargetPlatformOverride = null;
  });

  test('Mute sends silence, and the next talk is heard again', () async {
    debugDefaultTargetPlatformOverride = TargetPlatform.android;
    addTearDown(() => debugDefaultTargetPlatformOverride = null);
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    final told = <Object?>[];
    messenger.setMockMethodCallHandler(
      const MethodChannel('remote_pc_agent/overlay'),
      (call) async {
        if (call.method == 'setMuted') {
          told.add((call.arguments as Map)['muted']);
        }
        return null;
      },
    );
    Future<void> bubble(String event, {bool muted = false}) =>
        messenger.handlePlatformMessage(
          'remote_pc_agent/overlay_events',
          const StandardMethodCodec().encodeSuccessEnvelope({
            'event': event,
            'mode': 'talking',
            'muted': muted,
          }),
          (_) {},
        );
    Future<void> speak() => messenger.handlePlatformMessage(
      'remote_pc_agent/audio_up',
      ByteData.sublistView(Uint8List.fromList(List.filled(1280, 7))),
      (_) {},
    );
    final pc = await FakePc.start();
    final app = AppController();
    await app.init();
    expect(await app.tryPair(wifi(pc)), PairResult.ok);
    app.setVoiceMuted(true);
    expect(app.voiceMuted, isFalse, reason: 'there is no talk yet');

    await bubble('talkRequested');
    await until('Talk began', () => app.voiceActive);
    pc.sayNow!({'type': 'voice_ready'});
    await until('it listens', () => app.talkLine == app.strings.listening);
    await speak();
    await until('the voice', () => pc.heard.length == 1);
    expect(pc.heard.last, everyElement(7));

    app.setVoiceMuted(true);
    expect(told, [true]);
    expect(app.talkLine, app.strings.mutedNow);
    await speak();
    await until('the silence', () => pc.heard.length == 2);
    expect(pc.heard.last, everyElement(0));

    // Unmute on the floating button counts here too.
    await bubble('muteChanged');
    await until('unmuted', () => !app.voiceMuted);
    await speak();
    await until('the voice again', () => pc.heard.length == 3);
    expect(pc.heard.last, everyElement(7));

    app.setVoiceMuted(true);
    await bubble('stopRequested');
    await until('the end', () => !app.voiceActive);
    await bubble('talkRequested');
    await until('the next talk', () => app.voiceActive);
    expect(app.voiceMuted, isFalse);
    app.dispose();
    await pc.stop();
    debugDefaultTargetPlatformOverride = null;
  });

  test(
    'Talk works without a Gemini key, with the speech of the phone',
    () async {
      debugDefaultTargetPlatformOverride = TargetPlatform.android;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
      final messenger =
          TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
      final calls = <String>[];
      messenger.setMockMethodCallHandler(
        const MethodChannel('remote_pc_agent/overlay'),
        (call) async {
          calls.add(call.method);
          return null;
        },
      );
      final pc = await FakePc.start();
      final speech = FakeSpeech();
      final app = AppController()..phoneSpeech = speech;
      await app.init();
      expect(await app.tryPair(wifi(pc)), PairResult.ok);

      await messenger.handlePlatformMessage(
        'remote_pc_agent/overlay_events',
        const StandardMethodCodec().encodeSuccessEnvelope({
          'event': 'talkRequested',
          'mode': 'connecting',
        }),
        (_) {},
      );
      await until('Talk began', () => app.voiceActive);
      pc.sayNow!({
        'type': 'voice_error',
        'message': 'No Gemini key on the PC yet.',
      });
      await until('the phone listens', () => speech.isListening);
      expect(calls, contains('phoneSpeech'));
      expect(calls, isNot(contains('voiceFailed')));

      speech.say('notepad open koro');
      await until(
        'the result',
        () => app.log.any((e) => e.text == 'Done: notepad open koro'),
      );
      expect(app.voiceActive, isFalse);
      expect(speech.isListening, isFalse);
      expect(pc.count('notepad open koro'), 1);
      app.dispose();
      await pc.stop();
      debugDefaultTargetPlatformOverride = null;
    },
  );

  for (final cancelDuringSetup in [true, false]) {
    test(
      cancelDuringSetup
          ? 'Stop during overlay setup prevents a late microphone start'
          : 'Incomplete phone speech never runs as a command',
      () async {
        debugDefaultTargetPlatformOverride = TargetPlatform.android;
        addTearDown(() => debugDefaultTargetPlatformOverride = null);
        final messenger =
            TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
        const channel = MethodChannel('remote_pc_agent/overlay');
        final entered = Completer<void>();
        final release = Completer<void>();
        messenger.setMockMethodCallHandler(channel, (call) async {
          if (call.method == 'phoneSpeech') {
            entered.complete();
            await release.future;
          }
          return null;
        });
        addTearDown(() => messenger.setMockMethodCallHandler(channel, null));
        final pc = await FakePc.start();
        addTearDown(pc.stop);
        final speech = FakeSpeech();
        final app = AppController()..phoneSpeech = speech;
        addTearDown(app.dispose);
        await app.init();
        expect(await app.tryPair(wifi(pc)), PairResult.ok);
        await messenger.handlePlatformMessage(
          'remote_pc_agent/overlay_events',
          const StandardMethodCodec().encodeSuccessEnvelope({
            'event': 'talkRequested',
            'mode': 'connecting',
          }),
          (_) {},
        );
        await until('talk began', () => app.voiceActive);
        pc.sayNow!({'type': 'voice_error', 'message': 'No Gemini key'});
        await entered.future.timeout(const Duration(seconds: 4));
        if (cancelDuringSetup) app.stopAll();
        release.complete();
        if (!cancelDuringSetup) {
          await until('phone started', () => speech.isListening);
          speech._words!('open the', false);
          speech._done!();
          speech.say('late result');
        }
        await Future<void>.delayed(const Duration(milliseconds: 100));
        expect(speech.isListening, isFalse);
        expect(app.voiceActive, isFalse);
        expect(pc.count('open the'), 0);
        expect(pc.count('late result'), 0);
      },
    );
  }

  test('a PC paired by typing the code is upgraded on the spot', () async {
    final pc = await FakePc.start();
    final app = AppController();
    expect(await app.tryPair(wifi(pc, secure: false)), PairResult.ok);
    expect(app.pairing!.secure, isTrue);
    expect(pc.readable, hasLength(1), reason: 'only the first hello');
    app.dispose();
    await pc.stop();
  });

  test(
    'a command given while the connection is down still arrives once',
    () async {
      final pc = await FakePc.start();
      final app = AppController();
      await app.tryPair(wifi(pc));
      await pc.dropAll();
      await until('noticed', () => app.linkState == LinkState.reconnecting);
      expect(app.isConnected, isFalse);
      expect(app.sendCommand('open notepad'), SendResult.waiting);
      await until(
        'the result',
        () => app.log.any((e) => e.text == 'Done: open notepad'),
      );
      expect(pc.count('open notepad'), 1);
      app.dispose();
      await pc.stop();
    },
  );

  test('off Wi-Fi it uses the relay, and says when the PC is off', () async {
    final relay = await FakePc.start()
      ..asRelay = true;
    final app = AppController()..lanProbe = (_, _) async => false;
    final info = PairingInfo(
      host: '192.168.0.130',
      port: 8765,
      code: code,
      secure: true,
      mode: ConnectionMode.relay,
      relayUrl: 'http://127.0.0.1:${relay.port}',
    );
    expect(await app.tryPair(info), PairResult.ok);
    expect(app.routeLabel, app.strings.overRelay);

    relay.pcOnline = false;
    relay.sockets.last.add('{"__relay":"peer_offline"}');
    await until('PC off', () => app.linkState == LinkState.pcOffline);
    expect(app.isConnected, isFalse, reason: 'the relay alone is not the PC');
    expect(app.sendCommand('lock the pc'), SendResult.kept);
    await until('kept', () => app.log.first.text == app.strings.keptForPc);
    expect(relay.readable.single, isNot(contains('lock')));

    relay.pcOnline = true;
    relay.sockets.last.add('{"__relay":"peer_online"}');
    await until('back', () => app.isConnected);
    app.dispose();
    await relay.stop();
  });

  test('at home it takes Wi-Fi even when paired through the relay', () async {
    final pc = await FakePc.start();
    final app = AppController();
    expect(
      await app.tryPair(wifi(pc, relayUrl: 'http://127.0.0.1:1')),
      PairResult.ok,
    );
    expect(app.routeLabel, app.strings.overWifi);
    app.dispose();
    await pc.stop();
  });

  test('a silent relay is not a connection', () async {
    final relay = await FakePc.start()
      ..asRelay = true;
    final connection = RelayConnection(
      relayUrl: 'http://127.0.0.1:${relay.port}',
      pingEvery: const Duration(milliseconds: 50),
      silenceLimit: const Duration(milliseconds: 200),
    );
    final events = <PcEvent>[];
    connection.events.listen(events.add);
    await connection.connect(
      const PairingInfo(host: '', port: 8765, code: code, secure: true),
    );
    await until('dropped', () => events.whereType<TransportDown>().isNotEmpty);
    expect(connection.isOpen, isFalse);
    await connection.dispose();
    await relay.stop();
  });

  group('delivery', () {
    late List<Map<String, Object?>> out;
    late List<String> lost;
    late int dead;
    CommandDelivery make() => CommandDelivery(
      send: (m) {
        out.add(m);
        return true;
      },
      onDead: () => dead++,
      onNotDelivered: lost.add,
      ackLimit: const Duration(milliseconds: 40),
      waitLimit: const Duration(milliseconds: 400),
    );
    Future<void> pause(int ms) =>
        Future<void>.delayed(Duration(milliseconds: ms));
    setUp(() {
      out = [];
      lost = [];
      dead = 0;
    });

    test('no confirmation: once more, then the connection is dead', () async {
      final d = make()..connected(pcConfirms: true);
      d.add(PhoneMessages.command('a', 'x'), label: 'x');
      await pause(150);
      expect(out, hasLength(2));
      expect(out.map((m) => m['id']).toSet(), {'a'});
      expect(dead, 1);
      await pause(400);
      expect(lost, ['x']);
    });

    test(
      'pending commands are bounded and duplicate ids do not replace work',
      () {
        final d = make();
        addTearDown(d.clear);
        for (var i = 0; i < CommandDelivery.maxPending; i++) {
          expect(
            d.add(PhoneMessages.command('$i', 'open'), label: 'open'),
            isTrue,
          );
        }
        expect(
          d.add(PhoneMessages.command('new', 'open'), label: 'open'),
          isFalse,
        );
        d.onResult('1');
        expect(
          d.add(PhoneMessages.command('0', 'other'), label: 'other'),
          isFalse,
        );
        expect(
          d.add(PhoneMessages.command('new', 'open'), label: 'open'),
          isTrue,
        );
      },
    );

    test('a started command is asked about, not started again', () async {
      final d = make()..connected(pcConfirms: true);
      d.add(PhoneMessages.command('a', 'restart'), label: 'restart');
      d.onAck('a');
      d.disconnected();
      d.connected(pcConfirms: true);
      expect(out.last['seen'], isTrue);
      d.onAck('a');
      d.onResult('a');
      d.connected(pcConfirms: true);
      expect(out, hasLength(2));
    });

    test('an older PC never gets the same command twice', () {
      final d = make()..connected(pcConfirms: false);
      expect(d.add(PhoneMessages.command('a', 'x'), label: 'x'), isTrue);
      d.disconnected();
      d.connected(pcConfirms: false);
      expect(out, hasLength(1));
      expect(out.single.containsKey('needAck'), isFalse);
    });

    test('Stop drops what is still waiting', () {
      final d = make();
      d.add(PhoneMessages.command('a', 'x'), label: 'x');
      d.clear();
      d.connected(pcConfirms: true);
      expect(out, isEmpty);
    });
  });
}
