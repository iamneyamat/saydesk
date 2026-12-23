/// App-এর সব লেখা এক জায়গায়: বাংলা আর English।
///
/// বাংলাটা মানুষের মুখের ভাষায় লেখা। connection, setting, command,
/// permission, setup, live screen, click, button — এই শব্দগুলো বাংলা
/// screen-এও English-এই থাকে, কারণ মানুষ এভাবেই বলে।
library;

import '../state/command_delivery.dart' show SendResult;

enum AppLanguage {
  bangla('bn'),
  english('en');

  const AppLanguage(this.code);

  final String code;

  static AppLanguage fromCode(String? code) =>
      code == 'en' ? AppLanguage.english : AppLanguage.bangla;

  /// কথা শোনার সময় কোন ভাষায় শুনবে।
  String get speechLocaleId => this == AppLanguage.bangla ? 'bn_BD' : 'en_US';
}

class AppStrings {
  const AppStrings._({
    required this.tabCommand,
    required this.tabLive,
    required this.tabSettings,
    required this.statusConnected,
    required this.statusConnecting,
    required this.statusDisconnected,
    required this.statusSleeping,
    required this.statusLocked,
    required this.statusReconnecting,
    required this.statusPcOffline,
    required this.pcOfflineNote,
    required this.pcOfflinePair,
    required this.routeWifi,
    required this.routeRelay,
    required this.commandWaiting,
    required this.commandKept,
    required this.notDeliveredTemplate,
    required this.wakeNote,
    required this.pairTitle,
    required this.pairIntro,
    required this.qrEasiest,
    required this.qrEasiestNote,
    required this.scanQr,
    required this.orManual,
    required this.hostLabel,
    required this.hostHelper,
    required this.portLabel,
    required this.portHelper,
    required this.codeLabel,
    required this.codeHint,
    required this.codeHelper,
    required this.connectButton,
    required this.connectingButton,
    required this.fillAllFields,
    required this.hostEmpty,
    required this.hostInvalid,
    required this.codeEmpty,
    required this.badPort,
    required this.connectFailed,
    required this.authFailed,
    required this.qrInvalid,
    required this.qrTitle,
    required this.qrHint,
    required this.cameraPermissionNote,
    required this.commandHint,
    required this.commandEmpty,
    required this.sendButton,
    required this.voiceTooltip,
    required this.voiceListening,
    required this.voiceUnavailable,
    required this.voiceNoBangla,
    required this.quickTitle,
    required this.screenshot,
    required this.volumeDown,
    required this.volumeUp,
    required this.mute,
    required this.lockPc,
    required this.sleepPc,
    required this.lockConfirmTitle,
    required this.lockConfirmBody,
    required this.yesLock,
    required this.sleepConfirmTitle,
    required this.sleepConfirmBody,
    required this.cancel,
    required this.noButton,
    required this.yesButton,
    required this.yesSleep,
    required this.suggestionsTitle,
    required this.confirmTitle,
    required this.confirmFallback,
    required this.routineTitle,
    required this.routineFallback,
    required this.routineAllow,
    required this.routineNotNow,
    required this.stopButton,
    required this.stopSent,
    required this.notConnectedAction,
    required this.commandSent,
    required this.logTitle,
    required this.logEmpty,
    required this.liveEmpty,
    required this.liveOn,
    required this.liveOff,
    required this.liveFps,
    required this.tapHint,
    required this.lastFrameTemplate,
    required this.clickSent,
    required this.languageTitle,
    required this.connectionTitle,
    required this.pcNameLabel,
    required this.addressLabel,
    required this.reconnect,
    required this.disconnect,
    required this.unpair,
    required this.unpairConfirmTitle,
    required this.unpairConfirmBody,
    required this.relayTitle,
    required this.relayNote,
    required this.modeDirect,
    required this.modeRelay,
    required this.relayUrlLabel,
    required this.relayUrlHelper,
    required this.relayUrlEmpty,
    required this.relayUrlInvalid,
    required this.relayCodeHelper,
    required this.relaySettingsNote,
    required this.providerTitle,
    required this.providerIntro,
    required this.providerActive,
    required this.providerSetUpOnPc,
    required this.providerBuiltInTitle,
    required this.providerBuiltInDesc,
    required this.providerGeminiTitle,
    required this.providerGeminiDesc,
    required this.providerClaudeCodeTitle,
    required this.providerClaudeCodeDesc,
    required this.providerClaudeApiTitle,
    required this.providerClaudeApiDesc,
    required this.providerChatGptTitle,
    required this.providerChatGptDesc,
    required this.providerOpenAiTitle,
    required this.providerOpenAiDesc,
    required this.providerAntigravityTitle,
    required this.providerAntigravityDesc,
    required this.providerLocalTitle,
    required this.providerLocalDesc,
    required this.aboutTitle,
    required this.versionLabel,
    required this.doneOk,
    required this.doneFail,
    required this.moreCommandsTitle,
    required this.chipTimer10,
    required this.chipTimerList,
    required this.chipUndo,
    required this.chipNextTab,
    required this.chipPreviousTab,
    required this.chipNewTab,
    required this.chipZoomIn,
    required this.chipZoomOut,
    required this.chipZoomReset,
    required this.chipUsage,
    required this.chipShowMeWhere,
    required this.cmdTimer10,
    required this.cmdTimerList,
    required this.cmdUndo,
    required this.cmdNextTab,
    required this.cmdPreviousTab,
    required this.cmdNewTab,
    required this.cmdZoomIn,
    required this.cmdZoomOut,
    required this.cmdZoomReset,
    required this.cmdUsage,
    required this.showMeWhereTemplate,
    required this.showMeWhereTitle,
    required this.showMeWhereBody,
    required this.showMeWhereFieldHint,
    required this.helpTitle,
    required this.helpNote,
    required this.catalogFromPcTemplate,
    required this.catalogBuiltInTemplate,
    required this.pausedTitle,
    required this.resumeButton,
    required this.pauseButton,
    required this.redirectButton,
    required this.redirectTitle,
    required this.redirectHint,
    required this.redirectedTemplate,
    required this.stepsTitle,
    required this.stopShort,
    required this.noticeTitle,
    required this.questionNoticeTitle,
    required this.timerNoticeTitle,
    required this.dismissButton,
    required this.markedTemplate,
    required this.viewLiveButton,
    required this.clearMarkButton,
    required this.pcSettingsTitle,
    required this.pcSettingsNote,
    required this.privateModeTitle,
    required this.privateModeDesc,
    required this.voiceReplyTitle,
    required this.voiceReplyDesc,
    required this.annotateOnlyTitle,
    required this.annotateOnlyDesc,
    required this.pauseOnInputTitle,
    required this.pauseOnInputDesc,
    required this.autonomyTitle,
    required this.autonomyRisky,
    required this.autonomyRiskyDesc,
    required this.autonomyEvery,
    required this.autonomyEveryDesc,
    required this.autonomyNever,
    required this.autonomyNeverDesc,
    required this.customInstructionsTitle,
    required this.customInstructionsHint,
    required this.saveButton,
    required this.settingsSavedPhoneOnly,
    required this.settingsSentToPc,
    required this.settingsFromPc,
    required this.usageTitle,
    required this.usageTodayTemplate,
    required this.usageUnknown,
    required this.refreshButton,
    required this.pauseNotSupported,
    required this.settingsNotAccepted,
  });

