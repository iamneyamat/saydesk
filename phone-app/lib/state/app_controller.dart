/// App-এর সব অবস্থা এক জায়গায়: ভাষা, pairing, connection, PC-র অবস্থা,
/// live screen-এর শেষ ছবি, আর কী হলো তার log।
library;

import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math';
import 'dart:ui' show Offset, PlatformDispatcher;

import 'package:flutter/foundation.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../connection/direct_ws_connection.dart';
import '../connection/pc_connection.dart';
import '../connection/phone_wire.dart';
import '../connection/relay_connection.dart';
import '../l10n/strings.dart';
import '../services/overlay_service.dart';
import '../services/phone_files.dart';
import '../services/pc_video.dart';
import '../services/vault.dart';
import '../services/voice_service.dart';
import '../services/wake.dart';
import '../protocol.dart';
import 'command_delivery.dart';
import 'file_transfers.dart';
import 'own_buttons.dart';

export 'command_delivery.dart' show SendResult;

/// [pcOffline]: the relay answers, but the PC is not there.
enum LinkState { disconnected, connecting, connected, reconnecting, pcOffline }

enum LogKind { sent, ok, fail, info }

class LogEntry {
  const LogEntry({
    required this.time,
    required this.kind,
    required this.text,
    this.suggestions = const [],
    this.needsConfirmation = false,
    this.picture,
  });

  final DateTime time;
  final LogKind kind;
  final String text;

  /// PC কাছাকাছি command সাজিয়ে পাঠালে সেগুলো। Tap করলে আবার পাঠানো হয়।
  final List<String> suggestions;

  /// Vision click জিনিসটা খুঁজে পেয়েছে, click-এর আগে হ্যাঁ/না লাগবে।
  /// সবচেয়ে নতুন entry-তে হলে command tab হ্যাঁ/না button দেখায়।
  final bool needsConfirmation;

  /// How the PC's screen looked when the job was over.
  final Uint8List? picture;
}

/// Pairing চেষ্টার ফল। ব্যর্থ হলে কেন ব্যর্থ, সেটাও থাকে।
enum PairResult { ok, connectFailed, authFailed, relayNotReady, pcOffline }

/// One step of a brain task, with how long it took.
class BrainStep {
  const BrainStep({required this.message, required this.at, this.duration});

  final String message;
  final DateTime at;

  /// Sent by the PC, or measured from the previous step. The
  /// step still running has no duration yet.
  final Duration? duration;

  BrainStep withDuration(Duration value) =>
      BrainStep(message: message, at: at, duration: value);
}

/// Whether the PC settings on this phone match the PC, honestly.
enum SettingsSync {
  /// Not known yet (not connected, or the PC has not answered).
  unknown,

  /// A change was sent to the PC.
  sent,

  /// Settings came from the PC itself; both sides match.
  fromPc,

  /// The PC did not accept settings (older PC app); saved here.
  phoneOnly,
}

class AppController extends ChangeNotifier {
  /// What the person chose. Null: the same as the phone.
  AppLanguage? _chosenLanguage;

  /// Language for the in-app dictation mic: 'bn_BD' or 'en_US'.
  String _voiceLocaleId = 'en_US';
  PairingInfo? _pairing;
  LinkState _linkState = LinkState.disconnected;
  PcState _pcState = PcState.unknown;
  String? _pcName;

  Uint8List? _frameBytes;
  int _frameWidth = 0;
  int _frameHeight = 0;
  DateTime? _frameAt;
  bool _masked = false;

  final PcVideo _video = PcVideo();
  bool _videoOn = false;
  int? _videoTexture;

  /// How often this phone could not play the video.
  int _videoFailures = 0;

  /// The live view waits while the app is in the background.
  bool _livePaused = false;

  bool get canPoint {
    final at = _frameAt;
    if (at == null || _masked || _frameWidth <= 0 || _frameHeight <= 0) {
      return false;
    }
    final age = DateTime.now().difference(at);
    return isConnected && !age.isNegative && age <= const Duration(seconds: 5);
  }

  bool _liveEnabled = false;
  int _liveFps = 15;

  /// Live ছবি সর্বোচ্চ কত pixel চওড়া চাই। Live tab তার box-এর
  /// আসল pixel মাপ থেকে এটা বসায়, যাতে ছোট screen-এ অকারণে বড়
  /// ছবি না আসে, আবার বড় screen-এ ছবি ঝাপসা না হয়।
  int _liveWidth = 1280;

  final List<LogEntry> _log = [];

  /// PC permission চাইলে বা routine-এর প্রস্তাব দিলে সেগুলো এখানে
  /// লাইনে দাঁড়ায়। Screen একটা করে dialog দেখিয়ে জবাব নেয়।
  /// একসঙ্গে কয়েকটা এলেও কোনোটা হারায় না।
  final List<ConfirmRequested> _confirmQueue = [];
  final List<RoutineProposal> _routineQueue = [];
  final List<BrainQuestion> _brainQuestionQueue = [];

  /// Brain loop-এর সর্বশেষ progress লাইন। নতুন লাইন এলে আগেরটা
  /// বদলে যায় (log-এ জমে না)। কাজ শেষ হলে (result এলে) মুছে যায়।
  /// পুরনো PC এটা পাঠায়ই না, তখন null থাকে আর কিছু দেখায় না।
  String? _brainProgress;

  /// কোন brain কাজ করছে: "Brain: ChatGPT" / "Brain: Gemini free - ...".
  /// Progress লাইন বদলালেও এটা থেকে যায়, যাতে সবসময় বোঝা যায়
  /// কোন brain চলছে।
  String? _brainLine;

  bool _brainPaused = false;
  String? _brainPauseReason;
  String? _brainRedirectedGoal;
  final List<BrainStep> _brainSteps = [];

  /// The PC says when its AI begins and ends a job.
  bool _brainOn = false;

  List<DrawMark> _drawing = const [];

  AnnotationReceived? _annotation;
  DateTime? _annotationAt;
  Timer? _annotationTimer;

  NoticeReceived? _notice;
  Timer? _noticeTimer;

  List<CatalogEntry> _catalog = fallbackCatalog;
  bool _catalogFromPc = false;
  UsageToday? _usageToday;

  PcSettings _pcSettings = const PcSettings();
  bool _quietVoice = false;
  String? _liveWords;
  SettingsSync _settingsSync = SettingsSync.unknown;

  PcConnection? _connection;
  StreamSubscription<PcEvent>? _eventSub;
  Timer? _reconnectTimer;
  Timer? _pingTimer;
  Timer? _helloTimer;
  DateTime _lastMessageAt = DateTime.now();
  int _reconnectDelaySeconds = 1;

  /// The pairing the current connection uses, with what the PC has
  /// told since (its address, that it encrypts).
  PairingInfo? _active;
  bool _viaRelay = false;

  /// Raised by every new attempt, so a slow older one cannot take the
  /// connection back.
  int _attempt = 0;

  /// The Wi-Fi address answered but was not this PC (another network
  /// with the same address): use the relay until then.
  DateTime _lanAgainAt = DateTime.fromMillisecondsSinceEpoch(0);
  DateTime? _pingAt;
  int _missedPings = 0;
  int _keptCommands = 0;
  Timer? _probeTimer;

  /// Whether something listens at the PC's Wi-Fi address.
  @visibleForTesting
  Future<bool> Function(String host, int port) lanProbe = _probeLan;

  static Future<bool> _probeLan(String host, int port) async {
    try {
      final socket = await Socket.connect(
        host,
        port,
        timeout: const Duration(milliseconds: 1200),
      );
      socket.destroy();
      return true;
    } catch (_) {
      return false;
    }
  }

  late final CommandDelivery _delivery = CommandDelivery(
    send: (message) => _connection?.send(message) ?? false,
    onDead: _dropAndRetry,
    onNotDelivered: (label) {
      _addLog(LogKind.fail, strings.notDelivered(label));
      _notify();
    },
  );
  bool _manualDisconnect = false;
  bool _authFailed = false;
  int _idCounter = 0;

  /// Different on every app start: the PC remembers ids to never run
  /// the same command twice.
  final String _idPrefix =
      'p${Random.secure().nextInt(0x7fffffff).toRadixString(36)}';
  Completer<PairResult>? _pairCompleter;

  /// পাঠানো status_request-এর id গুলো। পুরনো PC এই message না চিনলে
  /// error result পাঠাতে পারে; সেটা log-এ দেখানোর কিছু নেই।
  final Set<String> _statusRequestIds = {};

  /// Ids of messages the phone sent by itself (catalog / usage /
  /// settings / brain control / screenshot) and what they were.
  /// Their results never go to the log; an old PC answering
  /// "unknown_type" is caught here and shown honestly.
  final Map<String, String> _silentKinds = {};
  bool _disposed = false;

  // --- Files, clipboard, own buttons ---
  final PhoneFiles _files = PhoneFiles();
  late final FileTransfers _transfers = FileTransfers(
    files: _files,
    send: (message) => _connection?.send(message) ?? false,
    sendBinary: (frame) => _connection?.sendBinary(frame) ?? false,
    slowly: () => _viaRelay,
    // The person's own PC sends it because the person asked there. Only
    // a big one on mobile data is worth a question.
    takes: (move) => !_viaRelay || move.size <= _bigOnMobile,
    onChange: _notify,
    onOver: _onFileOver,
  );
  static const _bigOnMobile = 50 * 1024 * 1024;
  List<PastFile> _pastFiles = const [];
  String? _sharedText;
  String? _lastCopied;
  List<OwnButton> _buttons = const [];
  ButtonRun? _run;

  /// The tab a tap on the home-screen widget asks for.
  String? _openTab;

  // --- Floating bubble + voice session (v2) ---
  final OverlayService _overlay = OverlayService();
  StreamSubscription<OverlayAction>? _overlayActionSub;
  StreamSubscription<Uint8List>? _micAudioSub;

  /// Current voice session id (chosen here, echoed by the PC), or
  /// null when no session is starting/live.
  int? _voiceSessionId;
  bool _voiceReady = false;
  bool _sessionQuiet = false;
  int _voiceSeq = 0;
  Timer? _voiceStartTimer;

  /// The phone's own speech recognition. One for the whole app: the
  /// plugin only ever calls the listeners it was first given.
  VoiceService phoneSpeech = SpeechVoiceService();
  bool _phoneSpeechOn = false;

