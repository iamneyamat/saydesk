/// Floating bubble + voice bridge to the native Android service.
///
/// The bubble, microphone and speaker live in a native Kotlin
/// foreground service (see android/.../overlay/). This class is the
/// Dart side of three platform channels:
///
/// - MethodChannel `remote_pc_agent/overlay`: commands + state query.
/// - EventChannel `remote_pc_agent/overlay_events`: native state
///   changes and user actions on the bubble (talk / stop / interrupt).
/// - BasicMessageChannel `remote_pc_agent/audio_up` (binary):
///   microphone PCM 16 kHz from native, 40 ms chunks (1280 bytes).
/// - BasicMessageChannel `remote_pc_agent/audio_down` (binary):
///   reply PCM 24 kHz to native for playback.
///
/// On non-Android platforms every call is a safe no-op and the state
/// reports `supported: false`, so the rest of the app keeps working.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

/// What the native bubble/service is doing right now.
enum OverlayMode {
  /// Service not running, no bubble.
  off,

  /// Bubble visible, microphone off. Tap the bubble to talk.
  bubble,

  /// Always listening is on: microphone open, waiting for speech.
  /// Nothing leaves the phone until speech is detected.
  armed,

  /// Speech/tap happened, voice session is starting on the PC.
  connecting,

  /// Voice session live: mic streaming to PC, replies playing.
  talking,
}

/// What the PC brain is doing, mirrored on the bubble so the user
/// can see it from any app: idle, working, thinking or paused.
enum BubbleBrainState { idle, working, thinking, paused }

class OverlayState {
  const OverlayState({
    this.supported = false,
    this.canDrawOverlays = false,
    this.micPermission = false,
    this.notificationPermission = false,
    this.mode = OverlayMode.off,
    this.alwaysListening = false,
    this.statusText = '',
    this.errorText,
    this.brainState = BubbleBrainState.idle,
    this.notchAvoid = true,
    this.muted = false,
  });

  final bool supported;

  /// "Display over other apps" special access granted.
  final bool canDrawOverlays;
  final bool micPermission;
  final bool notificationPermission;
  final OverlayMode mode;

  /// Short line shown in the bubble panel (connection / listening).
  final String statusText;

  /// Last problem, in plain English, or null.
  final String? errorText;

  /// Always listening is on (the user turned it on). Separate
  /// from [mode]: a tap-started talk is connecting/talking too,
  /// but that must not make the always-listening switch look on.
  final bool alwaysListening;

  /// PC brain state shown on the bubble (working / paused / ...).
  final BubbleBrainState brainState;

  /// Keep the bubble below the camera notch / status bar.
  final bool notchAvoid;

  /// The user muted the talk that runs.
  final bool muted;

  bool get bubbleVisible => mode != OverlayMode.off;

  static OverlayState fromMap(Map<Object?, Object?> map) {
    return OverlayState(
      supported: map['supported'] == true,
      canDrawOverlays: map['canDrawOverlays'] == true,
      micPermission: map['micPermission'] == true,
      notificationPermission: map['notificationPermission'] == true,
      mode: switch (map['mode']) {
        'bubble' => OverlayMode.bubble,
        'armed' => OverlayMode.armed,
        'connecting' => OverlayMode.connecting,
        'talking' => OverlayMode.talking,
        _ => OverlayMode.off,
      },
      // Older native builds do not send this; armed mode is the
      // only case that certainly means always listening there.
      alwaysListening: map['alwaysListening'] == true || map['mode'] == 'armed',
      statusText: map['statusText'] is String
          ? map['statusText'] as String
          : '',
      errorText: map['errorText'] is String ? map['errorText'] as String : null,
      brainState: switch (map['brainState']) {
        'working' => BubbleBrainState.working,
        'thinking' => BubbleBrainState.thinking,
        'paused' => BubbleBrainState.paused,
        _ => BubbleBrainState.idle,
      },
      // Older native builds always avoided the notch.
      notchAvoid: map['notchAvoid'] != false,
      muted: map['muted'] == true,
    );
  }
}

/// Something the user (or the speech detector) did on the bubble.
enum OverlayAction {
  /// Mic button tapped, or speech detected while armed:
  /// Dart should open a voice session with the PC.
  talkRequested,

  /// Stop tapped in the panel / notification.
  stopRequested,

  /// User started talking over the reply (local barge-in).
  /// Playback is already flushed natively; tell the PC too.
  interrupt,

  /// State changed; re-read [OverlayService.state].
  stateChanged,

