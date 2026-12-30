/// Phone app আর PC agent-এর মধ্যে কথা বলার নিয়ম (protocol v0.1)।
///
/// সব message JSON, WebSocket দিয়ে যায়।
///
/// Phone থেকে PC-তে:
///   {"type":"hello","app":"remote-pc-agent","role":"phone",
///    "version":"1.0.0","pairingCode":"123456"}
///   {"type":"command","id":"...","text":"Chrome খুলে YouTube চালাও"}
///   {"type":"action","id":"...","action":"screenshot"|"sleep"|"lock"|
///    "volume_up"|"volume_down"|"volume_mute"|"stop"}
///   {"type":"action","id":"...","action":"click","x":0.5,"y":0.5,
///    "button":"left"|"right"}   (x, y হলো screen-এর 0..1 অংশ)
///   {"type":"stream","enabled":true,"fps":2}
///   {"type":"ping","id":"..."}
///   {"type":"status_request","id":"..."}  (PC এখন awake/locked/sleeping কিনা জানতে চাওয়া;
///    PC জবাব দেয় {"type":"status",...} দিয়ে। পুরনো PC এটা না চিনলে
///    error result পাঠাতে পারে, phone সেটা চুপচাপ বাদ দেয়।)
///   {"type":"confirm_result","id":"...","approved":true}
///   {"type":"routine_result","id":"...","approved":false}
///   {"type":"brain_answer","id":"...","answer":"..."}  (brain question-এর
///    জবাব; answer ফাঁকা হলে PC কাজটা থামিয়ে দেয়, আন্দাজে করে না)
///
/// PC থেকে phone-এ:
///   {"type":"hello_ack","pcName":"...","state":"awake"|"locked"}
///   {"type":"auth_error","message":"..."}
///   {"type":"status","state":"awake"|"sleeping"|"locked","pcName":"..."}
///   {"type":"frame","format":"jpeg","width":1920,"height":1080,
///    "data":"base64 ছবি"}
///   {"type":"result","id":"...","ok":true,"message":"...",
///    "suggestions":["Chrome খোলো","..."]}   (suggestions থাকতেও পারে, নাও পারে)
///   {"type":"confirm","id":"...","message":"..."}   (permission চাওয়া)
///   {"type":"routine_proposal","id":"...","message":"..."}
///   {"type":"brain_progress","message":"Opening Chrome"}  (brain loop-এর
///    এক লাইনের খবর, আগের লাইনটা বদলে যায়; "Brain: ChatGPT" /
///    "Brain: Gemini free - ..." লাইনটাও এভাবেই আসে। পুরনো PC এটা
///    পাঠায় না, তখন শুধু শেষ result-টাই আসে — কিছু ভাঙে না।)
///   {"type":"brain_question","id":"...","question":"...",
///    "message":"..."}   (brain একটা প্রশ্ন করছে; জবাব brain_answer)
///   {"type":"notice","message":"...","kind":"timer"?}
///                                        (একমুখী খবর; timer শেষ হলেও
///                                         এভাবেই আসে: "Reminder: ..." /
///                                         "Timer finished (...)")
///   {"type":"annotation","x":500,"y":250,"px":960,"py":270,
///    "label":"Save button","radiusPx":46,"monitor":"all"}
///                                        ("show me where" দাগ; x/y PC-র
///                                         0..1000 grid-এ, phone 0..1
///                                         করে নেয়; 0..1 হয়ে এলেও চলে)
///   {"type":"brain_paused","reason":"..."}
///   {"type":"brain_resumed"}
///   {"type":"brain_redirected","goal":"..."}
///   {"type":"settings","settings":{...}}  (PC-র setting, নিচে দেখুন)
///   {"type":"pong","id":"..."}
///
/// Phone থেকে PC-তে (নতুন, PC না চিনলে error result আসে, phone
/// সেটা চুপচাপ বাদ দিয়ে সৎভাবে জানায় — পুরনো PC ভাঙে না):
///   {"type":"settings_request","id":"..."}
///   {"type":"settings_update","id":"...","settings":{
///      "privateMode":true,"autonomy":"ask_when_risky",
///      "autonomyLevel":"ask_when_risky","voiceReply":true,
///      "speakReplies":true,"customInstructions":"...",
///      "annotateOnly":false,"pauseOnUserInput":true}}
///                                        (শুধু বদলানো field-টাই যায়)
///   {"type":"brain_pause","id":"..."} / {"type":"brain_resume","id":"..."}
///   {"type":"brain_redirect","id":"...","goal":"..."}
/// Help/usage আলাদা type না: সাধারণ command "help" / "usage" যায়,
/// জবাবের result-এ "commands":[...] / "commandsToday":N,
/// "liveSessionsToday":N থাকলে phone সেটাই দেখায়।
///
/// Voice session (v2, Gemini Live on the PC — see OVERLAY-VOICE.md):
///   phone -> PC  {"type":"voice_start","id":"v1","sessionId":123,
///                 "format":"pcm_s16le","sampleRate":16000,"channels":1,
///                 "chunkMs":40}
///   PC -> phone  {"type":"voice_ready","sessionId":123}
///   PC -> phone  {"type":"voice_error","sessionId":123,"message":"..."}
///   PC -> phone  {"type":"voice_state","sessionId":123,
///                 "state":"listening"|"thinking"|"speaking"|"ended",
///                 "message":"..."}        (message optional)
///   PC -> phone  {"type":"voice_transcript","sessionId":123,
///                 "role":"user"|"assistant","text":"...","final":true}
///   PC -> phone  {"type":"voice_flush","sessionId":123}
///                 (drop queued reply audio now — barge-in)
///   phone -> PC  {"type":"voice_interrupt","sessionId":123}
///                 (user started talking over the reply)
///   phone -> PC  {"type":"voice_stop","sessionId":123}
///   Audio itself travels as BINARY WebSocket frames (16-byte header,
///   see [VoiceFrame]). Old PC/phone builds drop binary frames and
///   answer unknown JSON types with an error result, so nothing breaks:
///   the phone treats "no voice_ready in 6 s" as "PC voice not ready".
///
/// Pairing QR code-এর ভেতরে থাকে:
///   {"app":"remote-pc-agent","host":"192.168.0.130","port":8765,
///    "code":"123456","pcName":"..."}
/// অথবা একই তথ্য URI আকারে:
///   rpca://pair?host=192.168.0.130&port=8765&code=123456
library;

import 'dart:convert';
import 'dart:typed_data';
import 'dart:ui' show Color, Offset, Rect;

import 'command_catalog.dart';

export 'command_catalog.dart' show CatalogEntry, fallbackCatalog, parseCatalog;

/// PC agent-এর default port। PC side বদলালে এখানেও বদলাতে হবে।
const int defaultPcPort = 8765;

const String appVersion = '1.5.0';

/// Phone কীভাবে PC পর্যন্ত পৌঁছাবে।
enum ConnectionMode {
  /// একই Wi-Fi / local network-এ সরাসরি WebSocket। এখন এটাই চলে।
  direct,

  /// বাইরে থেকে outbound relay দিয়ে (mobile data-তেও চলবে)।
  /// PC আর phone দুইজনই relay server-এ connect করে, relay মিলিয়ে দেয়।
  relay,
}

/// একটা PC-র সঙ্গে pairing-এর তথ্য।
class PairingInfo {
  const PairingInfo({
    required this.host,
    required this.port,
    required this.code,
    this.pcName,
    this.mode = ConnectionMode.direct,
    this.relayUrl,
    this.secure = false,
    this.lanMac,
  });

  final String host;
  final int port;
  final String code;
  final String? pcName;
  final ConnectionMode mode;

