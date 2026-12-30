/// Full screen view: everything a person needs to work on the PC from
/// the phone goes out as the right message, and leaving puts things back.
library;

import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:remote_pc_agent/protocol.dart';
import 'package:remote_pc_agent/screens/home_screen.dart';
import 'package:remote_pc_agent/screens/live_full_screen.dart';
import 'package:remote_pc_agent/screens/live_tab.dart';
import 'package:remote_pc_agent/services/voice_service.dart';
import 'package:remote_pc_agent/state/app_controller.dart';

/// The phone's own speech service, with words put in by the test.
class _Speech implements VoiceService {
  void Function(String, bool)? words;
  void Function()? done;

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
    words = onWords;
    done = onDone;
    return localeId;
  }

  @override
  Future<void> stop() async {
    isListening = false;
    done?.call();
  }
}

class _Recorder extends AppController {
  final sent = <String>[];
  Offset? from;
  Offset? to;

  @override
  bool sendClick(
    double x,
    double y, {
    bool rightButton = false,
    bool doubleClick = false,
  }) {
    sent.add('click');
    return true;
  }

  @override
  bool sendScroll(int amount, {double? x, double? y}) {
    sent.add('scroll $amount');
    return true;
  }

  @override
  bool sendDrag(Offset from, Offset to) {
    sent.add('drag');
    this.from = from;
    this.to = to;
    return true;
  }

  @override
  bool sendTyping(String text) {
    sent.add('type $text');
    return true;
  }

  @override
  bool sendKey(String keys) {
    sent.add('key $keys');
    return true;
  }

  @override
  SendResult sendCommand(String text, {bool canWait = true}) {
    sent.add('command $text');
    return SendResult.sent;
  }

  @override
  bool stopAll() {
    sent.add('stop');
    super.stopAll();
    return true;
  }
}

final _png = base64Decode(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8Xw8AAwMCAO+ip1sAAAAASUVORK5CYII=',
);

