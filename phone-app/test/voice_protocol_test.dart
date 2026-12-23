/// Voice session protocol (v2): binary audio frames and the JSON
/// control messages around them. The PC side implements the same
/// format from OVERLAY-VOICE.md, so these tests pin the wire shape.
library;

import 'dart:convert';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:remote_pc_agent/protocol.dart';
import 'package:remote_pc_agent/services/overlay_service.dart';

void main() {
  group('VoiceFrame binary format', () {
    test('mic frame header is exactly the documented 16 bytes', () {
      final pcm = Uint8List(1280); // 40 ms of 16 kHz s16le
      final frame = VoiceFrame(
        kind: VoiceFrame.kindMic,
        flags: 0,
        sequence: 7,
        sessionId: 0x01020304,
        pcm: pcm,
      ).encode();

      expect(frame.length, 16 + 1280);
      expect(frame.sublist(0, 4), [0x52, 0x50, 0x41, 0x31]); // "RPA1"
      expect(frame[4], 1); // kind: mic
      expect(frame[5], 0); // flags
      final view = ByteData.view(frame.buffer);
      expect(view.getUint16(6, Endian.little), 16); // header length
      expect(view.getUint32(8, Endian.little), 7); // sequence
      expect(view.getUint32(12, Endian.little), 0x01020304); // session
    });

    test('reply frame round-trips through decode', () {
      final pcm = Uint8List.fromList(List.generate(1920, (i) => i % 251));
      final encoded = VoiceFrame(
        kind: VoiceFrame.kindReply,
        flags: 1,
        sequence: 4294967295,
        sessionId: 42,
        pcm: pcm,
      ).encode();
      final decoded = decodeVoiceFrame(encoded);
      expect(decoded, isNotNull);
      expect(decoded!.kind, VoiceFrame.kindReply);
      expect(decoded.flags, 1);
      expect(decoded.sequence, 4294967295);
      expect(decoded.sessionId, 42);
      expect(decoded.pcm, pcm);
    });

    test('unknown binary is dropped, not crashed on', () {
      expect(decodeVoiceFrame(const []), isNull);
      expect(decodeVoiceFrame(Uint8List(8)), isNull);
      expect(
        decodeVoiceFrame(Uint8List.fromList('not audio at all....'.codeUnits)),
        isNull,
      );
      // Right magic, impossible header length.
      final bad = VoiceFrame(
        kind: 1,
        flags: 0,
        sequence: 0,
        sessionId: 1,
        pcm: Uint8List(10),
      ).encode();
      bad[6] = 0xff;
      bad[7] = 0xff;
      expect(decodeVoiceFrame(bad), isNull);
    });
  });

  group('voice JSON messages', () {
    test('voice_start carries format the PC needs', () {
      final message = PhoneMessages.voiceStart('v1', 123, quiet: true);
      expect(message, {
        'type': 'voice_start',
        'quiet': true,
        'id': 'v1',
        'sessionId': 123,
        'format': 'pcm_s16le',
        'sampleRate': 16000,
        'channels': 1,
        'chunkMs': 40,
      });
      expect(PhoneMessages.voiceStop(123), {
        'type': 'voice_stop',
        'sessionId': 123,
      });
      expect(PhoneMessages.voiceInterrupt(123), {
        'type': 'voice_interrupt',
        'sessionId': 123,
      });
    });

    test('PC voice messages decode to events', () {
      expect(
        decodePcMessage('{"type":"voice_ready","sessionId":5}'),
        isA<VoiceReady>().having((e) => e.sessionId, 'sessionId', 5),
      );
      expect(
        decodePcMessage(
          '{"type":"voice_error","sessionId":5,"message":"No key"}',
        ),
        isA<VoiceError>().having((e) => e.message, 'message', 'No key'),
      );
      expect(
        decodePcMessage(
          '{"type":"voice_state","sessionId":5,"state":"speaking"}',
        ),
        isA<VoiceStateChanged>().having((e) => e.state, 'state', 'speaking'),
      );
      expect(
        decodePcMessage(
          jsonEncode({
            'type': 'voice_transcript',
            'sessionId': 5,
            'role': 'assistant',
            'text': 'Chrome খুলেছি',
            'final': true,
          }),
        ),
        isA<VoiceTranscript>()
            .having((e) => e.role, 'role', 'assistant')
            .having((e) => e.text, 'text', 'Chrome খুলেছি'),
      );
      expect(
        decodePcMessage('{"type":"voice_flush","sessionId":5}'),
        isA<VoiceFlush>(),
      );
      // Empty transcript is ignored.
      expect(decodePcMessage('{"type":"voice_transcript","text":""}'), isNull);
    });
  });

  group('OverlayState', () {
    test('parses native state map', () {
      final state = OverlayState.fromMap({
        'supported': true,
        'canDrawOverlays': true,
        'micPermission': true,
        'notificationPermission': false,
        'mode': 'armed',
        'statusText': 'Listening',
        'errorText': null,
      });
      expect(state.mode, OverlayMode.armed);
      expect(state.bubbleVisible, isTrue);
      expect(state.alwaysListening, isTrue);
      expect(state.notificationPermission, isFalse);
    });

    test('tap talk does not claim always listening', () {
      // A tap-started session is talking too, but always listening
      // is a separate opt-in; the switch must stay off.
      final state = OverlayState.fromMap({
        'supported': true,
        'mode': 'talking',
        'alwaysListening': false,
      });
      expect(state.mode, OverlayMode.talking);
      expect(state.alwaysListening, isFalse);
      final armedTalk = OverlayState.fromMap({
        'mode': 'talking',
        'alwaysListening': true,
      });
      expect(armedTalk.alwaysListening, isTrue);
    });

    test('unknown mode falls back to off', () {
      final state = OverlayState.fromMap({'mode': 'something-new'});
      expect(state.mode, OverlayMode.off);
      expect(state.bubbleVisible, isFalse);
    });
  });
}
