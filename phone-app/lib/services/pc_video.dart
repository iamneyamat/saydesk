/// The PC screen's video: hands the frames to the Android decoder and
/// gives back a texture to show. See VideoPlayer.kt for the other side.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

class PcVideo {
  static const _control = MethodChannel('remote_pc_agent/video');
  static const _frames = BasicMessageChannel<ByteData>(
    'remote_pc_agent/video_frames',
    BinaryCodec(),
  );

  /// This phone cannot play the video; the PC must send pictures.
  VoidCallback? onFailed;

  /// Android took the picture away (the app was in the background).
  VoidCallback? onLost;

  bool get supported =>
      !kIsWeb && defaultTargetPlatform == TargetPlatform.android;

  Future<void> _onCall(MethodCall call) async {
    if (call.method == 'failed') onFailed?.call();
    if (call.method == 'lost') onLost?.call();
  }

  /// Get ready for a video of this size. Null = not possible here.
  /// Frames may be pushed right away, without waiting for the answer.
  Future<int?> open(int width, int height) async {
    _control.setMethodCallHandler(_onCall);
    try {
      return await _control.invokeMethod<int>('open', {
        'width': width,
        'height': height,
      });
    } on PlatformException {
      return null;
    } on MissingPluginException {
      return null;
    }
  }

  void push(int atMs, Uint8List data) {
    final message = ByteData(4 + data.length)
      ..setUint32(0, atMs & 0xffffffff, Endian.little);
    message.buffer.asUint8List(4).setAll(0, data);
    unawaited(_frames.send(message).then((_) {}, onError: (_) {}));
  }

  Future<void> close() async {
    try {
      await _control.invokeMethod<void>('close');
    } on PlatformException {
      // Nothing was open.
    } on MissingPluginException {
      // No Android side (tests).
    }
  }
}