  final String tabCommand;
  final String tabLive;
  final String tabSettings;
  final String statusConnected;
  final String statusConnecting;
  final String statusDisconnected;
  final String statusSleeping;
  final String statusLocked;
  final String statusReconnecting;
  final String statusPcOffline;
  final String pcOfflineNote;
  final String pcOfflinePair;
  final String routeWifi;
  final String routeRelay;
  final String commandWaiting;
  final String commandKept;
  final String notDeliveredTemplate;
  final String wakeNote;
  final String pairTitle;
  final String pairIntro;
  final String qrEasiest;
  final String qrEasiestNote;
  final String scanQr;
  final String orManual;
  final String hostLabel;
  final String hostHelper;
  final String portLabel;
  final String portHelper;
  final String codeLabel;
  final String codeHint;
  final String codeHelper;
  final String connectButton;
  final String connectingButton;
  final String fillAllFields;
  final String hostEmpty;
  final String hostInvalid;
  final String codeEmpty;
  final String badPort;
  final String connectFailed;
  final String authFailed;
  final String qrInvalid;
  final String qrTitle;
  final String qrHint;
  final String cameraPermissionNote;
  final String commandHint;
  final String commandEmpty;
  final String sendButton;
  final String voiceTooltip;
  final String voiceListening;
  final String voiceUnavailable;
  final String voiceNoBangla;
  final String quickTitle;
  final String screenshot;
  final String volumeDown;
  final String volumeUp;
  final String mute;
  final String lockPc;
  final String sleepPc;
  final String lockConfirmTitle;
  final String lockConfirmBody;
  final String yesLock;
  final String sleepConfirmTitle;
  final String sleepConfirmBody;
  final String cancel;
  final String noButton;
  final String yesButton;
  final String yesSleep;
  final String suggestionsTitle;
  final String confirmTitle;
  final String confirmFallback;
  final String routineTitle;
  final String routineFallback;
  final String routineAllow;
  final String routineNotNow;
  final String stopButton;
  final String stopSent;
  final String notConnectedAction;
  final String commandSent;
  final String logTitle;
  final String logEmpty;
  final String liveEmpty;
  final String liveOn;
  final String liveOff;
  final String liveFps;
  final String tapHint;
  final String lastFrameTemplate;
  final String clickSent;
  final String languageTitle;
  final String connectionTitle;
  final String pcNameLabel;
  final String addressLabel;
  final String reconnect;
  final String disconnect;
  final String unpair;
  final String unpairConfirmTitle;
  final String unpairConfirmBody;
  final String relayTitle;
  final String relayNote;
  final String modeDirect;
  final String modeRelay;
  final String relayUrlLabel;
  final String relayUrlHelper;
  final String relayUrlEmpty;
  final String relayUrlInvalid;
  final String relayCodeHelper;
  final String relaySettingsNote;
  // AI provider status, read-only on the phone: every provider is
  // set up on the PC (key, sign-in or local model). The phone
  // cannot tell which ones are set up, so rows say so plainly.
  final String providerTitle;
  final String providerIntro;
  final String providerActive;
  final String providerSetUpOnPc;
  final String providerBuiltInTitle;
  final String providerBuiltInDesc;
  final String providerGeminiTitle;
  final String providerGeminiDesc;
  final String providerClaudeCodeTitle;
  final String providerClaudeCodeDesc;
  final String providerClaudeApiTitle;
  final String providerClaudeApiDesc;
  final String providerChatGptTitle;
  final String providerChatGptDesc;
  final String providerOpenAiTitle;
  final String providerOpenAiDesc;
  final String providerAntigravityTitle;
  final String providerAntigravityDesc;
  final String providerLocalTitle;
  final String providerLocalDesc;
  final String aboutTitle;
  final String versionLabel;
  final String doneOk;
  final String doneFail;
  final String moreCommandsTitle;
  final String chipTimer10;
  final String chipTimerList;
  final String chipUndo;
  final String chipNextTab;
  final String chipPreviousTab;
  final String chipNewTab;
  final String chipZoomIn;
  final String chipZoomOut;
  final String chipZoomReset;
  final String chipUsage;
  final String chipShowMeWhere;
  final String cmdTimer10;
  final String cmdTimerList;
  final String cmdUndo;
  final String cmdNextTab;
  final String cmdPreviousTab;
  final String cmdNewTab;
  final String cmdZoomIn;
  final String cmdZoomOut;
  final String cmdZoomReset;
  final String cmdUsage;
  final String showMeWhereTemplate;
  final String showMeWhereTitle;
  final String showMeWhereBody;
  final String showMeWhereFieldHint;
  final String helpTitle;
  final String helpNote;
  final String catalogFromPcTemplate;
  final String catalogBuiltInTemplate;
  final String pausedTitle;
  final String resumeButton;
  final String pauseButton;
  final String redirectButton;
  final String redirectTitle;
  final String redirectHint;
  final String redirectedTemplate;
  final String stepsTitle;
  final String stopShort;
  final String noticeTitle;
  final String questionNoticeTitle;
  final String timerNoticeTitle;
  final String dismissButton;
  final String markedTemplate;
  final String viewLiveButton;
  final String clearMarkButton;
  final String pcSettingsTitle;
  final String pcSettingsNote;
  final String privateModeTitle;
  final String privateModeDesc;
  final String voiceReplyTitle;
  final String voiceReplyDesc;
  final String annotateOnlyTitle;
  final String annotateOnlyDesc;
  final String pauseOnInputTitle;
  final String pauseOnInputDesc;
  final String autonomyTitle;
  final String autonomyRisky;
  final String autonomyRiskyDesc;
  final String autonomyEvery;
  final String autonomyEveryDesc;
  final String autonomyNever;
  final String autonomyNeverDesc;
  final String customInstructionsTitle;
  final String customInstructionsHint;
  final String saveButton;
  final String settingsSavedPhoneOnly;
  final String settingsSentToPc;
  final String settingsFromPc;
  final String usageTitle;
  final String usageTodayTemplate;
  final String usageUnknown;
  final String refreshButton;
  final String pauseNotSupported;
  final String settingsNotAccepted;