  /// Long-press on the bubble, or Stop in the panel: stop the PC
  /// task and any voice session. The bubble itself stays.
  stopAllRequested,

  /// Pause tapped in the bubble panel.
  pauseRequested,

  /// Resume tapped in the bubble panel.
  resumeRequested,

  /// The PC's yes/no question was answered on the bubble.
  confirmYes,
  confirmNo,

  /// Mute or Unmute was tapped on the bubble's panel.
  muteChanged,

  /// Android moved to another network (Wi-Fi, mobile data, none).
  networkChanged,
}

class OverlayService {
  OverlayService() {
    _audioUp.setMessageHandler((message) async {
      if (message != null && message.lengthInBytes > 0 && !_micAudio.isClosed) {
        _micAudio.add(
          Uint8List.fromList(
            message.buffer.asUint8List(
              message.offsetInBytes,
              message.lengthInBytes,
            ),
          ),
        );
      }
      return null;
    });
  }

  static const MethodChannel _methods = MethodChannel(
    'remote_pc_agent/overlay',
  );
  static const EventChannel _events = EventChannel(
    'remote_pc_agent/overlay_events',
  );
  static const BasicMessageChannel<ByteData?> _audioUp =
      BasicMessageChannel<ByteData?>('remote_pc_agent/audio_up', BinaryCodec());
  static const BasicMessageChannel<ByteData> _audioDown =
      BasicMessageChannel<ByteData>(
        'remote_pc_agent/audio_down',
        BinaryCodec(),
      );

  final StreamController<Uint8List> _micAudio =
      StreamController<Uint8List>.broadcast();
  final StreamController<OverlayAction> _actions =
      StreamController<OverlayAction>.broadcast();

  OverlayState _state = const OverlayState();
  StreamSubscription<dynamic>? _eventSub;

  OverlayState get state => _state;

  /// Microphone PCM chunks (16 kHz s16le, normally 1280 bytes).
  Stream<Uint8List> get micAudio => _micAudio.stream;

  Stream<OverlayAction> get actions => _actions.stream;

  bool get _isAndroid =>
      !kIsWeb && defaultTargetPlatform == TargetPlatform.android;

  /// Start listening to native events and read the current state.
  Future<void> init() async {
    if (!_isAndroid) return;
    _eventSub ??= _events.receiveBroadcastStream().listen(
      (dynamic raw) {
        if (raw is Map && raw['event'] == 'networkChanged') {
          // Carries no bubble state.
          if (!_actions.isClosed) _actions.add(OverlayAction.networkChanged);
        } else if (raw is Map) {
          _state = OverlayState.fromMap(raw.cast<Object?, Object?>());
          final action = switch (raw['event']) {
            'talkRequested' => OverlayAction.talkRequested,
            'stopRequested' => OverlayAction.stopRequested,
            'interrupt' => OverlayAction.interrupt,
            'stopAllRequested' => OverlayAction.stopAllRequested,
            'pauseRequested' => OverlayAction.pauseRequested,
            'resumeRequested' => OverlayAction.resumeRequested,
            'confirmYes' => OverlayAction.confirmYes,
            'confirmNo' => OverlayAction.confirmNo,
            'muteChanged' => OverlayAction.muteChanged,
            _ => OverlayAction.stateChanged,
          };
          if (!_actions.isClosed) _actions.add(action);
        }
      },
      onError: (_) {
        // Native side not ready (old build); state stays unsupported.
      },
    );
    await refreshState();
  }

  /// Re-read permissions + mode from Android. Call on app resume:
  /// the user may have changed "Display over other apps" in Settings.
  Future<OverlayState> refreshState() async {
    final result = await _invoke<Map<Object?, Object?>>('getState');
    if (result != null) {
      _state = OverlayState.fromMap(result);
    }
    return _state;
  }

  /// The language of the floating button, notifications and widget.
  Future<void> setLanguage({required bool bangla}) async {
    await _invoke<bool>('setLanguage', {'bangla': bangla});
  }

  Future<bool> openOverlaySettings() async =>
      await _invoke<bool>('openOverlaySettings') ?? false;

  Future<bool> requestMicPermission() async =>
      await _invoke<bool>('requestMicPermission') ?? false;

  Future<bool> requestNotificationPermission() async =>
      await _invoke<bool>('requestNotificationPermission') ?? false;

  Future<bool> openAppSettings() async =>
      await _invoke<bool>('openAppSettings') ?? false;

  /// Show the floating bubble (microphone stays off).
  Future<bool> showBubble() async => await _invoke<bool>('showBubble') ?? false;