  /// Heard by the phone's own speech service and not sent yet.
  String _phoneWords = '';
  bool _voiceMuted = false;
  String? _lastVoiceTrouble;

  /// Mic chunks captured while waiting for voice_ready (the first
  /// words must not be lost). Capped at about 3 seconds.
  final List<Uint8List> _micBuffer = [];

  /// Last ~1 second of mic audio received before a session exists.
  /// Native sends the pre-roll buffer and the talk request back to
  /// back; without this the first words would arrive before Dart
  /// knows a session is starting and be dropped. Memory only, and
  /// only used if it arrived moments ago — audio left over from an
  /// earlier session must never be prepended to a new one.
  final List<Uint8List> _recentMic = [];
  DateTime? _recentMicAt;

  OverlayState get overlayState => _overlay.state;
  bool get voiceActive => _voiceSessionId != null;

  /// A talk runs or is just starting.
  bool get talking =>
      voiceActive ||
      overlayState.mode == OverlayMode.talking ||
      overlayState.mode == OverlayMode.connecting;

  bool get voiceMuted => _voiceMuted;

  /// The phone's own speech service has the microphone to itself.
  bool get canMute => voiceActive && !_phoneSpeechOn;

  /// While a talk runs: the last words of either side, or what to do.
  String? get talkLine {
    if (!talking) return null;
    if (_voiceMuted) return strings.mutedNow;
    return liveWords ??
        (_voiceReady || _phoneSpeechOn
            ? strings.listening
            : strings.gettingReady);
  }

  bool get voiceReady => _voiceReady;

  /// Null: the same as the phone.
  AppLanguage? get chosenLanguage => _chosenLanguage;
  AppLanguage get language =>
      _chosenLanguage ??
      AppLanguage.fromCode(PlatformDispatcher.instance.locale.languageCode) ??
      AppLanguage.english;
  AppStrings get strings => AppStrings.of(language);

  Future<void> setLanguage(AppLanguage? language) async {
    _chosenLanguage = language;
    PhoneWire.language = this.language.code;
    if (_pcHasWords) _send(PhoneMessages.language(this.language.code));
    _notify();
    unawaited(
      _overlay.setLanguage(bangla: this.language == AppLanguage.bangla),
    );
    final prefs = await SharedPreferences.getInstance();
    if (language == null) {
      await prefs.remove('language');
    } else {
      await prefs.setString('language', language.code);
    }
  }

  String get voiceLocaleId => _voiceLocaleId;
  PairingInfo? get pairing => _pairing;
  bool get hasPairing => _pairing != null;
  LinkState get linkState => _linkState;
  PcState get pcState => _pcState;
  String? get pcName => _pcName ?? _pairing?.pcName;
  bool get isConnected => _linkState == LinkState.connected;

  /// Which way the current connection goes, in plain words.
  String? get routeLabel =>
      isConnected ? (_viaRelay ? strings.overRelay : strings.overWifi) : null;

  Uint8List? get frameBytes => _frameBytes;
  int get frameWidth => _frameWidth;
  int get frameHeight => _frameHeight;
  DateTime? get frameAt => _frameAt;

  bool get liveEnabled => _liveEnabled;
  int get liveFps => _liveFps;
  int get liveWidth => _liveWidth;

  /// The PC's video, to show with a [Texture].
  int? get videoTexture => _videoTexture;

  /// The PC hides its screen now (bank, password).
  bool get screenHidden => _masked;

  bool get hasPicture =>
      _videoTexture != null || _frameBytes != null || _masked;

  List<LogEntry> get log => List.unmodifiable(_log);

  /// এখন জবাবের অপেক্ষায় থাকা permission চাওয়া (থাকলে)।
  ConfirmRequested? get pendingConfirm =>
      _confirmQueue.isEmpty ? null : _confirmQueue.first;

  /// এখন জবাবের অপেক্ষায় থাকা routine প্রস্তাব (থাকলে)।
  RoutineProposal? get pendingRoutine =>
      _routineQueue.isEmpty ? null : _routineQueue.first;

  /// Brain এখন কী করছে (এক লাইন), না থাকলে null।
  String? get brainProgress => _brainProgress;

  /// কোন brain কাজ করছে ("Brain: ..."), জানা না থাকলে null।
  String? get brainLine => _brainLine;

  /// Brain-এর প্রশ্ন জবাবের অপেক্ষায় থাকলে সেটা।
  BrainQuestion? get pendingBrainQuestion =>
      _brainQuestionQueue.isEmpty ? null : _brainQuestionQueue.first;

  bool get brainPaused => _brainPaused;
  String? get brainPauseReason => _brainPauseReason;
  String? get brainRedirectedGoal => _brainRedirectedGoal;
  List<BrainStep> get brainSteps => List.unmodifiable(_brainSteps);

  /// A brain task is running (or paused mid-task).
  bool get brainWorking => _brainOn || _brainProgress != null || _brainPaused;

  /// Anything Stop would end.
  bool get running => brainWorking || voiceActive || _run != null;

  /// What SayDesk drew on the PC's screen.
  List<DrawMark> get drawing => _drawing;

  List<FileMove> get fileMoves => _transfers.moves;

  /// Shared to SayDesk from another app; goes out only after a yes.

  /// Files that are through, newest first.
  List<PastFile> get pastFiles => _pastFiles;

  List<OwnButton> get ownButtons => _buttons;

  /// The own button that runs now.
  OwnButton? get runningButton => _run?.button;

  bool get canWakePc =>
      !isConnected &&
      (_pairing?.lanMac ?? '').isNotEmpty &&
      (_pairing?.hasLan ?? false);

  AnnotationReceived? get annotation => _annotation;
  DateTime? get annotationAt => _annotationAt;
  NoticeReceived? get notice => _notice;

  List<CatalogEntry> get catalog => _catalog;
  bool get catalogFromPc => _catalogFromPc;
  UsageToday? get usageToday => _usageToday;
  PcSettings get pcSettings => _pcSettings;
  SettingsSync get settingsSync => _settingsSync;

  /// App চালু হলে: আগের ভাষা আর pairing মনে থাকলে ফিরিয়ে আনা,
  /// pairing থাকলে নিজে নিজে connect করা।
  Future<void> init() async {
    final prefs = await SharedPreferences.getInstance();
    _voiceLocaleId = prefs.getString('voiceLocale') == 'bn_BD'
        ? 'bn_BD'
        : 'en_US';
    _chosenLanguage = AppLanguage.fromCode(prefs.getString('language'));
    _buttons = OwnButton.listFrom(prefs.getString('ownButtons'));
    _pastFiles = PastFile.listFrom(prefs.getString('pastFiles'));
    _quietVoice = prefs.getBool('quietVoice') ?? false;
    final savedSettings = prefs.getString('pcSettings');
    if (savedSettings != null) {
      try {
        _pcSettings =
            PcSettings.fromJson(jsonDecode(savedSettings)) ?? _pcSettings;
      } on FormatException {
        // A broken save falls back to defaults; never blocks start.
      }
    }
    PhoneWire.identity = await Vault.identity();
    PhoneWire.language = language.code;
    _pairing = await Vault.loadPairing();
    _notify();
    if (_pairing != null) {
      unawaited(_attemptConnect(first: true));
    }
    _video
      ..onFailed = _onVideoFailed
      ..onLost = _onVideoLost;
    _overlayActionSub = _overlay.actions.listen(_onOverlayAction);
    _micAudioSub = _overlay.micAudio.listen(_onMicAudio);
    _files.onOpened = _onOpened;
    unawaited(_files.init());
    _showButtonsOnWidget();
    unawaited(
      _overlay.init().then((_) {
        _overlay.setLanguage(bangla: language == AppLanguage.bangla);
        _pushOverlayConnection();
        _notify();
      }),
    );
  }

  /// The newest words of the running talk, for the big microphone.
  String? get liveWords => voiceActive ? _liveWords : null;

  /// How SayDesk answers on this phone: false = it talks, true = it
  /// only writes on the screen. Used from the next voice start on.
  bool get quietVoice => _quietVoice;

  Future<void> setQuietVoice(bool quiet) async {
    _quietVoice = quiet;
    _notify();
    final prefs = await SharedPreferences.getInstance();
    await prefs.setBool('quietVoice', quiet);
  }

  /// What language the phone's own dictation listens for.
  Future<void> setVoiceLocale(String localeId) async {
    _voiceLocaleId = localeId;
    _notify();
    final prefs = await SharedPreferences.getInstance();
    await prefs.setString('voiceLocale', localeId);
  }

  /// নতুন PC-র সঙ্গে pairing চেষ্টা। সফল হলেই pairing মনে রাখা হয়।
  Future<PairResult> tryPair(PairingInfo info) async {
    _manualDisconnect = false;
    _authFailed = false;
    _linkState = LinkState.connecting;
    _notify();

    _lanAgainAt = DateTime.fromMillisecondsSinceEpoch(0);
    var result = await _pairOnce(info);
    if (result != PairResult.ok && !_viaRelay && info.hasRelay) {
      // The Wi-Fi address belongs to something else here.
      _avoidLan();
      result = await _pairOnce(info);
    }

    if (result == PairResult.ok) {
      _pairing = (_active ?? info).copyWith(pcName: _pcName);
      await _savePairing();
    } else {
      await _teardownConnection();
      _linkState = LinkState.disconnected;
    }
    _notify();
    return result;
  }

  Future<PairResult> _pairOnce(PairingInfo info) async {
    final completer = _pairCompleter = Completer<PairResult>();
    final started = await _startConnection(info);
    if (started != true) {
      _pairCompleter = null;
      return _lastStartFailure;
    }
    final result = await completer.future.timeout(
      const Duration(seconds: 12),
      onTimeout: () => PairResult.connectFailed,
    );
    _pairCompleter = null;
    return result;
  }

  void _avoidLan() =>
      _lanAgainAt = DateTime.now().add(const Duration(minutes: 5));

  /// Wi-Fi when the PC answers there, otherwise the relay. The code of
  /// a PC that does not encrypt is never sent to a guessed address.
  Future<bool> _chooseRelay(PairingInfo info) async {
    if (info.mode == ConnectionMode.relay && !info.secure) return true;
    if (!info.hasRelay) return info.mode == ConnectionMode.relay;
    if (!info.hasLan || DateTime.now().isBefore(_lanAgainAt)) return true;
    return !await lanProbe(info.host, info.port);
  }