  String lastFrame(String time) => lastFrameTemplate.replaceAll('{time}', time);

  String showMeWhere(String target) =>
      showMeWhereTemplate.replaceAll('{target}', target);
  String catalogFromPc(int count) =>
      catalogFromPcTemplate.replaceAll('{count}', '$count');
  String catalogBuiltIn(int count) =>
      catalogBuiltInTemplate.replaceAll('{count}', '$count');
  String notDelivered(String command) =>
      notDeliveredTemplate.replaceAll('{command}', command);

  String sendResult(SendResult result) => switch (result) {
    SendResult.sent => commandSent,
    SendResult.waiting => commandWaiting,
    SendResult.kept => commandKept,
    SendResult.notConnected => notConnectedAction,
  };

  String redirected(String goal) =>
      redirectedTemplate.replaceAll('{goal}', goal);
  String marked(String label) => markedTemplate.replaceAll('{label}', label);
  String usageToday(int commands, int sessions) => usageTodayTemplate
      .replaceAll('{commands}', '$commands')
      .replaceAll('{sessions}', '$sessions');

  static AppStrings of(AppLanguage language) =>
      language == AppLanguage.bangla ? bangla : english;

  static const AppStrings bangla = AppStrings._(
    tabCommand: 'Command',
    tabLive: 'Live screen',
    tabSettings: 'Setting',
    statusConnected: 'Connected আছে',
    statusConnecting: 'Connect হচ্ছে…',
    statusDisconnected: 'Connected নেই',
    statusSleeping: 'PC Sleep-এ আছে',
    statusLocked: 'PC Lock করা আছে',
    statusReconnecting: 'আবার connect করার চেষ্টা চলছে…',
    statusPcOffline: 'PC চালু নেই',
    pcOfflineNote: 'PC এলেই নিজে connect হবে।',
    pcOfflinePair: 'Relay চলছে, কিন্তু PC-তে SayDesk চালু নেই। PC-তে SayDesk খুলে আবার চেষ্টা করুন।',
    routeWifi: 'একই Wi-Fi-তে',
    routeRelay: 'বাইরে থেকে (relay)',
    commandWaiting: 'এখন connection নেই। Connect হলেই পাঠানো হবে।',
    commandKept: 'PC চালু নেই। 15 মিনিটের মধ্যে PC চালু হলে কাজটা হবে।',
    notDeliveredTemplate: 'PC-তে পৌঁছায়নি: {command}',
    wakeNote: 'PC জাগলে নিজে নিজেই আবার connect হবে।',
    pairTitle: 'PC-র সঙ্গে connect করুন',
    pairIntro:
        'PC-তে SayDesk চালু করুন। সেখানে একটা QR code আর pairing code দেখাবে। '
        'QR scan করুন, না হলে নিজে তথ্য বসান। '
        'একই Wi-Fi-তে সরাসরি, আর বাইরে থেকে relay দিয়ে connect করা যাবে।',
    qrEasiest: 'সবচেয়ে সহজ: QR scan করুন',
    qrEasiestNote:
        'IP, port, pairing code — কিছুই নিজে বসাতে হবে না। '
        'PC window-র QR code-টা scan করলেই সব তথ্য নিজে নিজে চলে আসবে।',
    scanQr: 'QR code scan করুন',
    orManual: 'অথবা নিজে বসান',
    hostLabel: 'PC-র IP address',
    hostHelper: 'PC window-তে যে IP দেখাচ্ছে সেটা বসান।',
    portLabel: 'Port',
    portHelper: 'সাধারণত বদলাতে হয় না।',
    codeLabel: 'Pairing code',
    codeHint: 'PC-র screen-এ দেখানো code',
    codeHelper: 'PC window-র বড় code-টা বসান। মাঝের dash না বসালেও চলবে।',
    connectButton: 'Connect করুন',
    connectingButton: 'Connect হচ্ছে…',
    fillAllFields: 'IP address আর pairing code দুটোই বসান।',
    hostEmpty: 'IP address খালি আছে। PC window-তে যে IP দেখাচ্ছে সেটা বসান।',
    hostInvalid:
        'IP address-এর ফরম্যাট ঠিক নেই। যেমন: 192.168.0.130 — '
        'PC window-তে যে IP দেখাচ্ছে, হুবহু সেটাই বসান।',
    codeEmpty: 'Pairing code খালি আছে। PC window-র বড় code-টা বসান।',
    badPort: 'Port ঠিকমতো বসান, 1 থেকে 65535-এর মধ্যে একটা সংখ্যা হবে।',
    connectFailed:
        'PC-তে connect করা গেল না। দেখুন: phone আর PC একই Wi-Fi-তে আছে কিনা, '
        'PC-তে SayDesk software চালু আছে কিনা, আর IP address ঠিক '
        'বসিয়েছেন কিনা। তারপর আবার চেষ্টা করুন।',
    authFailed:
        'Pairing code মিলল না। PC-র screen-এ এখন যে code দেখাচ্ছে, সেটাই বসান।',
    qrInvalid:
        'এই QR code-টা SayDesk-এর না। PC-র screen-এর QR code-টাই scan করুন।',
    qrTitle: 'QR code scan করুন',
    qrHint: 'PC-র screen-এর QR code-এর দিকে camera ধরুন।',
    cameraPermissionNote:
        'Scan করতে camera permission লাগবে। Permission না দিলেও সমস্যা নেই, '
        'নিজে code বসিয়ে connect করা যাবে।',
    commandHint: 'এখানে command লিখুন। যেমন: Chrome খুলে YouTube চালাও',
    commandEmpty: 'আগে command লিখুন, তারপর পাঠান চাপুন।',
    sendButton: 'পাঠান',
    voiceTooltip: 'কথা বলে command দিন',
    voiceListening: 'শুনছি… কথা বলুন। শেষ হলে mic button-এ আবার চাপ দিন।',
    voiceUnavailable:
        'এই phone-এ voice command চালু করা যাচ্ছে না। Mic permission দেওয়া আছে '
        'কিনা দেখুন। না হলে লিখেই command পাঠান।',
    voiceNoBangla:
        'এই phone-এ বাংলা voice নেই, তাই phone-এর নিজের ভাষায় শুনছি।',
    quickTitle: 'Quick button',
    screenshot: 'Screenshot',
    volumeDown: 'Volume কমান',
    volumeUp: 'Volume বাড়ান',
    mute: 'Mute',
    lockPc: 'PC Lock করুন',
    sleepPc: 'PC Sleep-এ দিন',
    lockConfirmTitle: 'PC Lock করবেন?',
    lockConfirmBody:
        'PC lock করলে phone থেকে unlock করা যাবে না। '
        'PC-র সামনে গিয়ে PIN দিতে হবে। তবু lock করবেন?',
    yesLock: 'হ্যাঁ, lock করুন',
    sleepConfirmTitle: 'PC Sleep-এ যাবে',
    sleepConfirmBody:
        'PC sleep-এ গেলে connection কেটে যাবে, আর phone দিয়ে জাগানো '
        'যাবে না। PC-র কাছে গিয়ে keyboard বা mouse ছুঁয়ে জাগাতে হবে। '
        'তবু sleep-এ দেবেন?',
    cancel: 'না, থাক',
    noButton: 'না',
    yesButton: 'হ্যাঁ',
    yesSleep: 'হ্যাঁ, Sleep-এ দিন',
    suggestionsTitle: 'এগুলোর একটা চেষ্টা করে দেখুন:',
    confirmTitle: 'আপনার অনুমতি লাগবে',
    confirmFallback: 'PC এই কাজটার জন্য আপনার অনুমতি চাইছে। অনুমতি দেবেন?',
    routineTitle: 'PC একটা routine-এর কথা বলছে',
    routineFallback: 'PC একটা routine চালু করার অনুমতি চাইছে। অনুমতি দেবেন?',
    routineAllow: 'অনুমতি দিন',
    routineNotNow: 'এখন না',
    stopButton: 'সব কাজ এখনই বন্ধ করুন',
    stopSent: 'Stop পাঠানো হয়েছে।',
    notConnectedAction: 'আগে PC-র সঙ্গে connect করুন।',
    commandSent: 'Command পাঠানো হয়েছে।',
    logTitle: 'কী হলো',
    logEmpty: 'এখনো কিছু হয়নি। Command পাঠালে এখানে দেখাবে।',
    liveEmpty:
        'এখনো PC-র ছবি আসেনি। Screenshot button চাপুন, অথবা live চালু করুন।',
    liveOn: 'Live চালু',
    liveOff: 'Live বন্ধ',
    liveFps: 'প্রতি সেকেন্ডে ছবি',
    tapHint:
        'ছবিতে tap করলে PC-তে click যাবে। চেপে ধরে রাখলে right click যাবে।',
    lastFrameTemplate: 'শেষ ছবি: {time}',
    clickSent: 'Click পাঠানো হয়েছে।',
    languageTitle: 'ভাষা / Language',
    connectionTitle: 'Connection',
    pcNameLabel: 'PC-র নাম',
    addressLabel: 'Address',
    reconnect: 'আবার connect করুন',
    disconnect: 'Connection কাটুন',
    unpair: 'এই PC বাদ দিন',
    unpairConfirmTitle: 'PC বাদ দেবেন?',
    unpairConfirmBody: 'Pairing তথ্য মুছে যাবে। পরে আবার QR scan করে বা code বসিয়ে connect করতে হবে।',
    relayTitle: 'বাইরে থেকে connect (relay)',
    relayNote:
        'Relay URL দেওয়া নেই, তাই বাইরে থেকে connect করা যাচ্ছে না। '
        'Pairing-এর সময় relay বেছে URL আর লম্বা pairing code বসান।',
    modeDirect: 'একই Wi-Fi',
    modeRelay: 'বাইরে থেকে (relay)',
    relayUrlLabel: 'Relay URL',
    relayUrlHelper: 'PC-তে relay setup-এর সময় পাওয়া ঠিকানাটা বসান।',
    relayUrlEmpty: 'Relay URL খালি আছে। Relay setup-এর ঠিকানাটা বসান।',
    relayUrlInvalid:
        'Relay URL-টা ঠিক মনে হচ্ছে না। যেমন: '
        'https://remote-pc-agent-signaling.ACCOUNT.workers.dev',
    relayCodeHelper:
        'PC window-র বড় code-টাই বসান। মাঝের dash না বসালেও চলবে।',
    relaySettingsNote:
        'Relay দিয়ে connect হলে mobile data-তেও চলবে, বাসার shared IP '
        'হলেও সমস্যা নেই। PC-র window-তে relay URL বসিয়ে QR code আবার '
        'scan করলেই phone relay দিয়ে connect হবে।',
    providerTitle: 'AI provider — PC-তে setup করা',
    providerIntro:
        'সব provider PC-তেই setup হয়: API key, sign-in, local model — '
        'সব PC-র window-তে। Phone-এ key বসাতে হয় না, বসানোর জায়গাও '
        'নেই। কোনটা setup করা আছে এই phone থেকে বোঝা যায় না; PC '
        'window-তে দেখুন। কাজের সময় কোন AI চলছে, Command tab-এ '
        'PC নিজেই জানিয়ে দেয়।',
    providerActive: 'চালু আছে',
    providerSetUpOnPc: 'PC-তে setup করুন',
    providerBuiltInTitle: 'Built-in command (কোনো AI না)',
    providerBuiltInDesc:
        'সবসময় চলে। Internet বা key লাগে না। App যে command চেনে, '
        'সেগুলো PC-তেই হয়ে যায়। না চিনলে app সোজা বলবে বুঝতে '
        'পারেনি, আন্দাজে কিছু করবে না।',
    providerGeminiTitle: 'Gemini (আপনার free API key) — live voice-ও',
    providerGeminiDesc:
        'Key PC-র window-তে বসাতে হয়, এই phone-এ না। এই key দিয়েই '
        'floating button-এর live voice কথা হয়। Free limit model আর '
        'project অনুযায়ী বদলায়; limit শেষ হলেও built-in command '
        'চলবে। Gemini-কে জিজ্ঞেস করা হলে command-এর লেখা, দরকার হলে '
        'screen-এর ছবি Google-এর কাছে যাবে।',
    providerClaudeCodeTitle: 'Claude Code (আপনার plan)',
    providerClaudeCodeDesc:
        'PC-তে Claude Code বসিয়ে নিজের plan দিয়ে sign in করতে হয়। '
        'ব্যবহার আপনার plan-এর limit থেকেই যাবে।',
    providerClaudeApiTitle: 'Claude API key',
    providerClaudeApiDesc:
        'নিজের Claude API key PC-র window-তে বসাতে হয়। খরচ আপনার '
        'key-র হবে।',
    providerChatGptTitle: 'ChatGPT (আপনার plan দিয়ে sign in)',
    providerChatGptDesc:
        'PC-তে নিজের ChatGPT plan দিয়ে sign in করতে হয়। ব্যবহার '
        'আপনার plan-এর limit থেকেই যাবে।',
    providerOpenAiTitle: 'OpenAI API key',
    providerOpenAiDesc:
        'নিজের OpenAI API key PC-র window-তে বসাতে হয়। খরচ আপনার '
        'key-র হবে।',
    providerAntigravityTitle: 'Antigravity CLI (optional)',
    providerAntigravityDesc:
        'PC-তে Antigravity CLI (agy) থাকলে app সেটা দিয়ে text '
        'command-এর সাহায্য নিতে পারে।',
    providerLocalTitle: 'Ollama local model (PC-তেই চলে)',
    providerLocalDesc:
        'Model PC-তেই চলে, তাই command বাইরে যায় না। গতি PC-র '
        'শক্তির (RAM/GPU) ওপর নির্ভর করে। PC-তে Ollama বসিয়ে model '
        'নামাতে হয়।',
    aboutTitle: 'App সম্পর্কে',
    versionLabel: 'Version',
    doneOk: 'হয়ে গেছে।',
    doneFail: 'কাজটা হয়নি।',
    moreCommandsTitle: 'আরো command',
    chipTimer10: '10 মিনিটের timer',
    chipTimerList: 'Timer তালিকা',
    chipUndo: 'Undo',
    chipNextTab: 'পরের tab',
    chipPreviousTab: 'আগের tab',
    chipNewTab: 'নতুন tab',
    chipZoomIn: 'Zoom বাড়ান',
    chipZoomOut: 'Zoom কমান',
    chipZoomReset: 'Zoom reset',
    chipUsage: 'আজকের usage',
    chipShowMeWhere: 'কোথায় আছে দেখাও',
    cmdTimer10: '১০ মিনিটের timer দাও',
    cmdTimerList: 'timer list',
    cmdUndo: 'আগের কাজ ফেরত নাও',
    cmdNextTab: 'পরের tab',
    cmdPreviousTab: 'আগের tab',
    cmdNewTab: 'নতুন tab খোলো',
    cmdZoomIn: 'zoom বাড়াও',
    cmdZoomOut: 'zoom কমাও',
    cmdZoomReset: 'zoom reset',
    cmdUsage: 'usage দেখাও',
    showMeWhereTemplate: '{target} কোথায় আছে দেখাও',
    showMeWhereTitle: 'কী খুঁজে দেখাব?',
    showMeWhereBody:
        'PC click করবে না, জায়গাটা Live screen-এ দাগ দিয়ে দেখাবে।',
    showMeWhereFieldHint: 'যেমন: Save button',
    helpTitle: 'সব command',
    helpNote:
        'কোনো command-এ tap করলে উদাহরণটা উপরের বাক্সে বসবে। বদলে নিয়ে পাঠান।',
    catalogFromPcTemplate: 'তালিকাটা PC থেকেই এসেছে ({count}টা command)।',
    catalogBuiltInTemplate: 'PC তালিকা পাঠায়নি, তাই app-এর ভেতরের তালিকা দেখাচ্ছে ({count}টা command)।',
    pausedTitle: 'কাজ থেমে আছে',
    resumeButton: 'আবার চালান',
    pauseButton: 'থামান',
    redirectButton: 'কাজ বদলান',
    redirectTitle: 'নতুন কাজটা কী?',
    redirectHint: 'যেমন: Chrome বন্ধ করে Notepad খোলো',
    redirectedTemplate: 'কাজ বদলে গেছে: {goal}',
    stepsTitle: 'এ পর্যন্ত যা হলো',
    stopShort: 'Stop',
    noticeTitle: 'PC থেকে খবর',
    questionNoticeTitle: 'PC জানতে চাইছে',
    timerNoticeTitle: 'Timer শেষ',
    dismissButton: 'বন্ধ করুন',
    markedTemplate: 'দাগ দেওয়া হয়েছে: {label}',
    viewLiveButton: 'Live screen দেখুন',
    clearMarkButton: 'দাগ সরান',
    pcSettingsTitle: 'PC-র setting',
    pcSettingsNote:
        'এখানে বদলালে PC-তে পাঠানো হয়। PC window-তেও একই setting আছে।',
    privateModeTitle: 'Private mode',
    privateModeDesc: 'চালু থাকলে screen-এর ছবি PC-র বাইরে যাবে না। শুধু PC-র ভেতরের AI আর built-in command চলবে।',
    voiceReplyTitle: 'Voice reply',
    voiceReplyDesc: 'কাজ শেষ হলে PC নিজে মুখে ফলটা বলবে।',
    annotateOnlyTitle: 'শুধু দেখাও, click কোরো না',
    annotateOnlyDesc: 'চালু থাকলে PC জায়গাটা দাগ দিয়ে দেখাবে, click করবে না।',
    pauseOnInputTitle: 'আমি PC ব্যবহার করলে থামো',
    pauseOnInputDesc: 'কাজের মাঝে আপনি mouse বা keyboard ধরলে PC থেমে যাবে, হাত সরালে আবার চলবে।',
    autonomyTitle: 'কতটা জিজ্ঞেস করে করবে',
    autonomyRisky: 'শুধু ঝুঁকির কাজে জিজ্ঞেস করো',
    autonomyRiskyDesc:
        'সাধারণ কাজ নিজে করবে। Lock, delete-এর মতো কাজে আগে জিজ্ঞেস করবে।',
    autonomyEvery: 'প্রতিটা কাজে জিজ্ঞেস করো',
    autonomyEveryDesc: 'যে কাজে কিছু বদলায়, প্রতিবার আগে আপনার অনুমতি নেবে।',
    autonomyNever: 'শুধু ধ্বংসাত্মক কাজে জিজ্ঞেস করো',
    autonomyNeverDesc: 'বেশিরভাগ কাজ জিজ্ঞেস না করেই করবে। Delete, shutdown-এর মতো কাজে তবু জিজ্ঞেস করবে।',
    customInstructionsTitle: 'আপনার নিজের নিয়ম',
    customInstructionsHint: 'যেমন: email সবসময় Chrome-এ খুলবে',
    saveButton: 'Save করুন',
    settingsSavedPhoneOnly: 'এই phone-এ save হয়েছে। PC এখনো setting নেয়নি — PC app update করে আবার চেষ্টা করুন।',
    settingsSentToPc: 'PC-তে পাঠানো হয়েছে।',
    settingsFromPc: 'Setting PC থেকেই এসেছে।',
    usageTitle: 'আজকের usage',
    usageTodayTemplate: 'আজ: {commands}টা command, {sessions}টা live session।',
    usageUnknown: 'PC এখনো আজকের usage পাঠায়নি।',
    refreshButton: 'আবার জানুন',
    pauseNotSupported: 'PC app এটা মেনে নেয়নি। PC app update করে আবার চেষ্টা করুন, না হলে Stop চাপুন।',
    settingsNotAccepted: 'PC settingটা নেয়নি। এই phone-এ save আছে।',
  );