  /// Relay mode-এ relay server-এর ঠিকানা
  /// (যেমন `https://remote-pc-agent-signaling.ACCOUNT.workers.dev`)।
  /// Direct mode-এ লাগে না।
  final String? relayUrl;

  /// This PC encrypts (from its QR code, or learned while connected).
  /// The app never goes back to plain messages after that.
  final bool secure;

  /// The network card to wake when the PC sleeps (Wake-on-LAN).
  final String? lanMac;

  bool get hasRelay => relayUrl != null && relayUrl!.isNotEmpty;

  /// The PC's own address on the Wi-Fi. An old relay pairing can hold
  /// the relay's address here, so only an IPv4 address counts then.
  bool get hasLan =>
      host.isNotEmpty &&
      (mode == ConnectionMode.direct ||
          RegExp(r'^\d{1,3}(\.\d{1,3}){3}$').hasMatch(host));

  Uri get webSocketUri => Uri(scheme: 'ws', host: host, port: port);

  String get addressLabel =>
      mode == ConnectionMode.relay ? (relayUrl ?? host) : '$host:$port';

  Map<String, Object?> toJson() => {
    'host': host,
    'port': port,
    'code': code,
    if (pcName != null) 'pcName': pcName,
    'mode': mode.name,
    if (relayUrl != null) 'relayUrl': relayUrl,
    if (secure) 'secure': 1,
    if (lanMac != null) 'lanMac': lanMac,
  };

  static PairingInfo? fromJson(Map<String, dynamic> json) {
    final host = json['host'];
    // Code সাধারণত লেখা (string) হয়ে আসে; সংখ্যা হয়ে এলেও ফেলে না দিয়ে
    // লেখায় বদলে নেওয়া হয়, যাতে QR-এর ছোটখাটো ফারাকে pairing আটকে না যায়।
    final rawCode = json['code'];
    final code = rawCode is String
        ? rawCode.trim()
        : (rawCode is num ? '$rawCode' : '');
    final relayUrl = json['relayUrl'] is String
        ? (json['relayUrl'] as String).trim()
        : null;
    final isRelay = json['mode'] == 'relay';
    if (code.isEmpty) return null;
    if (!isRelay && (host is! String || host.trim().isEmpty)) return null;
    if (isRelay &&
        (relayUrl == null || relayUrl.isEmpty) &&
        (host is! String || host.trim().isEmpty)) {
      return null;
    }
    final port = json['port'];
    return PairingInfo(
      host: host is String ? host.trim() : '',
      port: switch (port) {
        int p when p >= 1 && p <= 65535 => p,
        String p => int.tryParse(p.trim()) ?? defaultPcPort,
        _ => defaultPcPort,
      },
      code: code,
      pcName: json['pcName'] is String ? json['pcName'] as String : null,
      mode: isRelay ? ConnectionMode.relay : ConnectionMode.direct,
      relayUrl: (relayUrl == null || relayUrl.isEmpty) ? null : relayUrl,
      secure: json['secure'] == 1 || json['secure'] == true,
      lanMac: json['lanMac'] is String ? json['lanMac'] as String : null,
    );
  }

  PairingInfo copyWith({
    String? code,
    String? pcName,
    String? host,
    int? port,
    String? relayUrl,
    bool? secure,
    String? lanMac,
  }) => PairingInfo(
    host: host ?? this.host,
    port: port ?? this.port,
    code: code ?? this.code,
    pcName: pcName ?? this.pcName,
    mode: mode,
    relayUrl: relayUrl ?? this.relayUrl,
    secure: secure ?? this.secure,
    lanMac: lanMac ?? this.lanMac,
  );
}

/// QR code বা paste করা লেখা থেকে pairing তথ্য বের করা।
/// Remote PC Agent-এর QR না হলে null ফেরত দেয়।
PairingInfo? parsePairingPayload(String raw) {
  final text = raw.trim();
  if (text.isEmpty) return null;

  // JSON আকারে
  if (text.startsWith('{')) {
    try {
      final decoded = jsonDecode(text);
      if (decoded is Map<String, dynamic> &&
          decoded['app'] == 'remote-pc-agent') {
        return PairingInfo.fromJson(decoded);
      }
    } on FormatException {
      return null;
    }
    return null;
  }

  // URI আকারে: rpca://pair?host=...&port=...&code=...
  final uri = Uri.tryParse(text);
  if (uri != null && uri.scheme == 'rpca') {
    final host = uri.queryParameters['host']?.trim();
    final code = uri.queryParameters['code']?.trim();
    final relayUrl = uri.queryParameters['relay']?.trim();
    final isRelay =
        uri.queryParameters['mode'] == 'relay' ||
        (relayUrl != null && relayUrl.isNotEmpty);
    if (code == null || code.isEmpty) return null;
    if (!isRelay && (host == null || host.isEmpty)) return null;
    if (isRelay &&
        (relayUrl == null || relayUrl.isEmpty) &&
        (host == null || host.isEmpty)) {
      return null;
    }
    final port = int.tryParse(uri.queryParameters['port'] ?? '');
    final pcName = uri.queryParameters['pcName']?.trim();
    return PairingInfo(
      host: host ?? '',
      port: (port != null && port >= 1 && port <= 65535) ? port : defaultPcPort,
      code: code,
      pcName: (pcName == null || pcName.isEmpty) ? null : pcName,
      mode: isRelay ? ConnectionMode.relay : ConnectionMode.direct,
      relayUrl: (relayUrl == null || relayUrl.isEmpty) ? null : relayUrl,
    );
  }

  return null;
}

/// Pairing code as the PC checks it: the PC screen shows it grouped
/// with dashes (ABCD-EFGH-...), but the stored code has no dashes
/// and is all capitals. Typing it exactly as shown must work.
String normalizePairingCode(String raw) =>
    raw.replaceAll(RegExp(r'[\s-]'), '').toUpperCase();

/// নিজে বসানো IP address / host নামের ফরম্যাট ঠিক আছে কিনা।
///
/// সংখ্যা আর ডট দিয়ে লেখা হলে সেটা ঠিকঠাক IPv4 হতে হবে
/// (যেমন 192.168.0.130)। PC-র নাম (যেমন DESKTOP-ABC বা pc.local)
/// লিখলেও চলবে। ফাঁকা জায়গা, `http://`, `:port` এসব থাকলে ভুল ধরা হয়,
/// কারণ ওগুলো বসালে connection এমনিতেই হবে না — আগেভাগে বলে দেওয়াই ভালো।
bool isPlausibleHost(String raw) {
  final host = raw.trim();
  if (host.isEmpty) return false;
  if (host.contains(RegExp(r'[\s/:@\\]'))) return false;

  if (RegExp(r'^[0-9.]+$').hasMatch(host)) {
    final parts = host.split('.');
    if (parts.length != 4) return false;
    for (final part in parts) {
      if (part.isEmpty || part.length > 3) return false;
      final value = int.tryParse(part);
      if (value == null || value > 255) return false;
    }
    return true;
  }

  // Host নাম: অক্ষর, সংখ্যা, মাঝে hyphen আর ডট।
  return RegExp(
    r'^[A-Za-z0-9]([A-Za-z0-9-]*[A-Za-z0-9])?'
    r'(\.[A-Za-z0-9]([A-Za-z0-9-]*[A-Za-z0-9])?)*$',
  ).hasMatch(host);
}

/// PC এখন কী অবস্থায় আছে।
enum PcState { unknown, awake, sleeping, locked }