  PairResult _lastStartFailure = PairResult.connectFailed;

  /// Socket খুলে hello পাঠানো। খুলতেই না পারলে false, আর এর মধ্যে
  /// নতুন চেষ্টা শুরু হয়ে গেলে null।
  Future<bool?> _startConnection(PairingInfo info) async {
    final attempt = ++_attempt;
    _reconnectTimer?.cancel();
    await _teardownConnection();
    final viaRelay = await _chooseRelay(info);
    if (attempt != _attempt || _disposed) return null;
    _active = info;
    _viaRelay = viaRelay;
    final PcConnection connection = viaRelay
        ? RelayConnection()
        : DirectWebSocketConnection();
    _connection = connection;
    _eventSub = connection.events.listen(_onEvent);
    try {
      await connection.connect(info);
      if (attempt != _attempt) return null;
      _lastMessageAt = DateTime.now();
      return true;
    } on RelayNotReadyException {
      _lastStartFailure = PairResult.relayNotReady;
      return false;
    } catch (_) {
      if (attempt != _attempt) return null;
      _lastStartFailure = PairResult.connectFailed;
      return false;
    }
  }

  /// আগে থেকে pairing করা PC-তে connect চেষ্টা (app চালু হলে,
  /// connection কেটে গেলে, বা নিজে reconnect চাপলে)।
  Future<void> _attemptConnect({bool first = false}) async {
    final info = _pairing;
    if (info == null || _manualDisconnect || _authFailed) return;
    _linkState = first ? LinkState.connecting : LinkState.reconnecting;
    _notify();

    final started = await _startConnection(info);
    if (started == null) return;
    if (!started) {
      if (_lastStartFailure == PairResult.relayNotReady) {
        _linkState = LinkState.disconnected;
        _addLog(LogKind.fail, strings.noRelay);
        _notify();
        return;
      }
      _scheduleReconnect();
      return;
    }
    // Socket খুলেছে। HelloAck এলে connected হবে। PC জবাবই না দিলে
    // (যেমন ভুল জায়গায় connect হয়েছে) 12 সেকেন্ড পর socket বন্ধ করে
    // আবার চেষ্টা হবে, অনন্তকাল ঝুলে থাকবে না।
    _startHelloTimer();
  }

  void _startHelloTimer() {
    _helloTimer?.cancel();
    if (isConnected || _linkState == LinkState.pcOffline) return;
    _helloTimer = Timer(const Duration(seconds: 12), () {
      if (isConnected ||
          _linkState == LinkState.pcOffline ||
          _pairing == null ||
          _manualDisconnect) {
        return;
      }
      if (!_viaRelay && (_active?.hasRelay ?? false)) _avoidLan();
      _dropAndRetry();
    });
  }

  /// Close a connection that no longer works and connect again at once.
  void _dropAndRetry() {
    _reconnectDelaySeconds = 0;
    unawaited(_connection?.disconnect());
  }

  void _scheduleReconnect() {
    if (_pairing == null || _manualDisconnect || _authFailed) {
      _linkState = LinkState.disconnected;
      _notify();
      return;
    }
    _linkState = LinkState.reconnecting;
    _notify();
    _reconnectTimer?.cancel();
    var delay = _reconnectDelaySeconds;
    if (_pcState == PcState.sleeping && delay < 15) delay = 15;
    _reconnectTimer = Timer(Duration(seconds: delay), () {
      _reconnectDelaySeconds = (_reconnectDelaySeconds * 2)
          .clamp(1, 30)
          .toInt();
      unawaited(_attemptConnect());
    });
  }

  void _onEvent(PcEvent event) {
    _lastMessageAt = DateTime.now();
    switch (event) {
      case TransportUp():
        break;
      case TransportDown():
        _onPcGone();
        // Connection কেটে গেলে পুরনো permission/routine চাওয়া আর
        // কাজের না: PC আবার connect হলে নিজেই আবার জিজ্ঞেস করে।
        if (_pairCompleter != null && !_pairCompleter!.isCompleted) {
          _pairCompleter!.complete(PairResult.connectFailed);
        } else if (_pairing != null && !_manualDisconnect) {
          _scheduleReconnect();
        } else {
          _linkState = LinkState.disconnected;
          _notify();
        }
        _pushOverlayConnection();
      case PcPresence(:final online):
        if (online) {
          _linkState = LinkState.connecting;
          _startHelloTimer();
        } else {
          _helloTimer?.cancel();
          _onPcGone();
          _linkState = LinkState.pcOffline;
          if (_pairCompleter != null && !_pairCompleter!.isCompleted) {
            _pairCompleter!.complete(PairResult.pcOffline);
          }
        }
        _pushOverlayConnection();
        _notify();
      case CommandKept():
        if (_keptCommands > 0) {
          _keptCommands--;
          _addLog(LogKind.info, strings.keptForPc);
          _notify();
        }
      case AckReceived(:final id):
        _delivery.onAck(id);
      case CodeChanged(:final code):
        _takeNewCode(code);
      case HelloAck(:final pcName, :final state, :final settings):
        _helloTimer?.cancel();
        _pcName = pcName ?? _pcName;
        _pcState = state == PcState.unknown ? PcState.awake : state;
        final wasConnected = isConnected;
        _linkState = LinkState.connected;
        _reconnectDelaySeconds = 1;
        _authFailed = false;
        _pcHasWords = event.words;
        _rememberPc(event);
        _delivery.connected(pcConfirms: event.acks);
        _transfers.connected();
        _startPingWatchdog();
        // Banner যেন পুরনো অবস্থা (যেমন আগের Lock) দেখিয়ে না রাখে:
        // connect হলেই PC-র এখনকার অবস্থা আবার জেনে নেওয়া হয়।
        requestStatus();
        if (settings != null) _adoptPcSettings(settings);
        // Parity with the PC window: its command catalog, its
        // settings and today's usage, asked quietly. An older PC
        // that cannot answer just leaves the built-in catalog and
        // the phone-saved settings in place.
        requestCatalog();
        requestPcSettings();
        requestUsage();
        _askForLive();
        if (_pairCompleter != null && !_pairCompleter!.isCompleted) {
          _pairCompleter!.complete(PairResult.ok);
        }
        if (!wasConnected) _addLog(LogKind.info, strings.connected);
        _pushOverlayConnection();
        _notify();
      case AuthError()
          when _pairCompleter == null &&
              !_viaRelay &&
              (_active?.hasRelay ?? false):
        // Another SayDesk PC has this address on this Wi-Fi.
        _avoidLan();
        _dropAndRetry();
      case AuthError():
        _authFailed = true;
        _pingTimer?.cancel();
        if (_pairCompleter != null && !_pairCompleter!.isCompleted) {
          _pairCompleter!.complete(PairResult.authFailed);
        } else {
          _linkState = LinkState.disconnected;
          _addLog(LogKind.fail, strings.wrongCode);
          _notify();
        }
      case StatusChanged(:final state, :final pcName, :final settings):
        final wasState = _pcState;
        _pcState = state;
        _pcName = pcName ?? _pcName;
        if (settings != null) _adoptPcSettings(settings);
        // PC unlock হলে agent live stream বন্ধ করে দিয়েছিল (lock
        // screen-এর ছবি নেওয়া যায় না)। Live switch এখনো চালু থাকলে
        // stream আবার শুরু করা হয়, ব্যবহারকারীকে আবার চাপতে হয় না।
        if (state == PcState.awake && wasState != PcState.awake) {
          _askForLive();
        }
        _notify();
      case FrameReceived(
        :final bytes,
        :final width,
        :final height,
        :final masked,
        :final live,
      ):
        // The video already shows more than a single picture.
        if (_videoOn && !live) break;
        _closeVideo();
        if (masked ||
            (_frameAt != null &&
                (width != _frameWidth || height != _frameHeight))) {
          _clearAnnotation();
        }
        _masked = masked;
        _frameBytes = bytes.isEmpty ? null : bytes;
        _frameWidth = width;
        _frameHeight = height;
        _frameAt = DateTime.now();
        _notify();
      case VideoStarted(:final width, :final height):
        if (!_liveEnabled || _livePaused) break;
        if (width != _frameWidth || height != _frameHeight) _clearAnnotation();
        _masked = false;
        _frameWidth = width;
        _frameHeight = height;
        unawaited(_openVideo(width, height));
        _notify();
      case ResultReceived(
        :final id,
        :final ok,
        :final message,
        :final suggestions,
        :final needsConfirmation,
        :final error,
        :final commands,
        :final usage,
        :final settings,
        :final annotation,
      ):
        _delivery.onResult(id);
        if (_run case final run? when id != null && id == run.commandId) {
          if (ok) {
            _sendNextLine();
          } else {
            _run = null;
            _addLog(
              LogKind.fail,
              strings.buttonStopped(run.button.name, run.current ?? ''),
            );
          }
        }
        if (id != null && _statusRequestIds.remove(id)) {
          break; // status_request-এর জবাব/ভুল log-এ যাবে না
        }
        if (commands.isNotEmpty) {
          _catalog = commands;
          _catalogFromPc = true;
        }
        if (usage != null) _usageToday = usage;
        if (settings != null) _adoptPcSettings(settings);
        if (annotation != null) _showAnnotation(annotation);
        final silentKind = id == null ? null : _silentKinds.remove(id);
        if (silentKind != null) {
          _onSilentResult(silentKind, ok: ok, error: error);
          _notify();
          break;
        }
        _brainOn = false;
        _brainProgress = null;
        _brainPaused = false;
        _brainPauseReason = null;
        _finishLastStep();
        _pushBrainStateToBubble();
        if (message != null && message.isNotEmpty) {
          unawaited(_overlay.voiceTranscript('assistant', message));
        }
        _addLog(
          // "Which app should I close?" is a question, not a failure.
          ok
              ? LogKind.ok
              : (error == 'need_answer' ? LogKind.info : LogKind.fail),
          (message != null && message.isNotEmpty)
              ? message
              : (ok ? strings.done : strings.didNotWork),
          suggestions: suggestions,
          needsConfirmation: needsConfirmation,
        );
        _notify();
      case NoticeReceived():
        final message = event.message?.trim() ?? '';
        if (message.isNotEmpty) {
          _notice = event;
          _noticeTimer?.cancel();
          _noticeTimer = Timer(const Duration(seconds: 20), () {
            _notice = null;
            _notify();
          });
          _addLog(LogKind.info, message);
          // Timer/reminder news also becomes a real notification,
          // so it is seen from any app. Without permission the
          // banner above and the log still carry it.
          unawaited(
            _overlay.showNoticeNotification(
              title:
                  event.title ??
                  (event.isTimer ? strings.timerNotice : strings.newsNotice),
              body: message,
            ),
          );
          _notify();
        }
      case AnnotationReceived():
        _showAnnotation(event);
        _notify();
      case BrainRunning(:final on):
        _brainOn = on;
        if (on) {
          _brainSteps.clear();
          _brainRedirectedGoal = null;
        } else {
          _brainProgress = null;
          _brainPaused = false;
          _brainPauseReason = null;
          _finishLastStep();
        }
        _pushBrainStateToBubble();
        _notify();
      case DrawingReceived(:final marks):
        _drawing = marks;
        _notify();
      case TaskDone():
        _onTaskDone(event);
      case ClipboardReceived(:final text):
        if (_pcSettings.clipboardSync ?? false) {
          _lastCopied = text;
          unawaited(_files.copyText(text));
        }
      case FileNews():
        _transfers.onNews(event);
      case BrainPaused(:final reason):
        _brainPaused = true;
        _brainPauseReason = (reason != null && reason.trim().isNotEmpty)
            ? reason.trim()
            : null;
        _pushBrainStateToBubble();
        _notify();
      case BrainResumed():
        _brainPaused = false;
        _brainPauseReason = null;
        _pushBrainStateToBubble();
        _notify();
      case BrainRedirected(:final goal):
        _brainRedirectedGoal = goal;
        _brainPaused = false;
        _brainPauseReason = null;
        _pushBrainStateToBubble();
        _notify();
      case SettingsReceived(:final settings):
        _adoptPcSettings(settings);
        _notify();
      case ConfirmRequested():
        // The PC asks again after a reconnect; one dialog is enough.
        if (event.id == null || _confirmQueue.every((q) => q.id != event.id)) {
          _confirmQueue.add(event);
        }
        _notify();
      case QuestionClosed(:final id):
        _confirmQueue.removeWhere((q) => q.id == id);
        _brainQuestionQueue.removeWhere((q) => q.id == id);
        _routineQueue.removeWhere((q) => q.id == id);
        _notify();
      case RoutineProposal():
        _routineQueue.add(event);
        _notify();
      case BrainProgress(:final message, :final duration):
        final isNewTask = _brainProgress == null && !_brainPaused && !_brainOn;
        if (isNewTask) {
          _brainSteps.clear();
          _brainRedirectedGoal = null;
        }
        _brainProgress = message;
        var brainAt = message.indexOf('AI:');
        if (brainAt < 0) brainAt = message.indexOf('Brain:');
        if (brainAt >= 0) {
          _brainLine = message.substring(brainAt).trim();
        }
        // Steps with durations: the PC's own timing when it sends
        // one, otherwise measured from the previous line. The
        // brain-name line is not a step.
        if (brainAt != 0) {
          final now = DateTime.now();
          if (_brainSteps.isNotEmpty &&
              _brainSteps.last.duration == null &&
              duration == null) {
            final last = _brainSteps.last;
            _brainSteps[_brainSteps.length - 1] = last.withDuration(
              now.difference(last.at),
            );
          }
          if (_brainSteps.isEmpty || _brainSteps.last.message != message) {
            _brainSteps.add(
              BrainStep(message: message, at: now, duration: duration),
            );
            if (_brainSteps.length > 12) {
              _brainSteps.removeRange(0, _brainSteps.length - 12);
            }
          }
        }
        _pushBrainStateToBubble();
        _notify();
      case BrainQuestion():
        _brainQuestionQueue.add(event);
        _notify();
      case PongReceived():
        break;
      case VoiceReady(:final sessionId):
        if (_currentVoice(sessionId) && !_voiceReady) {
          _voiceStartTimer?.cancel();
          _voiceReady = true;
          // Send the words captured while the PC was starting.
          for (final chunk in _micBuffer) {
            _sendMicChunk(chunk);
          }
          _micBuffer.clear();
          unawaited(_overlay.voiceReady());
          _addLog(LogKind.info, strings.voiceReady);
          _notify();
        }
      case VoiceError(:final sessionId, :final message):
        if (_currentVoice(sessionId)) {
          final reason = (message != null && message.isNotEmpty)
              ? message
              : strings.voiceNotStarted;
          if (_voiceSessionId != null && !_voiceReady) {
            unawaited(_talkWithPhoneSpeech(reason));
          } else {
            _endVoiceSession(error: reason);
          }
        }
      case VoiceStateChanged(:final sessionId, :final state, :final message):
        if (_currentVoice(sessionId)) {
          if (state == 'ended') {
            _endVoiceSession();
          } else {
            unawaited(_overlay.voiceState(state, message: message));
          }
        }
      case VoiceTranscript(
        :final sessionId,
        :final role,
        :final text,
        :final isFinal,
      ):
        if (_currentVoice(sessionId) && isFinal) {
          _liveWords = role == 'assistant' ? text : strings.youSaid(text);
          _addLog(role == 'assistant' ? LogKind.ok : LogKind.sent, text);
          unawaited(_overlay.voiceTranscript(role, text));
          _notify();
        }
      case VoiceFlush(:final sessionId):
        if (_currentVoice(sessionId)) unawaited(_overlay.flushPlayback());
      case VoiceAudioReceived(:final frame):
        final picture = decodeVideoFrame(frame);
        if (picture != null) {
          _onVideoFrame(picture);
          break;
        }
        final piece = FilePiece.decode(frame);
        if (piece != null) {
          _transfers.onPiece(piece);
          break;
        }
        final decoded = decodeVoiceFrame(frame);
        if (decoded != null &&
            decoded.kind == VoiceFrame.kindReply &&
            !_sessionQuiet &&
            _voiceReady &&
            decoded.sessionId == _voiceSessionId) {
          _overlay.playReplyAudio(decoded.pcm);
        }
    }
  }