  static const AppStrings english = AppStrings._(
    tabCommand: 'Command',
    tabLive: 'Live screen',
    tabSettings: 'Settings',
    statusConnected: 'Connected',
    statusConnecting: 'Connecting…',
    statusDisconnected: 'Not connected',
    statusSleeping: 'PC is sleeping',
    statusLocked: 'PC is locked',
    statusReconnecting: 'Trying to connect again…',
    statusPcOffline: 'The PC is off or asleep',
    pcOfflineNote: 'It connects by itself when the PC is back.',
    pcOfflinePair: 'The relay works, but SayDesk is not running on the PC. Open SayDesk on the PC and try again.',
    routeWifi: 'On your Wi-Fi',
    routeRelay: 'From outside, through the relay',
    commandWaiting: 'No connection right now. It will be sent when the PC is connected again.',
    commandKept: 'The PC is off or asleep. It will run if the PC is back within 15 minutes.',
    notDeliveredTemplate: 'Did not reach the PC: {command}',
    wakeNote: 'It will reconnect by itself when the PC wakes up.',
    pairTitle: 'Connect to your PC',
    pairIntro:
        'Open SayDesk on your PC. It will show a QR code and a pairing code. '
        'Scan the QR code, or type the details yourself. '
        'Connect directly on the same Wi-Fi, or from outside through the relay.',
    qrEasiest: 'Easiest: scan the QR code',
    qrEasiestNote:
        'No need to type the IP, port or pairing code yourself. '
        'Scan the QR code in the PC window and everything fills in by itself.',
    scanQr: 'Scan QR code',
    orManual: 'Or type it yourself',
    hostLabel: 'PC IP address',
    hostHelper: 'Type the IP shown in the PC window.',
    portLabel: 'Port',
    portHelper: 'You usually do not need to change this.',
    codeLabel: 'Pairing code',
    codeHint: 'The code shown on the PC screen',
    codeHelper:
        'Type the big code shown in the PC window. The dashes are optional.',
    connectButton: 'Connect',
    connectingButton: 'Connecting…',
    fillAllFields: 'Please fill in both the IP address and the pairing code.',
    hostEmpty: 'The IP address is empty. Type the IP shown in the PC window.',
    hostInvalid:
        'That IP address does not look right. For example: 192.168.0.130. '
        'Type exactly the IP shown in the PC window.',
    codeEmpty:
        'The pairing code is empty. Type the big code shown in the PC window.',
    badPort: 'Enter a valid port, a number between 1 and 65535.',
    connectFailed:
        'Could not connect to the PC. Check: are the phone and PC on the same '
        'Wi-Fi, is the SayDesk software running on the PC, and is the '
        'IP address typed correctly? Then try again.',
    authFailed: 'The pairing code did not match. Type the code currently shown on the PC screen.',
    qrInvalid:
        'That QR code is not from SayDesk. Scan the QR code on the PC screen.',
    qrTitle: 'Scan the QR code',
    qrHint: 'Point the camera at the QR code on the PC screen.',
    cameraPermissionNote:
        'Scanning needs camera permission. If you do not allow it, you can still '
        'connect by typing the code yourself.',
    commandHint:
        'Type a command here. For example: Open Chrome and play YouTube',
    commandEmpty: 'Type a command first, then tap Send.',
    sendButton: 'Send',
    voiceTooltip: 'Say a command',
    voiceListening:
        'Listening… say your command. It is sent when you stop talking.',
    voiceUnavailable:
        "Voice commands can't start on this phone. Check the mic permission, "
        'or just type the command.',
    voiceNoBangla: "Bangla voice is not available on this phone, so it will listen in the phone's own language.",
    quickTitle: 'Quick actions',
    screenshot: 'Screenshot',
    volumeDown: 'Volume down',
    volumeUp: 'Volume up',
    mute: 'Mute',
    lockPc: 'Lock PC',
    sleepPc: 'Sleep PC',
    lockConfirmTitle: 'Lock the PC?',
    lockConfirmBody:
        'Once locked, you cannot unlock the PC from your phone. '
        'You will have to go to the PC and enter the PIN. Lock it anyway?',
    yesLock: 'Yes, lock it',
    sleepConfirmTitle: 'Put the PC to sleep?',
    sleepConfirmBody:
        'Once the PC sleeps, the connection will drop and you cannot '
        'wake it from your phone. You will need to wake it at the PC '
        'with its keyboard or mouse. Put it to sleep anyway?',
    cancel: 'Cancel',
    noButton: 'No',
    yesButton: 'Yes',
    yesSleep: 'Yes, sleep',
    suggestionsTitle: 'Try one of these:',
    confirmTitle: 'Your permission is needed',
    confirmFallback: 'The PC is asking your permission for this. Allow it?',
    routineTitle: 'The PC is suggesting a routine',
    routineFallback:
        'The PC is asking permission to turn on a routine. Allow it?',
    routineAllow: 'Allow',
    routineNotNow: 'Not now',
    stopButton: 'Stop everything',
    stopSent: 'Stop sent.',
    notConnectedAction: 'Connect to the PC first.',
    commandSent: 'Command sent.',
    logTitle: 'Activity',
    logEmpty:
        'Nothing yet. What you send and what the PC replies will show here.',
    liveEmpty: 'No picture from the PC yet. Tap Screenshot, or turn live on.',
    liveOn: 'Live on',
    liveOff: 'Live off',
    liveFps: 'Pictures per second',
    tapHint:
        'Tap the picture to click on the PC. Press and hold for a right click.',
    lastFrameTemplate: 'Last picture: {time}',
    clickSent: 'Click sent.',
    languageTitle: 'Language',
    connectionTitle: 'Connection',
    pcNameLabel: 'PC name',
    addressLabel: 'Address',
    reconnect: 'Reconnect',
    disconnect: 'Disconnect',
    unpair: 'Remove this PC',
    unpairConfirmTitle: 'Remove this PC?',
    unpairConfirmBody:
        'The pairing details will be deleted. You will need to scan the QR code '
        'or type the code again to connect.',
    relayTitle: 'Connect from outside (relay)',
    relayNote:
        'No relay URL is set, so connecting from outside is not possible yet. '
        'Choose relay while pairing and enter the URL and the long pairing code.',
    modeDirect: 'Same Wi-Fi',
    modeRelay: 'From outside (relay)',
    relayUrlLabel: 'Relay URL',
    relayUrlHelper: 'Enter the address from the relay setup on your PC.',
    relayUrlEmpty: 'The relay URL is empty. Enter the relay setup address.',
    relayUrlInvalid:
        'That relay URL does not look right. For example: '
        'https://remote-pc-agent-signaling.ACCOUNT.workers.dev',
    relayCodeHelper: 'Type the same big code shown in the PC window. The dashes are optional.',
    relaySettingsNote:
        'With the relay it works on mobile data too, even when your home '
        'internet uses a shared IP. Set the relay URL in the PC window '
        'and scan the QR code again to connect through the relay.',
    providerTitle: 'AI providers on your PC',
    providerIntro:
        'Every provider is set up on the PC: API keys, sign-ins and '
        'the local model all live in the PC window. You never enter '
        'a key on this phone, and there is nowhere to enter one. '
        'This phone cannot tell which providers are set up. Check '
        'the PC window. While the PC works, the Command tab shows '
        'which AI it is using.',
    providerActive: 'On',
    providerSetUpOnPc: 'Set up on your PC',
    providerBuiltInTitle: 'Built-in commands (no AI)',
    providerBuiltInDesc:
        'Always on. No internet or key needed. Commands the app '
        'knows are handled on the PC itself. If it does not know '
        'one, it says so instead of guessing.',
    providerGeminiTitle: 'Gemini (your free API key), also for live voice',
    providerGeminiDesc:
        'The key goes in the PC window, not on this phone. The same '
        'key powers the floating button live voice talk. The free '
        'limit depends on the model and project; if it runs out, '
        'built-in commands still work. When Gemini is asked, the '
        'command text and, if needed, a screenshot go to Google.',
    providerClaudeCodeTitle: 'Claude Code (your plan)',
    providerClaudeCodeDesc:
        'Install Claude Code on the PC and sign in with your own '
        'plan there. Use counts against your plan limits.',
    providerClaudeApiTitle: 'Claude API key',
    providerClaudeApiDesc:
        'Put your own Claude API key in the PC window. The cost is '
        'on your key.',
    providerChatGptTitle: 'ChatGPT (sign in with your plan)',
    providerChatGptDesc:
        'Sign in on the PC with your own ChatGPT plan. Use counts '
        'against your plan limits.',
    providerOpenAiTitle: 'OpenAI API key',
    providerOpenAiDesc:
        'Put your own OpenAI API key in the PC window. The cost is '
        'on your key.',
    providerAntigravityTitle: 'Antigravity CLI (optional)',
    providerAntigravityDesc:
        'If the Antigravity CLI (agy) is on the PC, the app can ask '
        'it for help with text commands.',
    providerLocalTitle: 'Ollama local model (runs on the PC)',
    providerLocalDesc:
        'The model runs on the PC itself, so commands stay on the '
        'PC. Speed depends on the PC\'s power (RAM/GPU). Install '
        'Ollama on the PC and download a model there.',
    aboutTitle: 'About',
    versionLabel: 'Version',
    doneOk: 'Done.',
    doneFail: 'That did not work.',
    moreCommandsTitle: 'More commands',
    chipTimer10: 'Timer 10 min',
    chipTimerList: 'Timer list',
    chipUndo: 'Undo',
    chipNextTab: 'Next tab',
    chipPreviousTab: 'Previous tab',
    chipNewTab: 'New tab',
    chipZoomIn: 'Zoom in',
    chipZoomOut: 'Zoom out',
    chipZoomReset: 'Zoom reset',
    chipUsage: 'Usage today',
    chipShowMeWhere: 'Show me where',
    cmdTimer10: 'set a timer for 10 minutes',
    cmdTimerList: 'timer list',
    cmdUndo: 'undo',
    cmdNextTab: 'next tab',
    cmdPreviousTab: 'previous tab',
    cmdNewTab: 'new tab',
    cmdZoomIn: 'zoom in',
    cmdZoomOut: 'zoom out',
    cmdZoomReset: 'zoom reset',
    cmdUsage: 'usage',
    showMeWhereTemplate: 'Show me where {target} is',
    showMeWhereTitle: 'What should I point to?',
    showMeWhereBody:
        'The PC will not click. It marks the place on the live screen.',
    showMeWhereFieldHint: 'For example: the Save button',
    helpTitle: 'All commands',
    helpNote: 'Tap a command and its example goes in the box above. Edit it, then send.',
    catalogFromPcTemplate: 'This list came from your PC ({count} commands).',
    catalogBuiltInTemplate: 'The PC did not send its list, so this is the list built into the app ({count} commands).',
    pausedTitle: 'Paused',
    resumeButton: 'Resume',
    pauseButton: 'Pause',
    redirectButton: 'Change task',
    redirectTitle: 'What should it do instead?',
    redirectHint: 'For example: Close Chrome and open Notepad',
    redirectedTemplate: 'Task changed: {goal}',
    stepsTitle: 'Steps so far',
    stopShort: 'Stop',
    noticeTitle: 'News from your PC',
    questionNoticeTitle: 'Your PC has a question',
    timerNoticeTitle: 'Timer finished',
    dismissButton: 'Dismiss',
    markedTemplate: 'Marked: {label}',
    viewLiveButton: 'View live screen',
    clearMarkButton: 'Clear mark',
    pcSettingsTitle: 'PC settings',
    pcSettingsNote: 'Changes here are sent to your PC. The same settings are in the PC window.',
    privateModeTitle: 'Private mode',
    privateModeDesc: 'When on, screenshots never leave the PC. Only on-PC AI and built-in commands run.',
    voiceReplyTitle: 'Voice reply',
    voiceReplyDesc: 'When a task finishes, the PC says the result out loud.',
    annotateOnlyTitle: 'Show me, do not click',
    annotateOnlyDesc: 'When on, the PC marks the place instead of clicking it.',
    pauseOnInputTitle: 'Pause when I use the PC',
    pauseOnInputDesc: 'If you grab the mouse or keyboard mid-task, the PC pauses and continues when you let go.',
    autonomyTitle: 'Ask before acting',
    autonomyRisky: 'Ask only when risky',
    autonomyRiskyDesc: 'Ordinary work runs by itself. Risky work like lock or delete asks first.',
    autonomyEvery: 'Ask before every action',
    autonomyEveryDesc: 'Anything that changes something asks for your permission first, every time.',
    autonomyNever: 'Ask only before destructive work',
    autonomyNeverDesc: 'Most work runs without asking. Destructive work like delete or shutdown still asks.',
    customInstructionsTitle: 'Your standing rules',
    customInstructionsHint: 'For example: always open email in Chrome',
    saveButton: 'Save',
    settingsSavedPhoneOnly: 'Saved on this phone. The PC has not accepted settings yet. Update the PC app and try again.',
    settingsSentToPc: 'Sent to your PC.',
    settingsFromPc: 'Settings came from your PC.',
    usageTitle: 'Usage today',
    usageTodayTemplate: 'Today: {commands} commands, {sessions} live sessions.',
    usageUnknown: 'The PC has not sent today\'s usage yet.',
    refreshButton: 'Refresh',
    pauseNotSupported: 'The PC app did not accept that. Update the PC app and try again, or tap Stop.',
    settingsNotAccepted:
        'The PC did not accept that setting. It is saved on this phone.',
  );
}