void main() {
  late _Recorder controller;
  late List<Object?> orientations;

  Future<void> open(
    WidgetTester tester, {
    Size size = const Size(800, 360),
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    orientations = [];
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'SystemChrome.setPreferredOrientations') {
          orientations.add(call.arguments);
        }
        return null;
      },
    );
    // No floating button in a test.
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      const MethodChannel('remote_pc_agent/overlay'),
      (_) async => null,
    );
    controller = _Recorder()
      ..debugSetFrame(_png, 1920, 1080)
      ..debugMarkConnected();
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(body: LiveTab(controller: controller)),
      ),
    );
    await tester.tap(find.text('Full screen'));
    await tester.pumpAndSettle();
  }

  testWidgets('it opens on its side with live on, and leaving undoes both', (
    tester,
  ) async {
    await open(tester);
    expect(controller.liveEnabled, isTrue);
    expect(controller.liveFps, greaterThanOrEqualTo(5));
    expect(orientations.last.toString(), contains('landscape'));
    // The picture uses the phone's whole height.
    expect(tester.getSize(find.byType(Image)).height, 360);
    await tester.tap(find.byTooltip('Turn the screen'));
    await tester.pump();
    expect(orientations.last.toString(), contains('portraitUp'));
    await tester.tap(find.byTooltip('Leave full screen'));
    await tester.pumpAndSettle();
    expect(find.text('Full screen'), findsOneWidget);
    expect(controller.liveEnabled, isFalse);
    expect(orientations.last, isEmpty);
  });

  testWidgets('typing, keys and commands', (tester) async {
    await open(tester);
    await tester.tap(find.byTooltip('Type and keys'));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField), 'hello');
    await tester.tap(find.text('Type it'));
    await tester.pump();
    expect(
      tester.widget<TextField>(find.byType(TextField)).controller!.text,
      '',
    );
    await tester.tap(find.text('Enter'));
    await tester.enterText(find.byType(TextField), 'open notepad');
    await tester.tap(find.text('Do it'));
    await tester.pump(const Duration(seconds: 4));
    expect(controller.sent, [
      'type hello',
      'key enter',
      'command open notepad',
    ]);
  });

  testWidgets('one finger scrolls, and drags when drag is on', (tester) async {
    await open(tester);
    final centre = tester.getCenter(find.byType(Image));
    await tester.dragFrom(centre, const Offset(0, -150));
    await tester.pump(const Duration(milliseconds: 400));
    expect(controller.sent.where((s) => s.startsWith('scroll')), isNotEmpty);
    controller.sent.clear();
    await tester.tap(find.byTooltip('Drag with one finger'));
    await tester.pump();
    await tester.timedDragFrom(
      centre,
      const Offset(120, 40),
      const Duration(milliseconds: 300),
    );
    await tester.pump(const Duration(seconds: 4));
    expect(controller.sent, ['drag']);
    expect(controller.from!.dx, closeTo(0.5, 0.05));
    expect(controller.to!.dx, greaterThan(controller.from!.dx + 0.1));
  });

  testWidgets('what is said while watching reaches the PC', (tester) async {
    await open(tester);
    final speech = controller.phoneSpeech = _Speech();
    await tester.tap(find.text('Talk'));
    await tester.pump();
    expect(find.text('Listening. Say what to do.'), findsOneWidget);
    speech.words!('open paint', false);
    await tester.pump();
    expect(find.text('You: open paint'), findsOneWidget);
    // Done speaking: a second tap must send the words, not lose them.
    await tester.tap(find.text('Stop talking'));
    await tester.pump(const Duration(seconds: 4));
    expect(controller.sent, ['command open paint']);
    expect(controller.talking, isFalse);
    expect(controller.liveEnabled, isTrue, reason: 'the view stays');

    // A pause ends it too, and nothing is sent twice.
    controller.sent.clear();
    await tester.tap(find.text('Talk'));
    await tester.pump();
    speech.words!('scroll down', true);
    speech.done!();
    speech.done!();
    await tester.pump(const Duration(seconds: 4));
    expect(controller.sent, ['command scroll down']);

    // Stop throws away what was said.
    controller.sent.clear();
    await tester.tap(find.text('Talk'));
    await tester.pump();
    speech.words!('delete it', false);
    await tester.tap(find.byTooltip('Stop everything'));
    await tester.pump(const Duration(seconds: 4));
    expect(controller.sent, ['stop']);
  });

  testWidgets('a yes or no is answered without leaving the view', (
    tester,
  ) async {
    await open(tester);
    controller.debugHandleEvent(
      decodePcMessage(
        '{"type":"result","id":"x","ok":false,"message":"Close it?",'
        '"needsConfirmation":true}',
      )!,
    );
    await tester.pump();
    expect(find.text('Close it?'), findsOneWidget);
    await tester.tap(find.text('Yes'));
    await tester.pump(const Duration(seconds: 4));
    expect(controller.sent, ['command yes']);
  });

  testWidgets('talk is on the small live view too', (tester) async {
    await open(tester);
    await tester.tap(find.byTooltip('Leave full screen'));
    await tester.pumpAndSettle();
    final speech = controller.phoneSpeech = _Speech();
    await tester.tap(find.text('Talk'));
    await tester.pump();
    speech.words!('open paint', false);
    await tester.pump();
    expect(find.text('You: open paint'), findsOneWidget);
    await tester.tap(find.text('Stop talking'));
    await tester.pump();
    expect(controller.sent, ['command open paint']);
  });

  testWidgets('Stop ends the work but not the view', (tester) async {
    await open(tester);
    await tester.tap(find.byTooltip('Stop everything'));
    await tester.pump(const Duration(seconds: 4));
    expect(controller.sent, ['stop']);
    expect(controller.liveEnabled, isTrue);
  });

  testWidgets('a permission question comes up over the full screen', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(800, 360);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final controller = _Recorder()..debugSetFrame(_png, 1920, 1080);
    await tester.pumpWidget(
      MaterialApp(home: HomeScreen(controller: controller)),
    );
    tester
        .state<NavigatorState>(find.byType(Navigator))
        .push(
          MaterialPageRoute<void>(
            builder: (_) => LiveFullScreen(controller: controller),
          ),
        );
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    controller.debugHandleEvent(
      const ConfirmRequested(id: 'c1', message: 'Delete this file?'),
    );
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    expect(find.text('Delete this file?'), findsOneWidget);
    await tester.tap(find.text(controller.strings.no));
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    expect(find.text('Delete this file?'), findsNothing);
    expect(controller.pendingConfirm, isNull);
    expect(find.byType(LiveFullScreen), findsOneWidget);
  });

  testWidgets('it fits upright and with the keyboard open', (tester) async {
    await open(tester, size: const Size(360, 780));
    await tester.tap(find.byTooltip('Type and keys'));
    tester.view.viewInsets = const FakeViewPadding(bottom: 300);
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    tester.view.physicalSize = const Size(800, 360);
    tester.view.viewInsets = const FakeViewPadding(bottom: 200);
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
  });
}