  // Older PCs omit the id. Even those events require an active session.
  bool _currentVoice(int? id) =>
      voiceActive && !_phoneSpeechOn && (id == null || id == _voiceSessionId);

  Future<void> _openVideo(int width, int height) async {
    _videoOn = true;
    final texture = await _video.open(width, height);
    if (_disposed || !_videoOn) return;
    if (texture == null) {
      _onVideoFailed();
      return;
    }
    _videoTexture = texture;
    _frameBytes = null;
    _notify();
  }

  void _onVideoFrame(VideoFrame frame) {
    if (!_videoOn) return;
    final couldPoint = canPoint;
    _frameAt = DateTime.now();
    if (frame.data.isNotEmpty) _video.push(frame.atMs, frame.data);
    // The texture draws itself; the screens need no rebuild for it.
    if (!couldPoint) _notify();
  }

  void _onVideoFailed() {
    _videoFailures++;
    _closeVideo();
    _askForLive();
    _notify();
  }

  /// Android took the picture away; ask for a new start of the video.
  void _onVideoLost() {
    _closeVideo();
    _askForLive();
    _notify();
  }

  void _closeVideo() {
    if (!_videoOn && _videoTexture == null) return;
    _videoOn = false;
    _videoTexture = null;
    unawaited(_video.close());
  }

  void _askForLive() {
    if (!_liveEnabled || _livePaused || !isConnected) return;
    _connection?.send(_streamMessage(enabled: true));
  }

  void _clearPicture() {
    _closeVideo();
    _clearAnnotation();
    _frameBytes = null;
    _frameWidth = _frameHeight = 0;
    _frameAt = null;
    _masked = false;
  }

  /// The PC cannot be reached any more: nothing on screen may still
  /// look alive.
  void _onPcGone() {
    _clearPicture();
    _pingTimer?.cancel();
    _delivery.disconnected();
    if (_voiceSessionId != null) {
      _endVoiceSession(error: strings.voiceLost);
    } else {
      unawaited(phoneSpeech.stop());
    }
    _confirmQueue.clear();
    _routineQueue.clear();
    _brainQuestionQueue.clear();
    _run = null;
    _brainOn = false;
    _brainProgress = null;
    _brainLine = null;
    _brainPaused = false;
    _brainPauseReason = null;
    _silentKinds.clear();
    _pushBrainStateToBubble();
  }

  /// Keep what the PC says about itself for the next connection: the
  /// router may give it a new address, and a phone paired on Wi-Fi
  /// learns the relay. Believed only when it came encrypted.
  void _rememberPc(HelloAck hello) {
    final active = _active;
    if (active == null || !hello.secure) return;
    final learned = _active = active.copyWith(
      pcName: _pcName,
      secure: true,
      host: hello.lanHost,
      port: hello.lanPort,
      relayUrl: hello.relayUrl,
      lanMac: hello.lanMac,
    );
    if (_pairing != null && _pairing!.code == learned.code) {
      _pairing = learned;
      unawaited(_savePairing());
    }
  }

  /// Another phone was removed on the PC, so the pairing code changed.
  /// This phone stays paired; it only has to come back with the new one.
  void _takeNewCode(String code) {
    final old = _pairing;
    if (old == null || code == old.code) return;
    final connection = _connection;
    _pairing = old.copyWith(code: code);
    unawaited(_savePairing());
    // The PC restarts its connections now. Through the relay this
    // phone would keep waiting in the old room.
    Timer(const Duration(seconds: 3), () {
      if (!_disposed && identical(connection, _connection)) _dropAndRetry();
    });
  }

  /// Permission চাওয়ার জবাব PC-তে পাঠানো। Dialog থেকে হ্যাঁ/না এলে ডাকা হয়।
  /// The answer always goes to the question that was on screen, even
  /// when the list changed while the dialog was open.
  void answerConfirm(ConfirmRequested request, bool approved) {
    _confirmQueue.removeWhere(
      (q) => identical(q, request) || (q.id != null && q.id == request.id),
    );
    _connection?.send(PhoneMessages.confirmResult(request.id, approved));
    _notify();
  }

  /// Routine প্রস্তাবের জবাব PC-তে পাঠানো।
  void answerRoutine(bool approved) {
    if (_routineQueue.isEmpty) return;
    final proposal = _routineQueue.removeAt(0);
    _connection?.send(PhoneMessages.routineResult(proposal.id, approved));
    _notify();
  }