PcState pcStateFromName(Object? name) => switch (name) {
  'awake' => PcState.awake,
  'sleeping' => PcState.sleeping,
  'locked' => PcState.locked,
  _ => PcState.unknown,
};

/// PC থেকে আসা খবর। Connection layer এগুলো stream আকারে দেয়।
sealed class PcEvent {
  const PcEvent();
}

/// Socket খুলেছে, hello পাঠানো হয়েছে। PC-র জবাবের অপেক্ষা।
class TransportUp extends PcEvent {
  const TransportUp();
}

/// Socket বন্ধ হয়ে গেছে বা ভেঙে গেছে।
class TransportDown extends PcEvent {
  const TransportDown(this.reason);

  final String? reason;
}

/// PC pairing মেনে নিয়েছে, এখন সত্যিকারের connected।
class HelloAck extends PcEvent {
  const HelloAck({
    this.pcName,
    required this.state,
    this.settings,
    this.acks = false,
    this.secure = false,
    this.exchangesKeys = false,
    this.lanHost,
    this.lanPort,
    this.relayUrl,
    this.lanMac,
    this.words = false,
  });

  final String? pcName;
  final PcState state;

  /// PC connect-এর সময় নিজের setting পাঠালে।
  final PcSettings? settings;

  /// The PC confirms commands and never runs the same id twice.
  final bool acks;

  /// The PC can answer in the language of the phone.
  final bool words;

  /// The PC can encrypt (see connection/secure_link.dart).
  final bool secure;

  /// The PC makes new keys for every connection.
  final bool exchangesKeys;

  /// Where this PC can be reached now, to remember for next time.
  final String? lanHost;
  final int? lanPort;
  final String? relayUrl;
  final String? lanMac;
}

/// The PC has a new pairing code and this phone may keep using it.
class CodeChanged extends PcEvent {
  const CodeChanged(this.code);

  final String code;
}

/// The PC has this command: "received", "running" or "finished".
class AckReceived extends PcEvent {
  const AckReceived({required this.id, required this.state});

  final String id;
  final String state;
}

/// The relay says whether the PC is there.
class PcPresence extends PcEvent {
  const PcPresence({required this.online});

  final bool online;
}

/// The relay keeps the command until the PC is back.
class CommandKept extends PcEvent {
  const CommandKept();
}

/// Pairing code মেলেনি।
class AuthError extends PcEvent {
  const AuthError(this.message);

  final String? message;
}

/// PC-র অবস্থা বদলেছে (awake / sleeping / locked)।
class StatusChanged extends PcEvent {
  const StatusChanged({required this.state, this.pcName, this.settings});

  final PcState state;
  final String? pcName;
  final PcSettings? settings;
}

/// PC screen-এর একটা ছবি (frame) এসেছে।
class FrameReceived extends PcEvent {
  const FrameReceived({
    required this.bytes,
    required this.width,
    required this.height,
    this.masked = false,
    this.maskReason,
    this.live = false,
  });

  /// Empty when the screen is hidden and there is no picture.
  final Uint8List bytes;
  final int width;
  final int height;

  /// Part of the live view, not a single screenshot.
  final bool live;

  /// গোপন screen (bank/password) ঢাকা থাকলে true; ছবিটাতেই লেখা থাকে।
  final bool masked;
  final String? maskReason;
}

/// কোনো command বা action-এর জবাব।
///
/// Command বুঝতে না পারলে PC [suggestions]-এ কাছাকাছি command-এর
/// তালিকা পাঠাতে পারে; phone সেগুলো tap করার মতো button করে দেখায়।
/// তালিকা না পাঠালে খালি থাকে, তখন শুধু [message]-টাই দেখায়।
class ResultReceived extends PcEvent {
  const ResultReceived({
    this.id,
    required this.ok,
    this.message,
    this.suggestions = const [],
    this.needsConfirmation = false,
    this.masked = false,
    this.maskReason,
    this.error,
    this.commands = const [],
    this.usage,
    this.settings,
    this.annotation,
  });

  final String? id;
  final bool ok;
  final String? message;
  final List<String> suggestions;

  /// Screen-এ জিনিস খুঁজে পাওয়া গেছে, click-এর আগে হ্যাঁ/না লাগবে
  /// (vision click)। Command tab হ্যাঁ/না button দেখায়; জবাব যায়
  /// সাধারণ command লেখা "হ্যাঁ" / "না" হয়ে।
  final bool needsConfirmation;

  /// Screenshot-এ গোপন অংশ ঢাকা ছিল কিনা।
  final bool masked;
  final String? maskReason;

  /// ব্যর্থ হলে PC-র error code (যেমন "unknown_type": পুরনো PC
  /// নতুন message চেনে না)।
  final String? error;

  /// Help command-এর জবাবে PC-র পুরো command তালিকা, পাঠালে।
  final List<CatalogEntry> commands;

  /// Usage command-এর জবাবে আজকের হিসাব, পাঠালে।
  final UsageToday? usage;

  /// Setting-এর জবাবে PC-র এখনকার setting, পাঠালে।
  final PcSettings? settings;

  /// Result-এর সঙ্গেই "show me where" দাগ এলে।
  final AnnotationReceived? annotation;
}

/// PC থেকে একমুখী খবর (যেমন কোনো routine নিজে থেকে বন্ধ হয়ে গেছে)।
/// জবাব দেওয়ার কিছু নেই, log-এ দেখানো হয়।
class NoticeReceived extends PcEvent {
  const NoticeReceived({this.message, this.kind, this.title});

  final String? message;

  /// PC পাঠালে খবরের ধরন ("timer", "reminder", "routine", ...)।
  final String? kind;
  final String? title;

  /// Timer/reminder শেষ হওয়ার খবর কিনা। PC kind না পাঠালে
  /// message-এর আকার দেখে বোঝা হয় ("Reminder: ..." /
  /// "Timer finished (...)")।
  bool get isTimer {
    final k = kind?.toLowerCase();
    if (k == 'timer' || k == 'reminder') return true;
    final m = message?.trim() ?? '';
    return m.startsWith('Reminder:') || m.startsWith('Timer finished');
  }
}

/// PC কোনো কাজের আগে phone-এ permission চাইছে।
/// জবাব যাবে {"type":"confirm_result","id":...,"approved":...} হয়ে।
class ConfirmRequested extends PcEvent {
  const ConfirmRequested({this.id, this.message, this.yes});

  final String? id;
  final String? message;

  /// What the button that allows it says ("Shut down").
  final String? yes;
}

/// A question is over: answered here, answered at the PC, or out of
/// time. {"type":"question_closed","id":"..."}
class QuestionClosed extends PcEvent {
  const QuestionClosed(this.id);

  final String id;
}

/// The AI on the PC began or ended a job.
class BrainRunning extends PcEvent {
  const BrainRunning(this.on);

  final bool on;
}

/// One shape SayDesk drew on the PC's screen. Places are 0..1.
class DrawMark {
  const DrawMark({
    required this.shape,
    required this.box,
    this.text = '',
    this.from,
    this.to,
    this.lines = const [],
  });

  /// "circle", "box", "arrow", "underline", "text" or "sketch".
  final String shape;
  final Rect box;
  final String text;
  final Offset? from;
  final Offset? to;

  /// The pen lines of a "sketch".
  final List<SketchLine> lines;

  static List<SketchLine> _lines(Object? raw) => [
    if (raw is List)
      for (final one in raw.take(1200))
        if (one is Map && one['points'] is List)
          SketchLine(
            color: _color(one['color']),
            points: [
              for (final point in (one['points'] as List).take(4000))
                ?_place(point),
            ],
          ),
  ];

