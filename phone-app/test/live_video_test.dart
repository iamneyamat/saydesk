/// The PC's screen as video: reading the frames, showing them, and what
/// happens when this phone cannot play them.
library;

import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:remote_pc_agent/protocol.dart';
import 'package:remote_pc_agent/state/app_controller.dart';
import 'package:remote_pc_agent/widgets/live_picture.dart';

Uint8List _frame(String words, {bool key = false}) {
  final head = ByteData(VideoFrame.headerLength)
    ..setUint32(0, 0x53445631)
    ..setUint8(4, key ? 1 : 0)
    ..setUint16(6, VideoFrame.headerLength, Endian.little)
    ..setUint32(8, 7, Endian.little)
    ..setUint32(12, 1500, Endian.little);
  return Uint8List.fromList([...head.buffer.asUint8List(), ...words.codeUnits]);
}

void main() {
  const control = MethodChannel('remote_pc_agent/video');
  final calls = <String>[];
  final played = <String>[];
  int? texture;
  late AppController app;

  setUp(() {
    TestWidgetsFlutterBinding.ensureInitialized();
    calls.clear();
    played.clear();
    texture = 5;
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(control, (call) async {
      calls.add(call.method);
      return call.method == 'open' ? texture : null;
    });
    messenger.setMockMessageHandler('remote_pc_agent/video_frames', (
      message,
    ) async {
      final bytes = message!.buffer.asUint8List(message.offsetInBytes);
      played.add(String.fromCharCodes(bytes.skip(4)));
      return null;
    });
    app = AppController()
      ..debugMarkConnected()
      ..setLive(enabled: true);
    addTearDown(app.dispose);
  });

  Future<void> start() async {
    app.debugHandleEvent(const VideoStarted(width: 1280, height: 720));
    await Future<void>.delayed(Duration.zero);
  }

  test('a frame is read with its header', () {
    final frame = decodeVideoFrame(_frame('abc', key: true))!;
    expect((frame.key, frame.sequence, frame.atMs), (true, 7, 1500));
    expect(String.fromCharCodes(frame.data), 'abc');
    expect(decodeVideoFrame(Uint8List(16)), isNull);
    expect(decodeVideoFrame(Uint8List(3)), isNull);
    expect(decodeVoiceFrame(_frame('abc')), isNull);
  });

  test('the PC is asked for video, an older one still understands', () {
    final asked = PhoneMessages.stream(
      enabled: true,
      fps: 15,
      width: 1280,
      video: true,
    );
    expect(asked, {
      'type': 'stream',
      'enabled': true,
      'fps': 15,
      'width': 1280,
      'video': 'h264',
    });
    expect(
      PhoneMessages.stream(enabled: true, fps: 5).containsKey('video'),
      isFalse,
    );
  });

  test('frames are played and keep the picture fresh', () async {
    await start();
    expect(app.videoTexture, 5);
    app.debugHandleEvent(VoiceAudioReceived(_frame('abc', key: true)));
    await Future<void>.delayed(Duration.zero);
    expect(played, ['abc']);
    expect(app.canPoint, isTrue);
    // Nothing moved: nothing to play, but the picture is still true.
    app.debugHandleEvent(VoiceAudioReceived(_frame('')));
    await Future<void>.delayed(Duration.zero);
    expect(played, ['abc']);
    expect(app.canPoint, isTrue);
  });

  test('a private window hides the screen until the video is back', () async {
    await start();
    final hidden = decodePcMessage(
      '{"type":"frame","data":"","width":1280,"height":720,'
      '"fps":15,"masked":true,"maskReason":"password_field"}',
    );
    app.debugHandleEvent(hidden!);
    expect((app.videoTexture, app.hasPicture), (null, true));
    expect((app.screenHidden, app.canPoint), (true, false));
    app.debugHandleEvent(VoiceAudioReceived(_frame('secret')));
    await Future<void>.delayed(Duration.zero);
    expect(played, isEmpty);
    await start();
    expect((app.screenHidden, app.videoTexture), (false, 5));
  });

  test('a screenshot does not stop the video', () async {
    await start();
    app.debugHandleEvent(
      FrameReceived(bytes: Uint8List(1), width: 1920, height: 1080),
    );
    expect((app.videoTexture, app.frameWidth), (5, 1280));
    // Live pictures instead of video: the PC could not go on filming.
    app.debugHandleEvent(
      FrameReceived(bytes: Uint8List(1), width: 1920, height: 1080, live: true),
    );
    expect((app.videoTexture, app.frameWidth), (null, 1920));
    expect(calls.last, 'close');
  });

  test('a phone that cannot play it leaves the video', () async {
    texture = null;
    await start();
    expect((app.videoTexture, app.hasPicture), (null, false));
    app.debugHandleEvent(VoiceAudioReceived(_frame('abc')));
    await Future<void>.delayed(Duration.zero);
    expect(played, isEmpty);
  });

  test('the view stops in the background and when it is turned off', () async {
    await start();
    app.onAppHidden();
    expect(app.hasPicture, isFalse);
    // What was still on its way does not bring it back.
    await start();
    expect(app.hasPicture, isFalse);
    app.onAppResumed();
    await start();
    expect(app.videoTexture, 5);
    app.setLive(enabled: false);
    expect(app.hasPicture, isFalse);
    expect(calls.last, 'close');
  });

  testWidgets('video and hidden screen are drawn', (tester) async {
    Future<void> show() => tester.pumpWidget(
      MaterialApp(
        home: ListenableBuilder(
          listenable: app,
          builder: (_, _) => LivePicture(controller: app, onSent: (_) {}),
        ),
      ),
    );
    app.debugHandleEvent(const VideoStarted(width: 1280, height: 720));
    await tester.pump();
    await show();
    expect(find.byType(Texture), findsOneWidget);
    app.debugHandleEvent(
      FrameReceived(
        bytes: Uint8List(0),
        width: 1280,
        height: 720,
        masked: true,
        live: true,
      ),
    );
    await tester.pump();
    expect(find.byType(Texture), findsNothing);
    expect(find.text(app.strings.screenHidden), findsOneWidget);
  });
}