  /// Brain-এর প্রশ্নের জবাব PC-তে পাঠানো। ফাঁকা answer মানে
  /// "জানি না" — PC তখন কাজটা থামিয়ে দেয়, আন্দাজে এগোয় না।
  void answerBrainQuestion(String answer) {
    if (_brainQuestionQueue.isEmpty) return;
    final question = _brainQuestionQueue.removeAt(0);
    _connection?.send(PhoneMessages.brainAnswer(question.id, answer.trim()));
    _notify();
  }

  // --- Brain control: pause / resume / redirect ---

  /// Pause the running brain task. The banner shows at once; if
  /// the PC app does not accept pausing, its error answer takes
  /// the banner back and says so in the log.
  bool pauseBrain() {
    if (!isConnected || _brainPaused) return false;
    final id = 'brain-pause-${++_idCounter}';
    _silentKinds[id] = 'brain_pause';
    _send(PhoneMessages.brainPause(id));
    _brainPaused = true;
    _brainPauseReason = strings.pausedByYou;
    _pushBrainStateToBubble();
    _notify();
    return true;
  }

  bool resumeBrain() {
    if (!isConnected || !_brainPaused) return false;
    final id = 'brain-resume-${++_idCounter}';
    _silentKinds[id] = 'brain_resume';
    _send(PhoneMessages.brainResume(id));
    _brainPaused = false;
    _brainPauseReason = null;
    _pushBrainStateToBubble();
    _notify();
    return true;
  }

  /// Change the running task's goal at its next step.
  bool redirectBrain(String goal) {
    final trimmed = goal.trim();
    if (!isConnected || trimmed.isEmpty) return false;
    final id = 'brain-redirect-${++_idCounter}';
    _silentKinds[id] = 'brain_redirect';
    _send(PhoneMessages.brainRedirect(id, trimmed));
    _brainRedirectedGoal = trimmed;
    _brainPaused = false;
    _brainPauseReason = null;
    _addLog(LogKind.sent, strings.taskChanged(trimmed));
    _pushBrainStateToBubble();
    _notify();
    return true;
  }

  // --- Annotation + notice ---

  void _showAnnotation(AnnotationReceived annotation) {
    _annotation = annotation;
    _annotationAt = DateTime.now();
    _annotationTimer?.cancel();
    _annotationTimer = Timer(const Duration(seconds: 6), () {
      _annotation = null;
      _annotationAt = null;
      _notify();
    });
    // The marker needs a current picture under it. If the last
    // frame is missing or older than the mark, ask for one
    // screenshot quietly (its result stays out of the log).
    final frameStale =
        _frameAt == null ||
        DateTime.now().difference(_frameAt!) > const Duration(seconds: 5);
    if (isConnected && frameStale && !_liveEnabled) {
      final id = 'shot-${++_idCounter}';
      _silentKinds[id] = 'screenshot';
      _send(PhoneMessages.action(id, 'screenshot'));
    }
  }

  void dismissAnnotation() {
    _clearAnnotation();
    _notify();
  }

  void _clearAnnotation() {
    _annotationTimer?.cancel();
    _annotation = null;
    _annotationAt = null;
    _drawing = const [];
  }

  void dismissNotice() {
    _noticeTimer?.cancel();
    _notice = null;
    _notify();
  }

  // --- Catalog / usage / PC settings ---

  /// Ask the PC for its own command list (the help command). The
  /// answer replaces the built-in list when the PC sends one.
  void requestCatalog() {
    if (!isConnected) return;
    final id = 'catalog-${++_idCounter}';
    _silentKinds[id] = 'catalog';
    _send(PhoneMessages.command(id, 'help'));
  }

  void requestUsage() {
    if (!isConnected) return;
    final id = 'usage-${++_idCounter}';
    _silentKinds[id] = 'usage';
    _send(PhoneMessages.command(id, 'usage'));
  }

  void requestPcSettings() {
    if (!isConnected) return;
    final id = 'settings-${++_idCounter}';
    _silentKinds[id] = 'settings_request';
    _send(PhoneMessages.settingsRequest(id));
  }

  void _adoptPcSettings(PcSettings settings) {
    _pcSettings = _pcSettings.merge(settings);
    _settingsSync = SettingsSync.fromPc;
    unawaited(_savePcSettings());
  }

  Future<void> _savePcSettings() async {
    try {
      final prefs = await SharedPreferences.getInstance();
      await prefs.setString('pcSettings', jsonEncode(_pcSettings.toJson()));
    } catch (_) {
      // Saving must never break the settings change itself.
    }
  }

  /// Change one PC setting from the phone: saved here at once,
  /// sent to the PC when connected. Only the changed field goes,
  /// so nothing else on the PC is overwritten.
  void updatePcSettings({
    bool? privateMode,
    AutonomyLevel? autonomy,
    bool? voiceReply,
    String? customInstructions,
    bool? annotateOnly,
    bool? pauseOnUserInput,
    bool? clipboardSync,
    String? workSpeed,
  }) {
    _pcSettings = _pcSettings.merge(
      PcSettings(
        privateMode: privateMode,
        autonomy: autonomy,
        voiceReply: voiceReply,
        customInstructions: customInstructions,
        annotateOnly: annotateOnly,
        pauseOnUserInput: pauseOnUserInput,
        clipboardSync: clipboardSync,
        workSpeed: workSpeed,
      ),
    );
    unawaited(_savePcSettings());
    if (isConnected) {
      final id = 'settings-${++_idCounter}';
      _silentKinds[id] = 'settings_update';
      _send(
        PhoneMessages.settingsUpdate(
          id,
          privateMode: privateMode,
          autonomy: autonomy,
          voiceReply: voiceReply,
          customInstructions: customInstructions,
          annotateOnly: annotateOnly,
          pauseOnUserInput: pauseOnUserInput,
          clipboardSync: clipboardSync,
          workSpeed: workSpeed,
        ),
      );
      _settingsSync = SettingsSync.sent;
    } else {
      _settingsSync = SettingsSync.phoneOnly;
    }
    _notify();
  }

  /// Answers to messages the phone sent by itself. Success needs
  /// no words; "unknown_type" from an older PC is turned into an
  /// honest status instead of a fake success.
  void _onSilentResult(String kind, {required bool ok, String? error}) {
    if (ok) {
      if (kind == 'settings_update') _settingsSync = SettingsSync.sent;
      return;
    }
    final unknown = error == 'unknown_type' || error == 'unknown_action';
    switch (kind) {
      case 'settings_request':
        // Older PC: keep the phone-saved settings, say nothing
        // until the user actually changes one.
        if (_settingsSync == SettingsSync.unknown) {
          _settingsSync = SettingsSync.phoneOnly;
        }
      case 'settings_update':
        _settingsSync = SettingsSync.phoneOnly;
        _addLog(LogKind.fail, strings.settingNotTaken);
      case 'brain_pause':
        if (unknown) {
          _brainPaused = false;
          _brainPauseReason = null;
          _addLog(LogKind.fail, strings.pauseNotSupported);
          _pushBrainStateToBubble();
        }
      case 'brain_resume':
      case 'brain_redirect':
        if (unknown) _addLog(LogKind.fail, strings.pauseNotSupported);
      default:
        break;
    }
  }

  void _finishLastStep() {
    if (_brainSteps.isEmpty) return;
    final last = _brainSteps.last;
    if (last.duration == null) {
      _brainSteps[_brainSteps.length - 1] = last.withDuration(
        DateTime.now().difference(last.at),
      );
    }
  }

  /// Mirror the brain state on the floating bubble.
  void _pushBrainStateToBubble() {
    final state = _brainPaused
        ? BubbleBrainState.paused
        : (_brainProgress == null
              ? BubbleBrainState.idle
              : _brainProgress!.contains('Looking at the screen') ||
                    _brainProgress!.contains('Screen দেখছি')
              ? BubbleBrainState.thinking
              : BubbleBrainState.working);
    unawaited(
      _overlay.setBrainState(
        state,
        message: _brainPaused ? _brainPauseReason : _brainProgress,
      ),
    );
  }

  /// False while another app is in front. Set by the app itself.
  bool appInFront = true;

  String? _questionOnBubble;

  /// A question the user cannot see is a job that fails for no
  /// reason: it runs out of time on the PC. So it also goes to the
  /// bubble, and becomes a notification when another app is in front.
  void _pushQuestionToBubble() {
    final confirm = pendingConfirm;
    final open = confirm == null ? pendingBrainQuestion : null;
    final written = confirm?.message?.trim() ?? '';
    final text = confirm != null
        ? (written.isEmpty ? strings.confirmFallback : written)
        : open?.question;
    if (text == _questionOnBubble) return;
    _questionOnBubble = text;
    unawaited(_overlay.setQuestion(text, yesNo: confirm != null));
    if (text != null && !appInFront) {
      unawaited(
        _overlay.showNoticeNotification(
          title: strings.questionNotice,
          body: text,
        ),
      );
    }
  }

  Future<void> setNotchAvoid(bool avoid) async {
    await _overlay.setNotchAvoid(avoid);
    await refreshOverlay();
  }

  void _startPingWatchdog() {
    _pingTimer?.cancel();
    _pingAt = null;
    _missedPings = 0;
    _pingTimer = Timer.periodic(const Duration(seconds: 10), (_) {
      if (!isConnected) return;
      final asked = _pingAt;
      // Counted in unanswered pings, not in time: Android stops the
      // clock while the app is in the background.
      final answered = asked == null || _lastMessageAt.isAfter(asked);
      _missedPings = answered ? 0 : _missedPings + 1;
      if (_missedPings >= 2) {
        // PC কোনো জবাব দিচ্ছে না। Socket বন্ধ করলে TransportDown এসে
        // আবার connect করার চেষ্টা শুরু হবে।
        _dropAndRetry();
        return;
      }
      _pingAt = DateTime.now();
      _connection?.send(PhoneMessages.ping(_nextId()));
      // PC-তে কেউ unlock করলে খবরটা নিজে থেকে নাও আসতে পারে,
      // তাই মাঝে মাঝে অবস্থাটা আবার জেনে নেওয়া হয়।
      requestStatus();
    });
  }

  String _nextId() => '$_idPrefix-${++_idCounter}';