  static Color? _color(Object? raw) {
    if (raw is! String || !raw.startsWith('#') || raw.length != 7) return null;
    final rgb = int.tryParse(raw.substring(1), radix: 16);
    return rgb == null ? null : Color(0xFF000000 | rgb);
  }

  static double? _part(Object? value) => value is num && value.isFinite
      ? (value / 1000).clamp(0.0, 1.0).toDouble()
      : null;

  static Offset? _place(Object? value) {
    if (value is! List || value.length != 2) return null;
    final (x, y) = (_part(value[0]), _part(value[1]));
    return x == null || y == null ? null : Offset(x, y);
  }

  static List<DrawMark> list(Object? raw) => [
    if (raw is List)
      for (final one in raw.take(24))
        if (one is Map && _part(one['x']) != null && _part(one['y']) != null)
          DrawMark(
            shape: one['shape'] is String ? one['shape'] as String : 'box',
            box: Rect.fromLTWH(
              _part(one['x'])!,
              _part(one['y'])!,
              _part(one['w']) ?? 0,
              _part(one['h']) ?? 0,
            ),
            text: one['text'] is String ? one['text'] as String : '',
            from: _place(one['from']),
            to: _place(one['to']),
            lines: _lines(one['lines']),
          ),
  ];
}

/// One pen line of a picture. No colour = SayDesk's own.
class SketchLine {
  const SketchLine({required this.points, this.color});

  final List<Offset> points;
  final Color? color;
}

/// What is drawn on the PC's screen now. Empty = wiped.
class DrawingReceived extends PcEvent {
  const DrawingReceived(this.marks);

  final List<DrawMark> marks;
}

/// A longer job is over, with the last picture of the screen.
class TaskDone extends PcEvent {
  const TaskDone({
    required this.ok,
    required this.message,
    required this.goal,
    this.picture,
  });

  final bool ok;
  final String message;
  final String goal;
  final Uint8List? picture;
}

/// Something was copied on the PC.
class ClipboardReceived extends PcEvent {
  const ClipboardReceived(this.text);

  final String text;
}

/// News about a file on its way (state/file_transfers.dart).
class FileNews extends PcEvent {
  const FileNews({
    required this.kind,
    required this.id,
    this.offset = 0,
    this.size = 0,
    this.name = '',
    this.message = '',
  });

  /// "file_next", "file_saved", "file_failed" or "file_offer".
  final String kind;
  final int id;
  final int offset;
  final int size;
  final String name;
  final String message;
}

/// PC একটা routine চালু করার প্রস্তাব দিচ্ছে।
/// জবাব যাবে {"type":"routine_result","id":...,"approved":...} হয়ে।
class RoutineProposal extends PcEvent {
  const RoutineProposal({this.id, this.message});

  final String? id;
  final String? message;
}

/// Brain loop এখন কী করছে, এক লাইনে (plain English)। নতুন লাইন
/// এলে আগেরটা বদলে যায়, log-এ জমে না। "Brain: ..." লাইনটা কোন
/// brain কাজ করছে সেটা বলে।
class BrainProgress extends PcEvent {
  const BrainProgress({
    required this.message,
    this.step,
    this.maxSteps,
    this.duration,
  });

  final String message;

  /// PC পাঠালে step নম্বর (1 থেকে) আর মোট step।
  final int? step;
  final int? maxSteps;

  /// PC পাঠালে এই step-এ কতক্ষণ লাগল। না পাঠালে phone নিজে
  /// আগের লাইন থেকে সময় মেপে দেখায়।
  final Duration? duration;
}

/// Brain কাজ থেমে আছে (আপনি থামিয়েছেন, বা PC-তে mouse/keyboard
/// ধরেছেন)। Resume চাপলে {"type":"brain_resume"} যায়।
class BrainPaused extends PcEvent {
  const BrainPaused({this.reason});
  final String? reason;
}

/// থেমে থাকা কাজ আবার চলছে।
class BrainResumed extends PcEvent {
  const BrainResumed();
}

/// চলমান কাজের লক্ষ্য বদলে গেছে।
class BrainRedirected extends PcEvent {
  const BrainRedirected({required this.goal});
  final String goal;
}

/// "Show me where" দাগ: PC screen-এর কোন জায়গাটা দেখানো হচ্ছে।
/// [x]/[y] হলো screen-এর 0..1 অংশ, live ছবির উপর বসানোর জন্য।
class AnnotationReceived extends PcEvent {
  const AnnotationReceived({
    required this.x,
    required this.y,
    required this.label,
    this.px,
    this.py,
    this.radiusPx,
    this.monitor,
  });

  final double x;
  final double y;
  final String label;
  final int? px;
  final int? py;
  final int? radiusPx;
  final String? monitor;
}

/// আজ PC কতটা ব্যবহার হয়েছে (usage_status command-এর জবাব)।
class UsageToday {
  const UsageToday({
    this.date,
    required this.commandsToday,
    required this.liveSessionsToday,
  });

  final String? date;
  final int commandsToday;
  final int liveSessionsToday;

  static UsageToday? fromJson(Object? raw) {
    if (raw is! Map) return null;
    int? count(Object? v) => switch (v) {
      int n => n,
      num n => n.toInt(),
      String s => int.tryParse(s.trim()),
      _ => null,
    };
    final commands = count(
      raw['commandsToday'] ?? raw['commands_today'] ?? raw['commands'],
    );
    final sessions = count(
      raw['liveSessionsToday'] ??
          raw['live_sessions_today'] ??
          raw['liveSessions'] ??
          raw['sessions'],
    );
    if (commands == null && sessions == null) return null;
    return UsageToday(
      date: raw['date'] is String ? raw['date'] as String : null,
      commandsToday: commands ?? 0,
      liveSessionsToday: sessions ?? 0,
    );
  }

  /// PC data না পাঠালে message থেকেই পড়া:
  /// "Today: 12 commands, 3 live sessions."
  static UsageToday? fromMessage(String? message) {
    if (message == null) return null;
    final match = RegExp(
      r'(\d+)\s*commands?,\s*(\d+)\s*live sessions?',
      caseSensitive: false,
    ).firstMatch(message);
    if (match == null) return null;
    return UsageToday(
      commandsToday: int.parse(match.group(1)!),
      liveSessionsToday: int.parse(match.group(2)!),
    );
  }
}

/// PC কতটা জিজ্ঞেস করে কাজ করবে।
enum AutonomyLevel {
  askWhenRisky('ask_when_risky'),
  askEveryAction('ask_every_action'),
  askNeverExceptDestructive('ask_never_except_destructive');

  const AutonomyLevel(this.wireName);
  final String wireName;

  static AutonomyLevel? parse(Object? raw) {
    if (raw is! String) return null;
    return switch (raw.trim().toLowerCase()) {
      'ask_when_risky' ||
      'ask_risky_only' ||
      'risky' ||
      'normal' ||
      'default' => AutonomyLevel.askWhenRisky,
      'ask_every_action' ||
      'every_action' ||
      'every' ||
      'always' => AutonomyLevel.askEveryAction,
      'ask_never_except_destructive' ||
      'never' ||
      'destructive' => AutonomyLevel.askNeverExceptDestructive,
      _ => null,
    };
  }
}

/// PC-র setting যা phone থেকেও বদলানো যায়। সব field optional:
/// PC যেটা পাঠায়নি সেটা null থাকে, phone নিজের save করা মান রাখে।
class PcSettings {
  const PcSettings({
    this.privateMode,
    this.autonomy,
    this.voiceReply,
    this.customInstructions,
    this.annotateOnly,
    this.pauseOnUserInput,
    this.clipboardSync,
    this.workSpeed,
  });

