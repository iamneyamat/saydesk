import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:remote_pc_agent/protocol.dart';
import 'package:remote_pc_agent/state/app_controller.dart';

void main() {
  late AppController controller;
  setUp(() {
    controller = AppController()..debugMarkConnected();
    addTearDown(controller.dispose);
  });

  void picture({bool masked = false, int width = 640}) {
    controller.debugHandleEvent(
      FrameReceived(
        bytes: Uint8List(1),
        width: width,
        height: 480,
        masked: masked,
      ),
    );
  }

  const mark = AnnotationReceived(x: 0.2, y: 0.5, label: 'Save');

  test('late voice events cannot revive a stopped session', () {
    controller.debugHandleEvent(const VoiceReady());
    controller.debugHandleEvent(
      const VoiceTranscript(
        sessionId: 42,
        role: 'assistant',
        text: 'Old session',
      ),
    );
    expect(controller.voiceReady, isFalse);
    expect(controller.log, isEmpty);
  });

  test('a masked or resized desktop clears the previous target', () {
    picture();
    expect(controller.canPoint, isTrue);
    controller.debugHandleEvent(mark);
    picture(width: 320);
    expect(controller.annotation, isNull);
    controller.debugHandleEvent(mark);
    picture(width: 320, masked: true);
    expect(controller.annotation, isNull);
    expect(controller.canPoint, isFalse);
  });

  test('Stop removes the picture and its target', () {
    picture();
    controller.debugHandleEvent(mark);
    controller.stopAll();
    expect(controller.frameBytes, isNull);
    expect(controller.annotation, isNull);
    expect(controller.canPoint, isFalse);
  });

  test('Stop ends the work, not the live view', () {
    controller.setLive(enabled: true);
    picture();
    controller.debugHandleEvent(mark);
    controller.stopAll();
    expect(controller.liveEnabled, isTrue);
    expect(controller.frameBytes, isNotNull);
    expect(controller.annotation, isNull);
  });

  testWidgets('a target expires without another frame', (tester) async {
    picture();
    controller.debugHandleEvent(mark);
    expect(controller.annotation, isNotNull);
    await tester.pump(const Duration(seconds: 7));
    expect(controller.annotation, isNull);
  });
}