  /// Hide the bubble and stop the service (also stops listening).
  Future<bool> hideBubble() async => await _invoke<bool>('hideBubble') ?? false;

  /// Turn always-listening on. Must be called while the app is open:
  /// Android 14+ only allows a microphone foreground service to start
  /// from a visible app with mic permission already granted.
  Future<bool> armAlwaysListening() async =>
      await _invoke<bool>('armAlwaysListening') ?? false;

  /// Turn always-listening off; the bubble stays.
  Future<bool> disarmAlwaysListening() async =>
      await _invoke<bool>('disarmAlwaysListening') ?? false;

  /// Start talking now (mic button in the app or on the bubble).
  /// Native opens the mic; Dart opens the PC voice session when the
  /// talkRequested action arrives.
  Future<bool> startTalk() async => await _invoke<bool>('startTalk') ?? false;

  /// End the current voice session; bubble/armed state stays.
  Future<bool> stopTalk() async => await _invoke<bool>('stopTalk') ?? false;

  /// Silence instead of the user's voice, until the talk ends.
  Future<void> setMuted(bool muted) async {
    await _invoke<bool>('setMuted', {'muted': muted});
  }

  /// Everything off: session, listening, bubble, service.
  Future<bool> stopAll() async => await _invoke<bool>('stopAll') ?? false;

  /// Tell the bubble whether the PC is connected (panel text).
  Future<void> setConnectionStatus({
    required bool connected,
    String? pcName,
  }) async {
    await _invoke<bool>('setConnectionStatus', {
      'connected': connected,
      'pcName': pcName,
    });
  }

  /// PC accepted the voice session; native may stream mic audio.
  Future<void> voiceReady() async {
    await _invoke<bool>('voiceReady');
  }

  /// The phone's own speech service listens now: free the mic.
  Future<void> phoneSpeech() async {
    await _invoke<bool>('phoneSpeech');
  }

  /// PC could not start / lost the voice session.
  Future<void> voiceFailed(String message) async {
    await _invoke<bool>('voiceFailed', {'message': message});
  }

  /// PC voice state: listening / thinking / speaking / ended.
  Future<void> voiceState(String state, {String? message}) async {
    await _invoke<bool>('voiceState', {'state': state, 'message': message});
  }

  /// Last words, shown in the bubble panel.
  Future<void> voiceTranscript(String role, String text) async {
    await _invoke<bool>('voiceTranscript', {'role': role, 'text': text});
  }

  /// Drop queued reply audio right now (barge-in).
  Future<void> flushPlayback() async {
    await _invoke<bool>('flushPlayback');
  }

  /// Mirror the PC brain state on the bubble (colour, icon and
  /// panel text): idle / working / thinking / paused.
  Future<void> setBrainState(BubbleBrainState state, {String? message}) async {
    await _invoke<bool>('setBrainState', {
      'state': state.name,
      'message': message,
    });
  }

  /// Show the PC's question on the bubble, so it is seen from any
  /// app. A yes/no is answered there; null takes it away.
  Future<void> setQuestion(String? text, {bool yesNo = true}) async {
    await _invoke<bool>('setQuestion', {'text': text, 'yesNo': yesNo});
  }

  /// Keep the bubble below the camera notch (default) or let it
  /// go right to the top edge.
  Future<bool> setNotchAvoid(bool avoid) async =>
      await _invoke<bool>('setNotchAvoid', {'avoid': avoid}) ?? false;

  /// A notice from the PC (timer finished, reminder, ...) as a
  /// real Android notification. Returns false when notification
  /// permission is not granted; the in-app banner still shows.
  Future<bool> showNoticeNotification({
    required String title,
    required String body,
    Uint8List? picture,
  }) async =>
      await _invoke<bool>('showNoticeNotification', {
        'title': title,
        'body': body,
        'picture': ?picture,
      }) ??
      false;

  /// Reply PCM (24 kHz s16le) to the native player.
  void playReplyAudio(Uint8List pcm) {
    if (!_isAndroid || pcm.isEmpty) return;
    unawaited(
      _audioDown.send(ByteData.view(pcm.buffer, pcm.offsetInBytes, pcm.length)),
    );
  }

  Future<T?> _invoke<T>(String method, [Object? arguments]) async {
    if (!_isAndroid) return null;
    try {
      return await _methods.invokeMethod<T>(method, arguments);
    } on MissingPluginException {
      return null;
    } on PlatformException {
      return null;
    }
  }

  Future<void> dispose() async {
    await _eventSub?.cancel();
    await _micAudio.close();
    await _actions.close();
  }
}