  /// PC-র এখনকার অবস্থা (awake / locked / sleeping) আবার জানতে চাওয়া।
  /// জবাব status message হয়ে আসবে, banner সঙ্গে সঙ্গে বদলে যাবে।
  void requestStatus() {
    if (!isConnected) return;
    final id = 'status-${++_idCounter}';
    _statusRequestIds.add(id);
    if (_statusRequestIds.length > 20) {
      _statusRequestIds.remove(_statusRequestIds.first);
    }
    _connection?.send(PhoneMessages.statusRequest(id));
  }

  /// App আবার সামনে এলে (resume) অবস্থাটা নতুন করে জেনে নেওয়া।
  /// পেছনে থাকার সময় PC unlock হয়ে থাকতে পারে।
  void onAppResumed() {
    // The user may have just changed "Display over other apps" or
    // mic permission in Android Settings; re-check every resume.
    unawaited(_overlay.refreshState().then((_) => _notify()));
    if (_livePaused) {
      _livePaused = false;
      _askForLive();
    }
    recheckLink();
    unawaited(_shareCopiedText());
  }

  /// Nobody looks at the live view now, so the PC need not send it.
  void onAppHidden() {
    if (!_liveEnabled || _livePaused) return;
    _livePaused = true;
    if (isConnected) _connection?.send(_streamMessage(enabled: false));
    _clearPicture();
    _notify();
  }

  /// The app came to the front or the phone changed network: find out
  /// now whether the connection still works, do not wait for timers.
  void recheckLink() {
    if (_pairing == null || _manualDisconnect || _authFailed) return;
    if (!isConnected) {
      if (_linkState == LinkState.connecting) return;
      _reconnectDelaySeconds = 1;
      unawaited(_attemptConnect());
      return;
    }
    final asked = DateTime.now();
    _connection?.send(PhoneMessages.ping(_nextId()));
    requestStatus();
    _probeTimer?.cancel();
    _probeTimer = Timer(const Duration(seconds: 4), () {
      if (isConnected && !_lastMessageAt.isAfter(asked)) _dropAndRetry();
    });
    unawaited(_preferWifi());
  }

  /// Back home on the PC's Wi-Fi: leave the relay when nothing is
  /// going on.
  Future<void> _preferWifi() async {
    final info = _pairing;
    if (info == null || !_viaRelay || !info.secure || !info.hasLan) return;
    if (DateTime.now().isBefore(_lanAgainAt)) return;
    if (!await lanProbe(info.host, info.port)) return;
    final busy = brainWorking || voiceActive || _delivery.waiting > 0;
    if (isConnected && _viaRelay && !busy) _dropAndRetry();
  }

  /// The PC can switch the language of its answers.
  bool _pcHasWords = false;

  bool _send(Map<String, Object?> message) {
    if (!isConnected) return false;
    return _connection?.send(message) ?? false;
  }

  /// লেখা বা কথা থেকে আসা command পাঠানো।
  /// [canWait]: may go out later when there is no connection now (not
  /// for "yes" to something on the screen).
  SendResult sendCommand(String text, {bool canWait = true}) {
    final trimmed = text.trim();
    if (trimmed.isEmpty) return SendResult.notConnected;
    final id = _nextId();
    final message = PhoneMessages.command(id, trimmed);
    final result = switch (_linkState) {
      LinkState.connected =>
        _deliver(message, trimmed) ? SendResult.sent : SendResult.notConnected,
      LinkState.connecting || LinkState.reconnecting
          when canWait && _pairing != null =>
        _delivery.add(message, label: trimmed)
            ? SendResult.waiting
            : SendResult.notConnected,
      LinkState.pcOffline
          when canWait && (_connection?.saveForLater(id, trimmed) ?? false) =>
        SendResult.kept,
      _ => SendResult.notConnected,
    };
    if (result == SendResult.kept) _keptCommands++;
    if (result != SendResult.notConnected) _addLog(LogKind.sent, trimmed);
    if (result == SendResult.waiting) {
      _addLog(LogKind.info, strings.waitingToSend);
    }
    _notify();
    return result;
  }

  bool _deliver(Map<String, Object?> message, String label) => _delivery.online
      ? _delivery.add(message, label: label, canWait: false)
      : _send(message);

  /// Quick button-এর কাজ: screenshot, sleep, lock, volume_up,
  /// volume_down, volume_mute।
  bool sendAction(String action, String logLabel, {bool confirmed = false}) {
    final sent =
        isConnected &&
        _deliver(
          PhoneMessages.action(_nextId(), action, confirmed: confirmed),
          logLabel,
        );
    if (sent) _addLog(LogKind.sent, logLabel);
    _notify();
    return sent;
  }

  /// Live screen-এ tap করলে PC-তে click। x, y হলো 0..1 অংশ।
  /// [doubleClick] হলে PC-তে double click যাবে।
  bool sendClick(
    double x,
    double y, {
    bool rightButton = false,
    bool doubleClick = false,
  }) {
    if (!canPoint || !x.isFinite || !y.isFinite) return false;
    return _send({
      ...PhoneMessages.click(
        _nextId(),
        x: x,
        y: y,
        button: rightButton ? 'right' : 'left',
      ),
      if (doubleClick) 'double': true,
    });
  }

  /// Live screen-এ আঙুল টেনে PC-তে scroll। [amount] হলো mouse
  /// wheel-এর notch: ধনাত্মক = উপরে, ঋণাত্মক = নিচে। x, y দিলে
  /// আঙুলের নিচের window-টাই scroll হবে।
  bool sendScroll(int amount, {double? x, double? y}) {
    if (amount == 0 || !canPoint) return false;
    return _send({
      'type': 'action',
      'id': _nextId(),
      'action': 'scroll',
      'amount': amount.clamp(-50, 50),
      if (x != null) 'x': x.clamp(0.0, 1.0),
      if (y != null) 'y': y.clamp(0.0, 1.0),
    });
  }

  /// Press at one place, let go at another: move a window, mark text.
  bool sendDrag(Offset from, Offset to) =>
      canPoint &&
      from.isFinite &&
      to.isFinite &&
      _send({
        'type': 'action',
        'id': _nextId(),
        'action': 'drag',
        'x': from.dx.clamp(0.0, 1.0),
        'y': from.dy.clamp(0.0, 1.0),
        'toX': to.dx.clamp(0.0, 1.0),
        'toY': to.dy.clamp(0.0, 1.0),
      });

  /// Type [text] as it is into the app in front on the PC. The words
  /// stay out of the activity log: this may be a password.
  bool sendTyping(String text) =>
      text.isNotEmpty &&
      isConnected &&
      _deliver({
        ...PhoneMessages.action(_nextId(), 'type_text'),
        'text': text,
      }, 'Typing');

  /// Press a key or a combination on the PC, like `enter` or `ctrl+c`.
  bool sendKey(String keys) =>
      isConnected &&
      _deliver({
        ...PhoneMessages.action(_nextId(), 'key_press'),
        'keys': keys,
      }, keys);

  /// Stream চালু/বন্ধের message। width জানালে PC সেই মাপের বেশি
  /// বড় ছবি পাঠায় না; quality PC নিজে link বুঝে কমায়-বাড়ায়।
  Map<String, Object?> _streamMessage({required bool enabled}) =>
      PhoneMessages.stream(
        enabled: enabled,
        // The relay carries 30 messages a second for everything.
        fps: _viaRelay ? min(_liveFps, 12) : _liveFps,
        width: _liveWidth,
        video: _video.supported && _videoFailures < 2,
      );

  void setLive({required bool enabled, int? fps, int? width}) {
    _liveEnabled = enabled;
    if (!enabled) _clearPicture();
    if (fps != null) _liveFps = fps.clamp(1, 30);
    if (width != null) _liveWidth = width.clamp(320, 2560);
    if (isConnected) {
      _connection?.send(_streamMessage(enabled: enabled));
    }
    _notify();
  }

  /// বড় Stop button: PC-কে সব কাজ বন্ধ করতে বলা। Live ছবি থাকে, যাতে
  /// দেখা যায় PC সত্যিই থেমেছে।
  /// Connected না থাকলে false ফেরত দেয়, ভুয়া সফল দেখায় না।
  bool stopAll() {
    // An old picture goes; a live one stays, without its mark.
    _liveEnabled ? _clearAnnotation() : _clearPicture();
    if (!_phoneSpeechOn) unawaited(phoneSpeech.stop());
    if (_voiceSessionId != null) {
      _send(PhoneMessages.voiceStop(_voiceSessionId!));
      _endVoiceSession();
      unawaited(_overlay.stopTalk());
    }
    // Nothing that is still waiting may start after Stop.
    _run = null;
    _delivery.clear();
    final sent =
        isConnected &&
        _deliver(PhoneMessages.action(_nextId(), 'stop'), strings.stop);
    _brainOn = false;
    _brainPaused = false;
    _brainPauseReason = null;
    _brainProgress = null;
    _finishLastStep();
    _pushBrainStateToBubble();
    if (sent) _addLog(LogKind.sent, strings.stop);
    _notify();
    return sent;
  }

  /// নিজে connection কাটা। Pairing মনে থাকে, পরে আবার connect করা যায়।
  Future<void> disconnect() async {
    // A live voice session must not keep streaming to a dead
    // connection with the bubble still claiming "talking".
    if (_voiceSessionId != null) {
      _send(PhoneMessages.voiceStop(_voiceSessionId!));
      _endVoiceSession();
      unawaited(_overlay.stopTalk());
    }
    _manualDisconnect = true;
    _attempt++;
    _reconnectTimer?.cancel();
    _probeTimer?.cancel();
    _delivery.clear();
    _onPcGone();
    dismissAnnotation();
    dismissNotice();
    await _teardownConnection();
    _linkState = LinkState.disconnected;
    _pushOverlayConnection();
    _notify();
  }

  /// আবার connect করা (নিজে কাটার পর, বা code বদলে যাওয়ার পর)।
  Future<void> reconnect() async {
    _manualDisconnect = false;
    _authFailed = false;
    _reconnectDelaySeconds = 1;
    _lanAgainAt = DateTime.fromMillisecondsSinceEpoch(0);
    await _attemptConnect(first: true);
  }

  /// এই PC বাদ দেওয়া: pairing তথ্য মুছে ফেলা।
  Future<void> unpair() async {
    _transfers.clear();
    await disconnect();
    _pairing = null;
    _pcName = null;
    _pcState = PcState.unknown;
    _clearPicture();
    _liveEnabled = false;
    _brainProgress = null;
    _brainLine = null;
    _brainSteps.clear();
    _brainRedirectedGoal = null;
    _usageToday = null;
    _catalog = fallbackCatalog;
    _catalogFromPc = false;
    _log.clear();
    await Vault.forgetPairing();
    _notify();
  }