  final bool? privateMode;
  final AutonomyLevel? autonomy;
  final bool? voiceReply;
  final String? customInstructions;
  final bool? annotateOnly;
  final bool? pauseOnUserInput;

  /// Text copied on one side can be pasted on the other.
  final bool? clipboardSync;

  /// "careful", "normal" or "fast".
  final String? workSpeed;

  bool get isEmpty =>
      privateMode == null &&
      autonomy == null &&
      voiceReply == null &&
      customInstructions == null &&
      annotateOnly == null &&
      pauseOnUserInput == null &&
      clipboardSync == null &&
      workSpeed == null;

  PcSettings merge(PcSettings other) => PcSettings(
    privateMode: other.privateMode ?? privateMode,
    autonomy: other.autonomy ?? autonomy,
    voiceReply: other.voiceReply ?? voiceReply,
    customInstructions: other.customInstructions ?? customInstructions,
    annotateOnly: other.annotateOnly ?? annotateOnly,
    pauseOnUserInput: other.pauseOnUserInput ?? pauseOnUserInput,
    clipboardSync: other.clipboardSync ?? clipboardSync,
    workSpeed: other.workSpeed ?? workSpeed,
  );

  static PcSettings? fromJson(Object? raw) {
    if (raw is! Map) return null;
    bool? flag(Object? v) => v is bool ? v : null;
    final settings = PcSettings(
      privateMode: flag(raw['privateMode'] ?? raw['private_mode']),
      autonomy: AutonomyLevel.parse(raw['autonomy'] ?? raw['autonomyLevel']),
      voiceReply: flag(
        raw['voiceReply'] ?? raw['speakReplies'] ?? raw['voice_reply'],
      ),
      customInstructions: raw['customInstructions'] is String
          ? raw['customInstructions'] as String
          : null,
      annotateOnly: flag(raw['annotateOnly'] ?? raw['annotate_only']),
      pauseOnUserInput: flag(
        raw['pauseOnUserInput'] ?? raw['pause_on_user_input'],
      ),
      clipboardSync: flag(raw['clipboardSync']),
      workSpeed: const {'careful', 'normal', 'fast'}.contains(raw['workSpeed'])
          ? raw['workSpeed'] as String
          : null,
    );
    return settings.isEmpty ? null : settings;
  }

  /// Phone-এ save রাখার জন্য।
  Map<String, Object?> toJson() => {
    if (privateMode != null) 'privateMode': privateMode,
    if (autonomy != null) 'autonomy': autonomy!.wireName,
    if (voiceReply != null) 'voiceReply': voiceReply,
    if (customInstructions != null) 'customInstructions': customInstructions,
    if (annotateOnly != null) 'annotateOnly': annotateOnly,
    if (pauseOnUserInput != null) 'pauseOnUserInput': pauseOnUserInput,
    if (clipboardSync != null) 'clipboardSync': clipboardSync,
    if (workSpeed != null) 'workSpeed': workSpeed,
  };
}

/// PC নিজের setting পাঠিয়েছে।
class SettingsReceived extends PcEvent {
  const SettingsReceived({required this.settings});
  final PcSettings settings;
}

/// Brain একটা প্রশ্ন করছে (সত্যিই দুই রকম মানে হতে পারে এমন কাজে)।
/// জবাব যাবে {"type":"brain_answer","id":...,"answer":...} হয়ে।
class BrainQuestion extends PcEvent {
  const BrainQuestion({this.id, required this.question});

  final String? id;
  final String question;
}

/// Ping-এর জবাব, connection বেঁচে আছে।
class PongReceived extends PcEvent {
  const PongReceived();
}

/// PC voice session শুরু করতে রাজি (Gemini Live session on the PC).
class VoiceReady extends PcEvent {
  const VoiceReady({this.sessionId});
  final int? sessionId;
}

/// PC voice session শুরু করতে পারেনি / মাঝপথে ভেঙেছে।
class VoiceError extends PcEvent {
  const VoiceError({this.sessionId, this.message});
  final int? sessionId;
  final String? message;
}

/// Voice session-এর অবস্থা: listening / thinking / speaking / ended।
class VoiceStateChanged extends PcEvent {
  const VoiceStateChanged({this.sessionId, required this.state, this.message});
  final int? sessionId;
  final String state;
  final String? message;
}

/// কথার লেখা রূপ (user বা assistant), panel/log-এ দেখানোর জন্য।
class VoiceTranscript extends PcEvent {
  const VoiceTranscript({
    this.sessionId,
    required this.role,
    required this.text,
    this.isFinal = true,
  });
  final int? sessionId;
  final String role;
  final String text;
  final bool isFinal;
}

/// PC বলছে: জমে থাকা reply audio এখনই ফেলে দাও (barge-in)।
class VoiceFlush extends PcEvent {
  const VoiceFlush({this.sessionId});
  final int? sessionId;
}

/// PC থেকে binary audio frame এসেছে (reply, 24 kHz PCM)।
/// Header সহ পুরো frame; [decodeVoiceFrame] দিয়ে ভাঙা হয়।
/// The PC starts to send its screen as video ([VideoFrame]).
class VideoStarted extends PcEvent {
  const VideoStarted({required this.width, required this.height});

  final int width;
  final int height;
}

class VoiceAudioReceived extends PcEvent {
  const VoiceAudioReceived(this.frame);
  final Uint8List frame;
}