  Future<void> _savePairing() async {
    final info = _pairing;
    if (info != null) await Vault.savePairing(info);
  }

  Future<void> _teardownConnection() async {
    _pingTimer?.cancel();
    _helloTimer?.cancel();
    final sub = _eventSub;
    _eventSub = null;
    await sub?.cancel();
    final connection = _connection;
    _connection = null;
    await connection?.dispose();
  }

  void _addLog(
    LogKind kind,
    String text, {
    List<String> suggestions = const [],
    bool needsConfirmation = false,
    Uint8List? picture,
  }) {
    _log.insert(
      0,
      LogEntry(
        time: DateTime.now(),
        kind: kind,
        text: text,
        suggestions: suggestions,
        needsConfirmation: needsConfirmation,
        picture: picture,
      ),
    );
    if (_log.length > 50) _log.removeRange(50, _log.length);
  }

  void _notify() {
    if (_disposed) return;
    _pushQuestionToBubble();
    notifyListeners();
  }

  // --- Files, clipboard, own buttons, waking ---

  /// A longer job is over. Its words are in the list already; the
  /// picture joins them, and it becomes news when another app is open.
  void _onTaskDone(TaskDone event) {
    final at = _log.indexWhere(
      (e) => e.kind != LogKind.sent && e.text == event.message,
    );
    if (at >= 0 && at < 6 && event.picture != null) {
      final old = _log[at];
      _log[at] = LogEntry(
        time: old.time,
        kind: old.kind,
        text: old.text,
        suggestions: old.suggestions,
        needsConfirmation: old.needsConfirmation,
        picture: event.picture,
      );
    } else if (at < 0 && event.message.isNotEmpty) {
      _addLog(
        event.ok ? LogKind.ok : LogKind.fail,
        event.message,
        picture: event.picture,
      );
    }
    // Pictures are large; the older ones go.
    var pictures = 0;
    for (var i = 0; i < _log.length; i++) {
      final e = _log[i];
      if (e.picture != null && ++pictures > 5) {
        _log[i] = LogEntry(
          time: e.time,
          kind: e.kind,
          text: e.text,
          suggestions: e.suggestions,
        );
      }
    }
    if (!appInFront) {
      unawaited(
        _overlay.showNoticeNotification(
          title: event.ok ? strings.taskDoneTitle : strings.taskFailedTitle,
          body: event.message.isEmpty ? event.goal : event.message,
          picture: event.picture,
        ),
      );
    }
    _notify();
  }

  void _onFileOver(FileMove move) {
    final ok = move.state == MoveState.done;
    final text = !ok
        ? [
            strings.fileFailed(move.name),
            if (move.message.isNotEmpty) move.message,
          ].join(' ')
        : move.toPc
        ? strings.fileOnPc(move.name)
        : strings.fileOnPhone(move.name);
    _addLog(ok ? LogKind.ok : LogKind.fail, text);
    if (ok) {
      _pastFiles = [
        PastFile(
          name: move.name,
          size: move.size,
          toPc: move.toPc,
          when: DateTime.now(),
          uri: move.toPc ? null : move.uri,
        ),
        ..._pastFiles,
      ].take(PastFile.most).toList();
      unawaited(_keepPastFiles());
    }
    if (!appInFront) {
      unawaited(
        _overlay.showNoticeNotification(title: strings.newsNotice, body: text),
      );
    }
  }

  Future<void> _keepPastFiles() async {
    final prefs = await SharedPreferences.getInstance();
    await prefs.setString(
      'pastFiles',
      jsonEncode([for (final f in _pastFiles) f.toJson()]),
    );
  }

  /// Take them off the list. The files stay.
  void forgetFiles() {
    _pastFiles = const [];
    unawaited(_keepPastFiles());
    _notify();
  }

  /// Let the person pick files, then send them. Null = nothing picked,
  /// or they are on their way; otherwise what is wrong.
  Future<String?> pickAndSendFiles() async => _sendFiles(await _files.pick());

  /// Without a connection they wait and go as soon as the PC is there.
  String? _sendFiles(List<PhoneFile> files) {
    final fits = [for (final file in files) _transfers.sendFile(file)];
    return fits.contains(false) ? strings.fileTooLarge : null;
  }

  Future<void> acceptFile(FileMove move) => _transfers.accept(move);
  void cancelFile(FileMove move) => _transfers.cancel(move);
  void dismissFile(FileMove move) => _transfers.dismiss(move);
  Future<bool> openFile(FileMove move) async =>
      move.uri != null && await _files.open(move.uri!);
  Future<bool> openPastFile(PastFile file) async =>
      file.uri != null && await _files.open(file.uri!);

  void _onOpened(Opened opened) {
    // Choosing SayDesk in "Share" is the yes already.
    if (opened.files.isNotEmpty) {
      final why = _sendFiles(opened.files);
      if (why != null) _addLog(LogKind.fail, why);
    }
    if (opened.text != null) {
      _sharedText = opened.text;
      _openTab = 'talk';
    }
    if (opened.open != null) _openTab = opened.open;
    if (opened.open == 'talk') _whenConnected(startTalkFromApp);
    if (opened.open == 'screen') {
      _whenConnected(() => setLive(enabled: true));
    }
    for (final button in _buttons) {
      if (button.id == opened.button) _whenConnected(() => runButton(button));
    }
    _notify();
  }

  /// A tap on the widget starts the app; the connection takes a moment.
  void _whenConnected(void Function() then) {
    var waited = 0;
    Timer.periodic(const Duration(milliseconds: 200), (timer) {
      if (_disposed || ++waited > 60) {
        timer.cancel();
      } else if (isConnected) {
        timer.cancel();
        then();
      }
    });
  }

  /// Text shared to the app, for the text box. Given out once.
  String? takeSharedText() {
    final text = _sharedText;
    _sharedText = null;
    return text;
  }

  /// "talk" or "screen", asked for by the widget. Given out once.
  String? takeOpenTab() {
    final tab = _openTab;
    _openTab = null;
    return tab;
  }

  /// Android lets an app read the clipboard only while it is open, so
  /// what was copied elsewhere goes over when the person comes here.
  Future<void> _shareCopiedText() async {
    if (!isConnected || !(_pcSettings.clipboardSync ?? false)) return;
    final text = await _files.copiedText();
    if (text == null || text.isEmpty || text == _lastCopied) return;
    _lastCopied = text;
    if (text.length <= 100000) _send(PhoneMessages.clipboard(text));
  }

  Future<void> saveButton(OwnButton button) async {
    final at = _buttons.indexWhere((b) => b.id == button.id);
    _buttons = [
      for (final (i, old) in _buttons.indexed) i == at ? button : old,
      if (at < 0) button,
    ];
    await _keepButtons();
  }

  Future<void> deleteButton(OwnButton button) async {
    _buttons = [
      for (final old in _buttons)
        if (old.id != button.id) old,
    ];
    await _keepButtons();
  }

  Future<void> _keepButtons() async {
    _notify();
    _showButtonsOnWidget();
    final prefs = await SharedPreferences.getInstance();
    await prefs.setString(
      'ownButtons',
      jsonEncode([for (final b in _buttons) b.toJson()]),
    );
  }

  void _showButtonsOnWidget() => unawaited(
    _files.showButtons([
      for (final b in _buttons.take(3)) (id: b.id, name: b.name),
    ]),
  );

  bool runButton(OwnButton button) {
    if (!isConnected || _run != null) return false;
    _run = ButtonRun(button);
    _addLog(LogKind.sent, button.name);
    _sendNextLine();
    _notify();
    return true;
  }

  void _sendNextLine() {
    final run = _run;
    final line = run?.take();
    if (run == null || line == null) {
      _run = null;
      return;
    }
    final id = run.commandId = _nextId();
    if (!_deliver(PhoneMessages.command(id, line), line)) _run = null;
  }

  /// Null when the signal went out, otherwise why not.
  Future<String?> wakePc() async {
    final pairing = _pairing;
    final mac = pairing?.lanMac;
    if (pairing == null || mac == null) return strings.wakeOnlyWifi;
    if (!await sendWake(mac, pairing.host)) return strings.wakeOnlyWifi;
    _reconnectDelaySeconds = 1;
    return null;
  }

  // --- Floating bubble + voice: public controls for the UI ---

  Future<void> refreshOverlay() async {
    await _overlay.refreshState();
    _notify();
  }

  Future<bool> openOverlaySettings() => _overlay.openOverlaySettings();
  Future<bool> requestMicPermission() async {
    final ok = await _overlay.requestMicPermission();
    await refreshOverlay();
    return ok;
  }

  Future<bool> requestNotificationPermission() async {
    final ok = await _overlay.requestNotificationPermission();
    await refreshOverlay();
    return ok;
  }

  Future<bool> openAppSettings() => _overlay.openAppSettings();

  Future<void> showBubble() async {
    await _overlay.showBubble();
    _pushOverlayConnection();
    await refreshOverlay();
  }

  Future<void> hideBubble() async {
    if (_voiceSessionId != null) {
      _send(PhoneMessages.voiceStop(_voiceSessionId!));
      _endVoiceSession();
    }
    await _overlay.hideBubble();
    await refreshOverlay();
  }

  /// Always listening on/off. Turning on must happen from this open
  /// app (Android 14+ microphone service rule).
  Future<void> setAlwaysListening(bool on) async {
    if (on) {
      await _overlay.armAlwaysListening();
    } else {
      if (_voiceSessionId != null) {
        _send(PhoneMessages.voiceStop(_voiceSessionId!));
        _endVoiceSession();
      }
      await _overlay.disarmAlwaysListening();
    }
    _pushOverlayConnection();
    await refreshOverlay();
  }

  /// Mic button inside the app: same path as tapping the bubble.
  Future<void> startTalkFromApp() async {
    await _overlay.startTalk();
    // A service started by this tap has not heard the connection
    // status yet; the panel must not claim "Not connected".
    _pushOverlayConnection();
    await refreshOverlay();
  }

  Future<void> stopTalkFromApp() async {
    _finishTalk();
    await _overlay.stopTalk();
    await refreshOverlay();
  }