/// PC থেকে আসা একটা JSON message-কে [PcEvent]-এ বদলানো।
/// চেনা না গেলে null (app ভেঙে পড়বে না, শুধু ওই message বাদ যাবে)।
PcEvent? decodePcMessage(String raw) {
  final Object? decoded;
  try {
    decoded = jsonDecode(raw);
  } on FormatException {
    return null;
  }
  if (decoded is! Map<String, dynamic>) return null;

  switch (decoded['type']) {
    case 'hello_ack':
      return HelloAck(
        pcName: decoded['pcName'] is String
            ? decoded['pcName'] as String
            : null,
        state: pcStateFromName(decoded['state']),
        settings: PcSettings.fromJson(decoded['settings']),
        acks: decoded['acks'] == true,
        secure: decoded['secure'] == 1,
        exchangesKeys: decoded['kx'] == 1,
        words: decoded['words'] == 1,
        lanHost: decoded['lanHost'] is String
            ? decoded['lanHost'] as String
            : null,
        lanPort: _intOrNull(decoded['lanPort']),
        relayUrl: decoded['relayUrl'] is String
            ? decoded['relayUrl'] as String
            : null,
        lanMac: decoded['lanMac'] is String
            ? decoded['lanMac'] as String
            : null,
      );
    case 'new_code':
      final code = decoded['code'];
      return code is String && code.length >= 16 ? CodeChanged(code) : null;
    case 'ack':
      final id = _idText(decoded['id']);
      if (id == null) return null;
      return AckReceived(
        id: id,
        state: decoded['state'] is String
            ? decoded['state'] as String
            : 'received',
      );
    case 'auth_error':
      return AuthError(
        decoded['message'] is String ? decoded['message'] as String : null,
      );
    case 'status':
      return StatusChanged(
        state: pcStateFromName(decoded['state']),
        pcName: decoded['pcName'] is String
            ? decoded['pcName'] as String
            : null,
        settings: PcSettings.fromJson(decoded['settings']),
      );
    case 'video':
      final width = decoded['width'];
      final height = decoded['height'];
      if (decoded['codec'] != 'h264' || width is! int || height is! int) {
        return null;
      }
      return VideoStarted(width: width, height: height);
    case 'frame':
      final data = decoded['data'];
      // A hidden screen may come without any picture.
      if (data is! String || (data.isEmpty && decoded['masked'] != true)) {
        return null;
      }
      try {
        return FrameReceived(
          bytes: base64Decode(data),
          width: decoded['width'] is int ? decoded['width'] as int : 0,
          height: decoded['height'] is int ? decoded['height'] as int : 0,
          masked: decoded['masked'] == true,
          live: decoded['fps'] is int,
          maskReason: decoded['maskReason'] is String
              ? decoded['maskReason'] as String
              : null,
        );
      } on FormatException {
        return null;
      }
    case 'result':
      // Handler data may arrive flattened into the result or nested
      // under "data" (help catalog, usage counters, settings).
      final Map<dynamic, dynamic>? data = decoded['data'] is Map
          ? decoded['data'] as Map
          : null;
      final result = decoded;
      Object? pick(String key) {
        if (result[key] != null) return result[key];
        final nested = data;
        return nested == null ? null : nested[key];
      }
      final message = decoded['message'] is String
          ? decoded['message'] as String
          : null;
      return ResultReceived(
        id: _idText(decoded['id']),
        ok: decoded['ok'] == true,
        message: message,
        suggestions: _suggestions(pick('suggestions')),
        needsConfirmation: pick('needsConfirmation') == true,
        masked: pick('masked') == true,
        maskReason: pick('maskReason') is String
            ? pick('maskReason') as String
            : null,
        error: decoded['error'] is String ? decoded['error'] as String : null,
        commands: parseCatalog(pick('commands')),
        usage:
            UsageToday.fromJson(pick('usage')) ??
            UsageToday.fromJson(data) ??
            UsageToday.fromJson(decoded) ??
            UsageToday.fromMessage(message),
        settings: PcSettings.fromJson(pick('settings')),
        annotation: _annotation(pick('annotation')),
      );
    case 'notice':
      return NoticeReceived(
        message: decoded['message'] is String
            ? decoded['message'] as String
            : null,
        kind: decoded['kind'] is String
            ? decoded['kind'] as String
            : (decoded['category'] is String
                  ? decoded['category'] as String
                  : null),
        title: decoded['title'] is String ? decoded['title'] as String : null,
      );
    case 'annotation':
      return _annotation(decoded);
    case 'brain_paused':
      return BrainPaused(
        reason: (decoded['reason'] ?? decoded['message']) is String
            ? (decoded['reason'] ?? decoded['message']) as String
            : null,
      );
    case 'brain_resumed':
      return const BrainResumed();
    case 'brain_redirected':
      final goal = (decoded['goal'] ?? decoded['message']);
      if (goal is! String || goal.trim().isEmpty) return null;
      return BrainRedirected(goal: goal.trim());
    case 'settings':
    case 'settings_ack':
    case 'settings_state':
      final settings =
          PcSettings.fromJson(decoded['settings']) ??
          PcSettings.fromJson(decoded);
      return settings == null ? null : SettingsReceived(settings: settings);
    case 'catalog':
      // A PC that sends the catalog as its own message instead of
      // inside the help result.
      final commands = parseCatalog(decoded['commands']);
      return commands.isEmpty
          ? null
          : ResultReceived(ok: true, commands: commands);
    case 'usage':
      final usage = UsageToday.fromJson(decoded);
      return usage == null ? null : ResultReceived(ok: true, usage: usage);
    case 'confirm':
      return ConfirmRequested(
        id: _idText(decoded['id']),
        message: decoded['message'] is String
            ? decoded['message'] as String
            : null,
        yes: decoded['yes'] is String ? decoded['yes'] as String : null,
      );
    case 'brain_started':
      return const BrainRunning(true);
    case 'brain_finished':
      return const BrainRunning(false);
    case 'drawing':
      return DrawingReceived(DrawMark.list(decoded['marks']));
    case 'task_done':
      return TaskDone(
        ok: decoded['ok'] == true,
        message: decoded['message'] is String
            ? decoded['message'] as String
            : '',
        goal: decoded['goal'] is String ? decoded['goal'] as String : '',
        picture: _bytesOrNull(decoded['image']),
      );
    case 'clipboard':
      final text = decoded['text'];
      return text is String && text.isNotEmpty ? ClipboardReceived(text) : null;
    case 'file_next':
    case 'file_saved':
    case 'file_failed':
    case 'file_offer':
      final id = _intOrNull(decoded['id']);
      return id == null
          ? null
          : FileNews(
              kind: decoded['type'] as String,
              id: id,
              offset: _intOrNull(decoded['offset']) ?? 0,
              size: _intOrNull(decoded['size']) ?? 0,
              name: decoded['name'] is String ? decoded['name'] as String : '',
              message: decoded['message'] is String
                  ? decoded['message'] as String
                  : '',
            );
    case 'question_closed':
      final closedId = _idText(decoded['id']);
      return closedId == null ? null : QuestionClosed(closedId);
    case 'routine_proposal':
      return RoutineProposal(
        id: _idText(decoded['id']),
        message: decoded['message'] is String
            ? decoded['message'] as String
            : null,
      );
    case 'brain_progress':
      final message = decoded['message'];
      if (message is! String || message.trim().isEmpty) return null;
      return BrainProgress(
        message: message.trim(),
        step: _intOrNull(decoded['step']),
        maxSteps: _intOrNull(decoded['maxSteps'] ?? decoded['totalSteps']),
        duration: _durationOrNull(decoded),
      );
    case 'brain_question':
      // PC question আর message দুটোতেই একই লেখা পাঠায়; যেটা
      // থাকবে সেটাই নেওয়া হয়, যাতে পুরনো/নতুন দুই PC-ই চলে।
      final question = decoded['question'] is String
          ? decoded['question'] as String
          : (decoded['message'] is String
                ? decoded['message'] as String
                : null);
      if (question == null || question.trim().isEmpty) return null;
      return BrainQuestion(
        id: _idText(decoded['id']),
        question: question.trim(),
      );
    case 'pong':
      return const PongReceived();
    case 'voice_ready':
      return VoiceReady(sessionId: _sessionId(decoded['sessionId']));
    case 'voice_error':
      return VoiceError(
        sessionId: _sessionId(decoded['sessionId']),
        message: decoded['message'] is String
            ? decoded['message'] as String
            : null,
      );
    case 'voice_state':
      return VoiceStateChanged(
        sessionId: _sessionId(decoded['sessionId']),
        state: decoded['state'] is String
            ? decoded['state'] as String
            : 'listening',
        message: decoded['message'] is String
            ? decoded['message'] as String
            : null,
      );
    case 'voice_transcript':
      final text = decoded['text'];
      if (text is! String || text.isEmpty) return null;
      return VoiceTranscript(
        sessionId: _sessionId(decoded['sessionId']),
        role: decoded['role'] == 'assistant' ? 'assistant' : 'user',
        text: text,
        isFinal: decoded['final'] != false,
      );
    case 'voice_flush':
      return VoiceFlush(sessionId: _sessionId(decoded['sessionId']));
    default:
      return null;
  }
}

Uint8List? _bytesOrNull(Object? raw) {
  if (raw is! String || raw.isEmpty) return null;
  try {
    return base64Decode(raw);
  } on FormatException {
    return null;
  }
}

int? _intOrNull(Object? raw) => switch (raw) {
  int n => n,
  num n => n.toInt(),
  String s => int.tryParse(s.trim()),
  _ => null,
};

Duration? _durationOrNull(Map<String, dynamic> decoded) {
  final ms = _intOrNull(decoded['durationMs'] ?? decoded['elapsedMs']);
  if (ms != null && ms >= 0) return Duration(milliseconds: ms);
  final seconds = decoded['durationSeconds'] ?? decoded['elapsedSeconds'];
  if (seconds is num && seconds >= 0) {
    return Duration(milliseconds: (seconds * 1000).round());
  }
  return null;
}

/// Annotation ভাঙা। PC x/y পাঠায় 0..1000 grid-এ; 0..1 হয়ে এলেও
/// (দুটোই 1-এর মধ্যে) সেটাই ধরা হয়। জায়গা না থাকলে null।
AnnotationReceived? _annotation(Object? raw) {
  if (raw is! Map) return null;
  double? coord(Object? v) => switch (v) {
    num n => n.toDouble(),
    String s => double.tryParse(s.trim()),
    _ => null,
  };
  var x = coord(raw['x']);
  var y = coord(raw['y']);
  if (x == null || y == null) return null;
  if (x > 1 || y > 1) {
    x = x / 1000;
    y = y / 1000;
  }
  final label = raw['label'] ?? raw['target'] ?? raw['message'];
  return AnnotationReceived(
    x: x.clamp(0.0, 1.0),
    y: y.clamp(0.0, 1.0),
    label: label is String ? label.trim() : '',
    px: _intOrNull(raw['px']),
    py: _intOrNull(raw['py']),
    radiusPx: _intOrNull(raw['radiusPx'] ?? raw['radius_px']),
    monitor: raw['monitor'] is String ? raw['monitor'] as String : null,
  );
}

/// id সাধারণত লেখা হয়ে আসে; সংখ্যা হয়ে এলেও লেখায় বদলে রাখা হয়,
/// যাতে জবাব পাঠানোর সময় হুবহু একই id ফেরত যায়।
String? _idText(Object? id) => switch (id) {
  String s when s.isNotEmpty => s,
  num n => '$n',
  _ => null,
};

/// Result-এর suggestions তালিকা পরিষ্কার করে নেওয়া।
///
/// আসল আকার হলো লেখার তালিকা: ["Chrome খোলো", ...]। তবু PC side
/// কখনো {"text": "..."} / {"command": "..."} আকারে পাঠালেও যেন
/// button দেখায়, সেজন্য ওই আকারগুলোও মেনে নেওয়া হয়। ফাঁকা বা
/// অচেনা জিনিস বাদ যায়, সর্বোচ্চ 6টা রাখা হয়।
List<String> _suggestions(Object? raw) {
  if (raw is! List) return const [];
  final result = <String>[];
  for (final item in raw) {
    final String? text = switch (item) {
      String s => s,
      Map m => switch (m['text'] ?? m['command'] ?? m['label']) {
        String s => s,
        _ => null,
      },
      _ => null,
    };
    final trimmed = text?.trim() ?? '';
    if (trimmed.isNotEmpty && !result.contains(trimmed)) {
      result.add(trimmed);
    }
    if (result.length >= 6) break;
  }
  return result;
}

/// Phone থেকে PC-তে পাঠানোর message বানানো।
abstract final class PhoneMessages {
  static Map<String, Object?> hello(String pairingCode) => {
    'type': 'hello',
    'app': 'remote-pc-agent',
    'role': 'phone',
    'version': appVersion,
    'pairingCode': pairingCode,
  };

  static Map<String, Object?> language(String code) => {
    'type': 'language',
    'lang': code,
  };

  static Map<String, Object?> command(String id, String text) => {
    'type': 'command',
    'id': id,
    'text': text,
  };

  /// action: screenshot, sleep, lock, volume_up, volume_down,
  /// volume_mute, stop
  static Map<String, Object?> action(
    String id,
    String action, {
    bool confirmed = false,
  }) => {
    'type': 'action',
    'id': id,
    'action': action,
    // Lock/sleep quick buttons already asked on this phone; the PC
    // must not ask a second time.
    if (confirmed) 'confirmed': true,
  };

  /// x, y হলো PC screen-এর 0..1 অংশ (বাম-উপর কোণা 0,0)।
  static Map<String, Object?> click(
    String id, {
    required double x,
    required double y,
    required String button,
  }) => {
    'type': 'action',
    'id': id,
    'action': 'click',
    'x': x.clamp(0.0, 1.0),
    'y': y.clamp(0.0, 1.0),
    'button': button,
  };

  static Map<String, Object?> stream({
    required bool enabled,
    required int fps,
    int? width,
    bool video = false,
  }) => {
    'type': 'stream',
    'enabled': enabled,
    'fps': fps,
    'width': ?width,
    // Older PCs do not know this and send pictures.
    if (video) 'video': 'h264',
  };

  static Map<String, Object?> ping(String id) => {'type': 'ping', 'id': id};

  /// PC এখন awake / locked / sleeping কিনা আবার জানতে চাওয়া।
  /// Banner যেন পুরনো অবস্থা দেখিয়ে না রাখে, সেজন্য reconnect-এর পর,
  /// app আবার সামনে এলে, আর মাঝে মাঝে এটা পাঠানো হয়।
  static Map<String, Object?> statusRequest(String id) => {
    'type': 'status_request',
    'id': id,
  };

  /// PC-র permission চাওয়ার (confirm) জবাব।
  /// {"type":"file_put"|"file_get"|"file_got"|"file_cancel","id":7,...}
  static Map<String, Object?> file(
    String kind,
    int id, {
    int? offset,
    String? key,
    String? name,
    int? size,
  }) => {
    'type': kind,
    'id': id,
    'offset': ?offset,
    'key': ?key,
    'name': ?name,
    'size': ?size,
  };

  static Map<String, Object?> clipboard(String text) => {
    'type': 'clipboard',
    'text': text,
  };

  static Map<String, Object?> confirmResult(String? id, bool approved) => {
    'type': 'confirm_result',
    'id': id,
    'approved': approved,
  };

  /// PC-র routine প্রস্তাবের জবাব।
  static Map<String, Object?> routineResult(String? id, bool approved) => {
    'type': 'routine_result',
    'id': id,
    'approved': approved,
  };

  /// Brain-এর প্রশ্নের জবাব। Answer ফাঁকা পাঠালে PC বুঝে নেয়
  /// জবাব মেলেনি, কাজটা থামিয়ে দেয় (আন্দাজে এগোয় না)।
  static Map<String, Object?> brainAnswer(String? id, String answer) => {
    'type': 'brain_answer',
    'id': id,
    'answer': answer,
  };

  /// PC-র এখনকার setting জানতে চাওয়া। পুরনো PC চিনবে না, error
  /// result আসবে; phone সেটা বাদ দিয়ে নিজের save করা মান রাখে।
  static Map<String, Object?> settingsRequest(String id) => {
    'type': 'settings_request',
    'id': id,
  };

  /// Setting বদলানো: শুধু বদলানো field-টাই যায়, বাকিগুলো PC-র
  /// মানেই থাকে। Autonomy আর voice reply দুই নামেই যায়
  /// (autonomy/autonomyLevel, voiceReply/speakReplies), কারণ PC-র
  /// দুই layer দুই নাম ব্যবহার করে — যেটা চেনে সেটাই নেবে।
  static Map<String, Object?> settingsUpdate(
    String id, {
    bool? privateMode,
    AutonomyLevel? autonomy,
    bool? voiceReply,
    String? customInstructions,
    bool? annotateOnly,
    bool? pauseOnUserInput,
    bool? clipboardSync,
    String? workSpeed,
  }) => {
    'type': 'settings_update',
    'id': id,
    'settings': {
      'privateMode': ?privateMode,
      'autonomy': ?autonomy?.wireName,
      'autonomyLevel': ?autonomy?.wireName,
      'voiceReply': ?voiceReply,
      'speakReplies': ?voiceReply,
      'customInstructions': ?customInstructions,
      'annotateOnly': ?annotateOnly,
      'pauseOnUserInput': ?pauseOnUserInput,
      'clipboardSync': ?clipboardSync,
      'workSpeed': ?workSpeed,
    },
  };