  /// The user is done speaking. Words the phone wrote down itself are
  /// sent now; only Stop throws them away.
  void _finishTalk() {
    if (_phoneSpeechOn) return _sendPhoneWords(asked: true);
    final sessionId = _voiceSessionId;
    if (sessionId == null) return;
    _send(PhoneMessages.voiceStop(sessionId));
    _endVoiceSession();
  }

  /// The one talk button of every screen: starts a talk with the PC, or
  /// ends the one that runs. Returns what is in the way, or null.
  Future<String?> toggleTalk() async {
    if (talking) {
      await stopTalkFromApp();
      return null;
    }
    if (!isConnected) return strings.connectFirst;
    if (!overlayState.supported) {
      // No service for live sound here: the phone writes the words down.
      _voiceSessionId = _newVoiceSession();
      _liveWords = null;
      await _talkWithPhoneSpeech(strings.voiceUnavailable);
      return null;
    }
    if (!overlayState.micPermission && !await requestMicPermission()) {
      await refreshOverlay();
      if (!overlayState.micPermission) return strings.voiceUnavailable;
    }
    await startTalkFromApp();
    return null;
  }

  /// Mute: the talk goes on, but the PC gets silence from here.
  void setVoiceMuted(bool muted) {
    if (muted == _voiceMuted || (muted && !canMute)) return;
    _voiceMuted = muted;
    unawaited(_overlay.setMuted(muted));
    _notify();
  }

  void _pushOverlayConnection() {
    unawaited(
      _overlay.setConnectionStatus(connected: isConnected, pcName: pcName),
    );
  }

  void _onOverlayAction(OverlayAction action) {
    switch (action) {
      case OverlayAction.talkRequested:
        _startVoiceSession();
      case OverlayAction.stopRequested:
        _finishTalk();
      case OverlayAction.muteChanged:
        _voiceMuted = canMute && _overlay.state.muted;
      case OverlayAction.interrupt:
        final sessionId = _voiceSessionId;
        if (sessionId != null && _voiceReady) {
          _send(PhoneMessages.voiceInterrupt(sessionId));
        }
      case OverlayAction.stopAllRequested:
        stopAll();
      case OverlayAction.pauseRequested:
        pauseBrain();
      case OverlayAction.resumeRequested:
        resumeBrain();
      case OverlayAction.confirmYes:
        if (pendingConfirm case final request?) answerConfirm(request, true);
      case OverlayAction.confirmNo:
        if (pendingConfirm case final request?) answerConfirm(request, false);
      case OverlayAction.networkChanged:
        recheckLink();
      case OverlayAction.stateChanged:
        _tellVoiceTrouble();
    }
    _notify();
  }

  /// The microphone's own trouble was only on the floating button. Who
  /// talks from a screen of the app must read it too.
  void _tellVoiceTrouble() {
    final trouble = _overlay.state.errorText;
    if (trouble == _lastVoiceTrouble) return;
    _lastVoiceTrouble = trouble;
    if (trouble == null || trouble.isEmpty) return;
    if (_log.isNotEmpty && _log.first.text == trouble) return;
    _addLog(LogKind.fail, trouble);
  }

  /// Bubble tap or speech detected: ask the PC to open a Gemini
  /// Live session. Mic audio is buffered until voice_ready so the
  /// first words are not lost. An old PC never answers voice_ready;
  /// after 6 seconds we say so plainly instead of hanging.
  void _startVoiceSession() {
    if (_voiceSessionId != null) return;
    if (!isConnected) {
      unawaited(_overlay.voiceFailed(strings.connectFirst));
      return;
    }
    final sessionId = _newVoiceSession();
    _voiceSessionId = sessionId;
    _voiceMuted = false;
    _sessionQuiet = _quietVoice;
    _liveWords = null;
    _voiceReady = false;
    _voiceSeq = 0;
    final recentFresh =
        _recentMicAt != null &&
        DateTime.now().difference(_recentMicAt!) < const Duration(seconds: 2);
    _micBuffer
      ..clear()
      ..addAll(recentFresh ? _recentMic : const <Uint8List>[]);
    _recentMic.clear();
    _recentMicAt = null;
    final sent = _send(
      PhoneMessages.voiceStart(_nextId(), sessionId, quiet: _sessionQuiet),
    );
    if (!sent) {
      _endVoiceSession(error: strings.connectFirst);
      return;
    }
    _voiceStartTimer?.cancel();
    _voiceStartTimer = Timer(const Duration(seconds: 6), () {
      if (_voiceSessionId == sessionId && !_voiceReady) {
        _send(PhoneMessages.voiceStop(sessionId));
        unawaited(_talkWithPhoneSpeech(strings.voiceNotStarted));
      }
    });
    _notify();
  }

  static int _newVoiceSession() {
    final id = DateTime.now().millisecondsSinceEpoch & 0x7fffffff;
    return id == 0 ? 1 : id; // contract: positive 31-bit
  }

  /// Live voice needs a Gemini key on the PC. Without it Talk still
  /// works: the phone turns the words into text and sends them as a
  /// normal command. [reason] is shown only when that fails too.
  Future<void> _talkWithPhoneSpeech(String reason) async {
    final sessionId = _voiceSessionId;
    if (sessionId == null || _phoneSpeechOn) return;
    _voiceStartTimer?.cancel();
    _micBuffer.clear();
    _phoneSpeechOn = true;
    // The phone's own speech service cannot be muted.
    _voiceMuted = false;
    _phoneWords = '';
    var sure = false;
    bool mine() => !_disposed && _phoneSpeechOn && _voiceSessionId == sessionId;
    _notify();
    try {
      if (!await phoneSpeech.init()) {
        if (mine()) _endVoiceSession(error: reason);
        return;
      }
      if (!mine()) return;
      await _overlay.phoneSpeech();
      if (!mine()) return;
      final used = await phoneSpeech.start(
        localeId: _voiceLocaleId,
        onWords: (heard, isFinal) {
          if (!mine() || heard.isEmpty) return;
          _phoneWords = heard;
          sure = isFinal;
          _liveWords = strings.youSaid(heard);
          unawaited(_overlay.voiceTranscript('user', heard));
          _notify();
        },
        onDone: () {
          if (mine()) _sendPhoneWords(sure: sure);
        },
      );
      if (mine() && used == null && _voiceLocaleId.startsWith('bn')) {
        _addLog(LogKind.info, strings.noBanglaSpeech);
        _notify();
      }
    } catch (_) {
      if (mine()) _endVoiceSession(error: reason);
    }
  }

  /// What the phone wrote down goes out as a command: when the phone is
  /// [sure] of every word, or when the user [asked] for it with a tap.
  /// Half a sentence never runs by itself.
  void _sendPhoneWords({bool sure = false, bool asked = false}) {
    final text = _phoneWords.trim();
    _phoneWords = '';
    final send = text.isNotEmpty && (sure || asked);
    _endVoiceSession(
      error: send || asked
          ? null
          : text.isEmpty
          ? strings.heardNothing
          : strings.heardPart(text),
    );
    if (!send) return;
    unawaited(_overlay.voiceTranscript('user', text));
    final result = sendCommand(text);
    if (result == SendResult.notConnected) {
      _addLog(LogKind.fail, strings.sendResult(result));
      _notify();
    }
  }

  void _endVoiceSession({String? error}) {
    _voiceStartTimer?.cancel();
    if (_phoneSpeechOn) {
      _phoneSpeechOn = false;
      unawaited(phoneSpeech.stop());
    }
    _voiceSessionId = null;
    _voiceReady = false;
    _voiceMuted = false;
    _micBuffer.clear();
    _recentMic.clear();
    _recentMicAt = null;
    if (error != null) {
      _addLog(LogKind.fail, error);
      unawaited(_overlay.voiceFailed(error));
    } else {
      unawaited(_overlay.voiceState('ended'));
    }
    _notify();
  }

  void _onMicAudio(Uint8List sound) {
    // Silence, not nothing: the PC still hears that the line is open.
    final pcm = _voiceMuted ? Uint8List(sound.length) : sound;
    if (_voiceSessionId == null) {
      _recentMic.add(pcm);
      _recentMicAt = DateTime.now();
      if (_recentMic.length > 25) _recentMic.removeAt(0);
      return;
    }
    if (!_voiceReady) {
      // About 3 seconds of 40 ms chunks; older audio is dropped.
      _micBuffer.add(pcm);
      if (_micBuffer.length > 75) _micBuffer.removeAt(0);
      return;
    }
    _sendMicChunk(pcm);
  }

  void _sendMicChunk(Uint8List pcm) {
    final sessionId = _voiceSessionId;
    if (sessionId == null) return;
    final frame = VoiceFrame(
      kind: VoiceFrame.kindMic,
      flags: 0,
      sequence: _voiceSeq++,
      sessionId: sessionId,
      pcm: pcm,
    ).encode();
    _connection?.sendBinary(frame);
  }

  /// শুধু test-এর জন্য: PC থেকে frame এসেছে এমন অবস্থা বানানো।
  /// Test only: pretend a message arrived from the PC.
  @visibleForTesting
  void debugHandleEvent(PcEvent event) => _onEvent(event);

  /// Test only: pretend the PC link is up (sends go nowhere).
  @visibleForTesting
  void debugMarkConnected() {
    _linkState = LinkState.connected;
    _notify();
  }

  /// Test only: a live talk that has just heard [words].
  @visibleForTesting
  void debugTalk(String words) {
    _voiceSessionId = 1;
    _voiceReady = true;
    _liveWords = strings.youSaid(words);
    _notify();
  }

  @visibleForTesting
  void debugSetFrame(Uint8List bytes, int width, int height) {
    _frameBytes = bytes;
    _frameWidth = width;
    _frameHeight = height;
    _frameAt = DateTime.now();
    _notify();
  }

  @override
  void dispose() {
    _disposed = true;
    _annotationTimer?.cancel();
    _noticeTimer?.cancel();
    _phoneSpeechOn = false;
    _voiceSessionId = null;
    unawaited(phoneSpeech.stop());
    _voiceStartTimer?.cancel();
    unawaited(_overlayActionSub?.cancel());
    unawaited(_micAudioSub?.cancel());
    unawaited(_overlay.dispose());
    _closeVideo();
    _attempt++;
    _reconnectTimer?.cancel();
    _pingTimer?.cancel();
    _helloTimer?.cancel();
    _probeTimer?.cancel();
    _delivery.clear();
    unawaited(_teardownConnection());
    super.dispose();
  }
}