  /// চলমান brain কাজ থামানো / আবার চালানো / লক্ষ্য বদলানো।
  static Map<String, Object?> brainPause(String id) => {
    'type': 'brain_pause',
    'id': id,
  };

  static Map<String, Object?> brainResume(String id) => {
    'type': 'brain_resume',
    'id': id,
  };

  static Map<String, Object?> brainRedirect(String id, String goal) => {
    'type': 'brain_redirect',
    'id': id,
    'goal': goal,
  };

  /// Voice session শুরু: PC Gemini Live session খুলবে, phone mic
  /// audio binary frame-এ পাঠাবে (দেখুন [VoiceFrame])।
  /// [quiet]: the PC does the work and writes; it sends no voice back.
  static Map<String, Object?> voiceStart(
    String id,
    int sessionId, {
    bool quiet = false,
  }) => {
    'type': 'voice_start',
    'id': id,
    'sessionId': sessionId,
    'quiet': quiet,
    'format': 'pcm_s16le',
    'sampleRate': VoiceFrame.micSampleRate,
    'channels': 1,
    'chunkMs': VoiceFrame.chunkMs,
  };

  static Map<String, Object?> voiceStop(int sessionId) => {
    'type': 'voice_stop',
    'sessionId': sessionId,
  };

  /// User reply-এর উপর কথা বলা শুরু করেছে: PC যেন Gemini-র চলমান
  /// reply থামায়। Phone নিজে সঙ্গে সঙ্গে playback flush করে।
  static Map<String, Object?> voiceInterrupt(int sessionId) => {
    'type': 'voice_interrupt',
    'sessionId': sessionId,
  };
}

int? _sessionId(Object? raw) => switch (raw) {
  int n => n,
  num n => n.toInt(),
  String s => int.tryParse(s),
  _ => null,
};

/// Binary voice audio frame (both directions). Wire format, 16-byte
/// little-endian header + raw PCM payload:
///
///   bytes 0..3   magic "RPA1" (0x52 0x50 0x41 0x31)
///   byte  4      kind: 1 = mic audio phone->PC (16 kHz),
///                      2 = reply audio PC->phone (24 kHz)
///   byte  5      flags: bit0 = end of utterance/turn (optional hint),
///                       other bits reserved, send 0
///   bytes 6..7   header length, uint16 LE (always 16 today)
///   bytes 8..11  sequence number, uint32 LE, +1 per frame per direction
///   bytes 12..15 sessionId, uint32 LE (chosen by the phone in
///                voice_start; PC echoes it in every reply frame)
///   bytes 16..   PCM signed 16-bit little-endian, mono.
///                Mic frame: 40 ms = 640 samples = 1280 bytes.
///                Reply frame: 40 ms = 960 samples = 1920 bytes
///                (PC must not send smaller chunks: the relay allows
///                1800 messages/minute/socket, 40 ms = 1500/minute).
class VoiceFrame {
  const VoiceFrame({
    required this.kind,
    required this.flags,
    required this.sequence,
    required this.sessionId,
    required this.pcm,
  });

  static const int kindMic = 1;
  static const int kindReply = 2;
  static const int headerLength = 16;
  static const int micSampleRate = 16000;
  static const int replySampleRate = 24000;
  static const int chunkMs = 40;

  final int kind;
  final int flags;
  final int sequence;
  final int sessionId;

  /// Raw PCM s16le payload (no header).
  final Uint8List pcm;

  Uint8List encode() {
    final out = Uint8List(headerLength + pcm.length);
    out[0] = 0x52; // R
    out[1] = 0x50; // P
    out[2] = 0x41; // A
    out[3] = 0x31; // 1
    out[4] = kind;
    out[5] = flags;
    final view = ByteData.view(out.buffer);
    view.setUint16(6, headerLength, Endian.little);
    view.setUint32(8, sequence & 0xffffffff, Endian.little);
    view.setUint32(12, sessionId & 0xffffffff, Endian.little);
    out.setRange(headerLength, out.length, pcm);
    return out;
  }
}

/// A piece of a file, both ways: "SDF1", the file's number, where the
/// piece starts, then the bytes. Little-endian.
class FilePiece {
  const FilePiece({required this.id, required this.offset, required this.data});

  static const int headerLength = 16;
  static const int largest = 256 * 1024;

  final int id;
  final int offset;
  final Uint8List data;

  Uint8List encode() {
    final out = Uint8List(headerLength + data.length);
    ByteData.sublistView(out)
      ..setUint32(0, 0x53444631)
      ..setUint32(4, id, Endian.little)
      ..setUint64(8, offset, Endian.little);
    out.setAll(headerLength, data);
    return out;
  }

  static FilePiece? decode(Uint8List raw) {
    if (raw.length < headerLength) return null;
    final view = ByteData.sublistView(raw);
    if (view.getUint32(0) != 0x53444631) return null;
    return FilePiece(
      id: view.getUint32(4, Endian.little),
      offset: view.getUint64(8, Endian.little),
      data: Uint8List.sublistView(raw, headerLength),
    );
  }
}

/// One frame of the PC's screen video (PC to phone). 16-byte
/// little-endian header: "SDV1", flags (bit 0 = needs no earlier
/// frame), 0, header length, sequence number, time in milliseconds;
/// then H.264 with start codes. No data = the screen has not changed.
class VideoFrame {
  const VideoFrame({
    required this.key,
    required this.sequence,
    required this.atMs,
    required this.data,
  });

  static const int headerLength = 16;

  final bool key;
  final int sequence;
  final int atMs;
  final Uint8List data;
}

VideoFrame? decodeVideoFrame(Uint8List raw) {
  if (raw.length < VideoFrame.headerLength ||
      raw[0] != 0x53 ||
      raw[1] != 0x44 ||
      raw[2] != 0x56 ||
      raw[3] != 0x31) {
    return null;
  }
  final view = ByteData.sublistView(raw);
  final headerLength = view.getUint16(6, Endian.little);
  if (headerLength < VideoFrame.headerLength || headerLength > raw.length) {
    return null;
  }
  return VideoFrame(
    key: raw[4] & 1 != 0,
    sequence: view.getUint32(8, Endian.little),
    atMs: view.getUint32(12, Endian.little),
    data: Uint8List.sublistView(raw, headerLength),
  );
}

/// Binary frame ভাঙা। Magic/header না মিললে null (অচেনা binary বাদ)।
VoiceFrame? decodeVoiceFrame(List<int> raw) {
  if (raw.length < VoiceFrame.headerLength) return null;
  if (raw[0] != 0x52 || raw[1] != 0x50 || raw[2] != 0x41 || raw[3] != 0x31) {
    return null;
  }
  final bytes = raw is Uint8List ? raw : Uint8List.fromList(raw);
  final view = ByteData.view(bytes.buffer, bytes.offsetInBytes, bytes.length);
  final headerLength = view.getUint16(6, Endian.little);
  if (headerLength < VoiceFrame.headerLength || headerLength > bytes.length) {
    return null;
  }
  return VoiceFrame(
    kind: bytes[4],
    flags: bytes[5],
    sequence: view.getUint32(8, Endian.little),
    sessionId: view.getUint32(12, Endian.little),
    pcm: Uint8List.sublistView(bytes, headerLength),
  );
}
