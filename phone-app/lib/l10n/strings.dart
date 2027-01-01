/// Every word the app itself writes, in English and in Bangla.
///
/// The Bangla is the way people talk, with the English words they use
/// anyway (connect, screen, file, button). Not a translation: when a
/// line changes, say it again in Bangla, do not convert it.
library;

import '../state/command_delivery.dart' show SendResult;

enum AppLanguage {
  bangla('bn', 'বাংলা'),
  english('en', 'English');

  const AppLanguage(this.code, this.ownName);

  final String code;
  final String ownName;

  /// Null for anything else: then the phone's own language decides.
  static AppLanguage? fromCode(String? code) => switch (code) {
    'bn' => bangla,
    'en' => english,
    _ => null,
  };
}

class AppStrings {
  const AppStrings._(this._bn);

  static const bangla = AppStrings._(true);
  static const english = AppStrings._(false);

  static AppStrings of(AppLanguage language) =>
      language == AppLanguage.bangla ? bangla : english;

  final bool _bn;
  bool get isBangla => _bn;

  String _t(String en, String bn) => _bn ? bn : en;

  // --- Everywhere ---
  String get tabTalk => _t('Talk', 'কথা');
  String get tabScreen => _t('Screen', 'Screen');
  String get tabSettings => _t('Settings', 'Settings');
  String get cancel => _t('Cancel', 'থাক');
  String get close => _t('Close', 'বন্ধ করুন');
  String get no => _t('No', 'না');
  String get yes => _t('Yes', 'হ্যাঁ');
  String get save => _t('Save', 'Save করুন');
  String get delete => _t('Delete', 'মুছে দিন');
  String get stop => _t('Stop', 'থামান');
  String get stopEverything => _t('Stop everything', 'সব থামান');
  String get stopSent => _t('Told the PC to stop.', 'PC-কে থামতে বলেছি।');
  String get done => _t('Done.', 'হয়ে গেছে।');
  String get didNotWork => _t('That did not work.', 'কাজটা হলো না।');

  // --- The connection ---
  String get connected => _t('Connected', 'Connect আছে');
  String get connecting => _t('Connecting…', 'Connect হচ্ছে…');
  String get reconnecting =>
      _t('Connecting again…', 'আবার connect করার চেষ্টা করছি…');
  String get disconnected => _t('Not connected', 'Connect নেই');
  String get pcOffline =>
      _t('The PC is off or asleep', 'PC বন্ধ বা ঘুমিয়ে আছে');
  String get pcOfflineNote => _t(
    'It connects by itself when the PC is back.',
    'PC চালু হলেই নিজে নিজে connect হয়ে যাবে।',
  );
  String get sleeping => _t('The PC is asleep', 'PC ঘুমিয়ে আছে');
  String get locked => _t('The PC is locked', 'PC lock করা');
  String get lockedNote => _t(
    'Unlock it at the PC first. Until then it cannot open or click anything.',
    'আগে PC-তে গিয়ে unlock করুন। তার আগে কিছু খোলা বা click করা যাবে না।',
  );
  String get overWifi => _t('same Wi-Fi', 'একই Wi-Fi');
  String get overRelay => _t('through the internet', 'internet দিয়ে');
  String get connectFirst =>
      _t('Connect to the PC first.', 'আগে PC-র সাথে connect করুন।');
  String get waitNote => _t(
    'What you send now goes out once the PC is back.',
    'এখন যা পাঠাবেন, connect হলেই চলে যাবে।',
  );
  String get reconnect => _t('Connect again', 'আবার connect করুন');
  String get disconnect => _t('Disconnect', 'Connection কেটে দিন');
  String get wakePc => _t('Wake the PC', 'PC জাগান');
  String get wakeSent => _t(
    'Wake signal sent. A PC that allows it is up in about half a minute.',
    'জাগার signal পাঠিয়েছি। PC-তে চালু করা থাকলে আধা মিনিটে জেগে উঠবে।',
  );
  String get wakeOnlyWifi => _t(
    'Waking works only when the phone is on the same Wi-Fi as the PC.',
    'Phone আর PC একই Wi-Fi-তে থাকলে তবেই এখান থেকে জাগানো যায়।',
  );
  String get wrongCode => _t(
    'The code on the PC has changed. Remove this PC and scan the QR code again.',
    'PC-র code বদলে গেছে। এই PC-টা বাদ দিয়ে QR code আবার scan করুন।',
  );
  String get voiceLost =>
      _t('The connection to the PC was lost.', 'PC-র connection কেটে গেছে।');
  String get addressLabel => _t('Address', 'Address');

  // --- Sending something to do ---
  String get waitingToSend => _t(
    'No connection right now. It goes out as soon as the PC is back.',
    'এখন connection নেই। Connect হলেই পাঠিয়ে দেব।',
  );
  String get keptForPc => _t(
    'The PC is off. It will do this if it is back within 15 minutes.',
    'PC বন্ধ। 15 মিনিটের মধ্যে চালু হলে কাজটা করে দেবে।',
  );
  String notDelivered(String command) =>
      _t('Did not reach the PC: $command', 'PC পর্যন্ত যায়নি: $command');
  String get sent => _t('Sent.', 'পাঠিয়েছি।');

  String sendResult(SendResult result) => switch (result) {
    SendResult.sent => sent,
    SendResult.waiting => waitingToSend,
    SendResult.kept => keptForPc,
    SendResult.notConnected => connectFirst,
  };

  // --- Pairing ---
  String get pairTitle =>
      _t('Connect to your PC', 'আপনার PC-র সাথে connect করুন');
  String get pairIntro => _t(
    'Open SayDesk on the PC and go to Phone. Scan the QR code you see there.',
    'PC-তে SayDesk খুলে Phone-এ যান। ওখানে যে QR code দেখবেন, সেটা scan করুন।',
  );
  String get scanQr => _t('Scan the QR code', 'QR code scan করুন');
  String get orManual => _t('Type it in instead', 'Scan না করে লিখে দিন');
  String get sameWifi => _t('Same Wi-Fi', 'একই Wi-Fi');
  String get fromAnywhere => _t('From anywhere', 'যেকোনো জায়গা থেকে');
  String get hostLabel => _t('IP address of the PC', 'PC-র IP address');
  String get hostHelper => _t(
    'It is under the QR code on the PC.',
    'PC-তে QR code-এর নিচেই লেখা আছে।',
  );
  String get hostEmpty => _t(
    'Type the IP address first. It is under the QR code on the PC.',
    'আগে IP address লিখুন। PC-তে QR code-এর নিচেই লেখা আছে।',
  );
  String get hostInvalid => _t(
    'This is not an IP address. It looks like 192.168.0.130.',
    'এটা IP address-এর মতো না। দেখতে এমন হবে: 192.168.0.130',
  );
  String get portLabel => _t('Port', 'Port');
  String get badPort =>
      _t('A number from 1 to 65535.', '1 থেকে 65535-এর মধ্যে একটা সংখ্যা।');
  String get codeLabel => _t('Pairing code', 'Pairing code');
  String get codeHelper => _t(
    'The code on the PC. The dashes are not needed.',
    'PC-তে যে code দেখাচ্ছে। মাঝের dash না দিলেও চলবে।',
  );
  String get codeEmpty =>
      _t('Type the code from the PC first.', 'আগে PC-র code-টা লিখুন।');
  String get relayUrlLabel => _t('Relay address', 'Relay address');
  String get relayUrlHelper => _t(
    'It is on the Phone page of SayDesk on the PC.',
    'PC-র SayDesk-এ Phone page-এ পাবেন।',
  );
  String get relayUrlEmpty =>
      _t('Type the relay address first.', 'আগে relay address লিখুন।');
  String get relayUrlInvalid => _t(
    'This is not a web address. It begins with https://',
    'এটা web address-এর মতো না। শুরুতে https:// থাকবে।',
  );
  String get connect => _t('Connect', 'Connect করুন');
  String get connectFailed => _t(
    'The PC did not answer. Is SayDesk open on it, and are both on the same Wi-Fi?',
    'PC থেকে সাড়া পেলাম না। PC-তে SayDesk খোলা আছে তো? দুটো একই Wi-Fi-তে আছে?',
  );
  String get codeDidNotMatch => _t(
    'The code did not match. Use the one the PC shows now.',
    'Code মেলেনি। PC-তে এখন যেটা দেখাচ্ছে সেটা দিন।',
  );
  String get noRelay => _t(
    'There is no relay address, so the phone can reach the PC only on the same Wi-Fi.',
    'Relay address দেওয়া নেই। তাই একই Wi-Fi ছাড়া PC-কে পাওয়া যাবে না।',
  );
  String get pcOfflinePair => _t(
    'The internet way works, but SayDesk is not open on the PC. Open it and try again.',
    'Internet ঠিক আছে, কিন্তু PC-তে SayDesk খোলা নেই। খুলে আবার চেষ্টা করুন।',
  );
  String get qrInvalid => _t(
    'That is not a SayDesk code. Scan the one on the PC.',
    'এটা SayDesk-এর code না। PC-তে যেটা দেখাচ্ছে সেটা scan করুন।',
  );
  String get qrHint => _t(
    'Point the camera at the QR code on the PC.',
    'PC-র QR code-টার দিকে camera ধরুন।',
  );
  String get cameraNeeded => _t(
    'The camera is not allowed. Allow it in the phone settings, or go back and type the code.',
    'Camera-র permission নেই। Phone-এর settings থেকে দিন, না হলে পেছনে গিয়ে code লিখে দিন।',
  );

  // --- Talk ---
  String get talkTitle =>
      _t('What should the PC do?', 'PC-কে দিয়ে কী করাবেন?');
  String get talkEmpty => _t(
    'Say it or type it, in Bangla or English. For example:',
    'মুখে বলুন বা লিখে দিন, বাংলা English যেটা ইচ্ছা। যেমন:',
  );
  List<String> get examples => _bn
      ? const [
          'Chrome খুলে YouTube-এ যাও',
          'Volume 30 করে দাও',
          'কাল সকাল 9টায় meeting-এর কথা মনে করিয়ে দিও',
          'Downloads folder-টা খোলো',
        ]
      : const [
          'Open Chrome and go to YouTube',
          'Set the volume to 30',
          'Remind me about the meeting tomorrow at 9 am',
          'Open the Downloads folder',
        ];
  String get composerHint => _t('Type something to do', 'কী করতে হবে লিখুন');
  String get send => _t('Send', 'পাঠান');
  String get talk => _t('Talk', 'কথা বলুন');
  String get stopTalking => _t('Stop talking', 'কথা শেষ');
  String get gettingReady =>
      _t('Getting ready to listen…', 'শোনার জন্য ready হচ্ছি…');
  String get listening =>
      _t('Listening. Say what to do.', 'শুনছি। কী করতে হবে বলুন।');
  String get voiceReady =>
      _t('Voice is on. Speak now.', 'Voice চালু। এবার বলুন।');
  String youSaid(String text) => _t('You: $text', 'আপনি: $text');
  String get heardNothing => _t(
    'I did not hear any words. Tap the microphone and try again.',
    'কিছু শুনতে পাইনি। Mic-এ চাপ দিয়ে আবার বলুন।',
  );
  String heardPart(String text) => _t(
    'I heard only a part: "$text". Say it again.',
    'পুরোটা শুনতে পাইনি, শুধু “$text”। আরেকবার বলুন।',
  );
  String get voiceNotStarted => _t(
    'Voice did not start on the PC. Check the Gemini key on its AI page.',
    'PC-তে voice চালু হয়নি। PC-র AI page-এ Gemini key ঠিক আছে কিনা দেখুন।',
  );
  String get voiceUnavailable => _t(
    'This phone cannot listen now. Check the microphone permission, or type instead.',
    'এই phone-এ এখন শোনা যাচ্ছে না। Mic-এর permission আছে কিনা দেখুন, না হলে লিখে দিন।',
  );
  String get noBanglaSpeech => _t(
    'This phone has no Bangla speech, so it listens in its own language.',
    'এই phone-এ বাংলা শোনার ব্যবস্থা নেই, তাই phone-এর নিজের ভাষায় শুনছি।',
  );
  String get tryOneOfThese => _t('Did you mean:', 'এর মধ্যে কোনটা?');

  // The row of buttons over the text box.
  String get screenshot => _t('Screenshot', 'Screenshot');
  String get volumeDown => _t('Volume down', 'Volume কমান');
  String get volumeUp => _t('Volume up', 'Volume বাড়ান');
  String get soundOff => _t('Sound off', 'Sound বন্ধ');
  String get mute => _t('Mute', 'Mute');
  String get unmute => _t('Unmute', 'Unmute');
  String get mutedNow => _t(
    'You are muted. SayDesk hears nothing until you press Unmute.',
    'Mute করা আছে। Unmute চাপার আগে SayDesk কিছু শুনবে না।',
  );
  String get undo => _t('Undo', 'আগের মতো করুন');
  String get allCommands => _t('All commands', 'সব command');
  String get ownButtons => _t('Your buttons', 'নিজের button');

  // Sent to the PC as they are; its own command reader knows them.
  String get undoCommand => _t('undo', 'আগের কাজ ফেরত নাও');
  String showMeCommand(String target) =>
      _t('Show me where $target is', '$target কোথায় আছে দেখাও');

  String get searchCommands => _t('Search', 'খুঁজুন');
  String commandsFromPc(int n) => _t(
    '$n commands, straight from your PC.',
    'আপনার PC যা যা পারে, মোট $nটা।',
  );
  String commandsBuiltIn(int n) => _t(
    '$n commands. This is the list in the app; the PC has not sent its own.',
    'মোট $nটা। PC এখনো নিজের list পাঠায়নি, এটা app-এর ভেতরেরটা।',
  );
  String get noCommandFound => _t(
    'Nothing here by that name. You can still ask for it: the AI on the PC may know how.',
    'এই নামে কিছু নেই। তবু বলে দেখুন, PC-র AI হয়তো পারবে।',
  );

  // Own buttons.
  String get buttonsIntro => _t(
    'One tap runs the lines of a button one after the other, without AI.',
    'এক চাপেই লাইনগুলো পরপর চলবে, AI লাগবে না।',
  );
  String get newButton => _t('New button', 'নতুন button');
  String get editButton => _t('Change button', 'Button বদলান');
  String get buttonName => _t('Name', 'নাম');
  String get buttonNameHint => _t('Start work', 'কাজ শুরু');
  String get buttonLines =>
      _t('What it does, one per line', 'কী কী করবে, এক লাইনে একটা');
  String get buttonLinesHint => _t(
    'open chrome\nopen outlook\nset volume to 20',
    'chrome খোলো\noutlook খোলো\nvolume 20 করো',
  );
  String get buttonNeedsBoth => _t(
    'Give it a name and at least one line.',
    'একটা নাম আর অন্তত একটা লাইন দিন।',
  );
  String deleteButton(String name) =>
      _t('Delete “$name”?', '“$name” মুছে দেব?');
  String buttonStopped(String name, String line) =>
      _t('“$name” stopped here: $line', '“$name” এখানে এসে আটকে গেছে: $line');
  String get noButtonsYet => _t('No buttons yet.', 'এখনো কোনো button বানাননি।');

  // --- While the PC works ---
  String get working => _t('Working…', 'কাজ চলছে…');
  String get paused => _t('Paused', 'থেমে আছে');
  String get pausedByYou => _t('Paused by you.', 'আপনি থামিয়ে রেখেছেন।');
  String get pause => _t('Pause', 'একটু থামান');
  String get resume => _t('Resume', 'আবার চালান');
  String get changeTask => _t('Change', 'কাজ বদলান');
  String get changeTaskTitle =>
      _t('What should it do instead?', 'এটার বদলে কী করবে?');
  String get changeTaskHint =>
      _t('Close Chrome and open Notepad', 'Chrome বন্ধ করে Notepad খোলো');
  String taskChanged(String goal) => _t('Now: $goal', 'এখন করবে: $goal');
  String get stepsSoFar => _t('Steps so far', 'এ পর্যন্ত যা হলো');
  String get talkingToPc => _t('Talking to the PC', 'PC-র সাথে কথা চলছে');
  String get pauseNotSupported => _t(
    'This SayDesk on the PC cannot do that yet. Update it, or tap Stop.',
    'PC-র SayDesk পুরনো, এটা পারে না। Update দিন, না হলে থামান চাপুন।',
  );
  String get taskDoneTitle => _t('The PC is done', 'PC-র কাজ শেষ');
  String get taskFailedTitle =>
      _t('The PC could not finish', 'PC কাজটা শেষ করতে পারেনি');

  // --- Questions from the PC ---
  String get confirmTitle => _t('Go ahead?', 'করব?');
  String get confirmFallback => _t(
    'The PC wants to do something that needs your yes.',
    'PC একটা কাজ করতে চায়, আপনি হ্যাঁ বললে তবেই করবে।',
  );
  String get routineTitle => _t('Shall I remember this?', 'এটা মনে রাখব?');
  String get routineFallback => _t(
    'The PC noticed something you do often and can do it by itself.',
    'আপনি একটা কাজ প্রায়ই করেন। চাইলে PC নিজেই করে দিতে পারে।',
  );
  String get allow => _t('Allow', 'হ্যাঁ, করুক');
  String get notNow => _t('Not now', 'এখন না');
  String get questionTitle => _t('One question', 'একটা কথা জানার ছিল');
  String get questionHint => _t('Your answer', 'আপনার উত্তর');
  String get sendAnswer => _t('Answer', 'বলে দিন');
  String get iDontKnow => _t("I don't know", 'জানি না');
  String get questionNotice =>
      _t('Your PC has a question', 'PC আপনার কাছে কিছু জানতে চায়');
  String get newsNotice => _t('From your PC', 'PC থেকে খবর');
  String get timerNotice => _t('Time is up', 'সময় শেষ');

  // --- What to do to the PC ---
  String get lockPc => _t('Lock', 'Lock করুন');
  String get lockTitle => _t('Lock the PC?', 'PC lock করবেন?');
  String get lockBody => _t(
    'You cannot unlock it from the phone. Somebody has to type the PIN at the PC.',
    'Phone থেকে আর unlock করা যাবে না। PC-তে গিয়ে PIN দিতে হবে।',
  );
  String get sleepPc => _t('Sleep', 'ঘুম পাড়ান');
  String get sleepTitle => _t('Put the PC to sleep?', 'PC-কে ঘুম পাড়াবেন?');
  String get sleepBody => _t(
    'The connection ends. You can try to wake it from the phone while on the same Wi-Fi.',
    'Connection কেটে যাবে। একই Wi-Fi-তে থাকলে phone থেকে জাগানোর চেষ্টা করা যাবে।',
  );

  // --- Screen ---
  String get watchLive => _t('Watch live', 'Live দেখুন');
  String get stopWatching => _t('Stop watching', 'দেখা বন্ধ');
  String get screenIntro => _t(
    'See the PC screen here. Tap it to click, hold for a right click.',
    'PC-র screen এখানেই দেখুন। চাপ দিলে click, ধরে রাখলে right click।',
  );
  String get waitingForScreen => _t('The screen is coming…', 'Screen আসছে…');
  String get screenHidden => _t(
    'Something private is open on the PC, so its screen is hidden. Close it and the picture comes back.',
    'PC-তে গোপন কিছু খোলা আছে, তাই screen দেখাচ্ছি না। ওটা বন্ধ করলেই আবার আসবে।',
  );
  String get oldPicture => _t(
    'This picture is old. Wait for a new one, then tap.',
    'ছবিটা আগের। নতুন ছবি আসুক, তারপর চাপুন।',
  );
  String pictureFrom(String time) => _t('Picture from $time', '$time-এর ছবি');
  String get fullScreen => _t('Full screen', 'Full screen');
  String get onePicture => _t('Picture', 'একটা ছবি');
  String get showMe => _t('Show me', 'দেখিয়ে দাও');
  String get showMeTitle => _t('What are you looking for?', 'কী খুঁজছেন?');
  String get showMeBody => _t(
    'SayDesk marks it on the screen. It does not click.',
    'SayDesk screen-এ দাগ দিয়ে দেখিয়ে দেবে, click করবে না।',
  );
  String get showMeHint => _t('the Save button', 'Save button');
  String get quality => _t('Quality', 'Quality');
  String get qualitySaver => _t('Less data', 'কম data');
  String get qualityNormal => _t('Normal', 'Normal');
  String get qualitySmooth => _t('Smoothest', 'সবচেয়ে smooth');
  String marked(String label) =>
      label.isEmpty ? _t('Marked', 'দাগ দেওয়া হয়েছে') : label;
  String get seeIt => _t('See it', 'দেখুন');
  String get clearMark => _t('Clear the mark', 'দাগ মুছুন');
  String get scrollUp => _t('Scroll up', 'উপরে যান');
  String get scrollDown => _t('Scroll down', 'নিচে যান');
  String get resetZoom => _t('Whole screen', 'পুরো screen');

  // Full screen.
  String get leaveFullScreen =>
      _t('Leave full screen', 'Full screen থেকে বের হন');
  String get turnScreen => _t('Turn the screen', 'Screen ঘোরান');
  String get typeAndKeys => _t('Type and keys', 'লেখা আর key');

  String get dragOneFinger => _t('Drag with one finger', 'এক আঙুলে টানা');
  String get dragOn => _t(
    'Drag is on: move a window or mark text with one finger.',
    'এখন এক আঙুলে window সরানো বা লেখা select করা যাবে।',
  );
  String get dragOff =>
      _t('Drag is off: one finger scrolls.', 'এখন এক আঙুলে scroll হবে।');
  String get textOrCommand =>
      _t('Text, or something to do', 'লেখা বা কোনো কাজ');
  String get typeIt => _t('Type it', 'লিখে দাও');
  String get doIt => _t('Do it', 'করে দাও');
  String get selectAll => _t('Select all', 'সব select');
  String get switchApp => _t('Switch app', 'অন্য app');

  // --- Files and clipboard ---
  String get files => _t('Files', 'File');
  String get sendFiles => _t('Send files to the PC', 'PC-তে file পাঠান');
  String get filesIntro => _t(
    'You can also press Share in any app and choose SayDesk. Files from the '
        'PC come here by themselves and are in Downloads.',
    'যে কোনো app-এ Share চেপে SayDesk বাছলেও file চলে যায়। PC থেকে আসা file '
        'নিজেই এখানে চলে আসে, Downloads-এও থাকে।',
  );
  String get noFilesYet => _t('No files yet.', 'এখনো কোনো file নেই।');
  String get clearFiles =>
      _t('Clear the list', 'তালিকা খালি করুন');
  String get waitsForPc => _t('Waits for the PC', 'PC-র অপেক্ষায়');
  String get wentToPc => _t('Sent to the PC.', 'PC-তে গেছে।');
  String get cameFromPc => _t('From the PC.', 'PC থেকে এসেছে।');
  String moreFiles(int count) =>
      _t('All files ($count more)', 'সব file (আরও $countটা)');
  String sendingFile(String name) => _t('Sending $name', '$name যাচ্ছে');
  String gettingFile(String name) => _t('Getting $name', '$name আসছে');
  String fileOnPc(String name) => _t(
    '$name is on the PC, in Downloads.',
    '$name PC-তে চলে গেছে, Downloads folder-এ আছে।',
  );
  String fileOnPhone(String name) => _t(
    '$name is on the phone, in Downloads.',
    '$name phone-এ চলে এসেছে, Downloads-এ আছে।',
  );
  String fileOffered(String name, String size) => _t(
    'The PC sends $name ($size).',
    'PC একটা file পাঠাচ্ছে: $name ($size)।',
  );
  String get saveFile => _t('Save', 'রাখুন');
  String get openFile => _t('Open', 'খুলুন');
  String get noThanks => _t('No thanks', 'লাগবে না');
  String fileFailed(String name) =>
      _t('$name did not get through.', '$name পাঠানো গেল না।');
  String get fileUnreadable =>
      _t('This file cannot be read.', 'File-টা খোলা যাচ্ছে না।');
  String get fileTooLarge =>
      _t('Files up to 4 GB can be sent.', '4 GB-র বড় file পাঠানো যায় না।');
  String get fileNoRoom => _t(
    'The file could not be saved on the phone. Is there room?',
    'File-টা phone-এ রাখা গেল না। জায়গা আছে তো?',
  );
  String get clipboardTitle =>
      _t('Shared copy and paste', 'Copy-paste দুই জায়গায়');
  String get clipboardDesc => _t(
    'Copy on the PC, paste on the phone, and the other way round. Text only.',
    'PC-তে copy করে phone-এ paste, আবার উল্টোটাও। শুধু লেখা।',
  );
  String get fromPcClipboard => _t(
    'Copied on the PC. Paste it here.',
    'PC-তে copy হয়েছে, এখানে paste করতে পারেন।',
  );

  // --- Settings ---
  String get talkingTitle => _t('Talking', 'কথা বলা');
  String get answersTitle => _t('SayDesk answers', 'SayDesk উত্তর দেবে');
  String get answersAloud => _t('Aloud', 'মুখে বলে');
  String get answersWritten => _t('In writing', 'লিখে');
  String get speechLanguage => _t('You speak', 'আপনি বলবেন');
  String get speechLanguageNote => _t(
    'For when the phone itself writes down your words. With a Gemini key on the PC, every language works.',
    'Phone নিজে যখন আপনার কথা লেখে, তখনকার জন্য। PC-তে Gemini key থাকলে সব ভাষাই চলে।',
  );
  String get bubbleTitle => _t('Floating button', 'ভাসমান button');
  String get bubbleOff => _t('Off', 'বন্ধ');
  String get bubbleOn => _t('On, over other apps', 'চালু, সব app-এর উপরে');
  String get bubbleListening =>
      _t('On, always listening', 'চালু, সবসময় শুনছে');

  String get workTitle => _t('How the PC works', 'PC কীভাবে কাজ করবে');
  String get workOffline => _t(
    'Connect to the PC to change these.',
    'এগুলো বদলাতে PC-র সাথে connect থাকতে হবে।',
  );
  String get speedTitle => _t('Speed', 'গতি');
  String get speedCareful => _t('Careful', 'ধীরে');
  String get speedNormal => _t('Normal', 'Normal');
  String get speedFast => _t('Fast', 'দ্রুত');
  String speedNote(String speed) => switch (speed) {
    'careful' => _t(
      'Looks again after every step. Best for important work.',
      'প্রতিবার দেখে নিয়ে তারপর এগোয়। জরুরি কাজে এটাই ভালো।',
    ),
    'fast' => _t(
      'Does several steps in one go. Can miss something now and then.',
      'একসাথে কয়েক ধাপ সেরে ফেলে। মাঝে মাঝে কিছু মিস হতে পারে।',
    ),
    _ => _t('Good for most work.', 'বেশিরভাগ কাজে এটাই যথেষ্ট।'),
  };
  String get askTitle => _t('When it asks you first', 'কখন আগে জিজ্ঞেস করবে');
  String get askRisky => _t('Only for risky work', 'শুধু ঝুঁকির কাজে');
  String get askRiskyDesc => _t(
    'Sending, deleting, paying, locking.',
    'কিছু পাঠানো, মোছা, টাকা দেওয়া, lock করা।',
  );
  String get askEvery => _t('For everything', 'সব কাজেই');
  String get askEveryDesc => _t(
    'Every time something would change.',
    'কিছু বদলাতে গেলেই আগে জিজ্ঞেস করবে।',
  );
  String get askNever => _t('Almost never', 'প্রায় কখনোই না');
  String get askNeverDesc => _t(
    'Only before things that cannot be undone.',
    'শুধু যেটা আর ফেরানো যায় না, সেটার আগে।',
  );
  String get privateTitle => _t('Private mode', 'Private mode');
  String get privateDesc => _t(
    'Nothing from the screen leaves the PC. Only the AI on the PC itself works.',
    'Screen-এর কিছুই PC-র বাইরে যাবে না। শুধু PC-র ভেতরের AI চলবে।',
  );
  String get showOnlyTitle =>
      _t('Show, do not click', 'শুধু দেখাবে, click করবে না');
  String get showOnlyDesc => _t(
    'It marks the place and you click yourself.',
    'জায়গাটা দাগ দিয়ে দেখাবে, click আপনি করবেন।',
  );
  String get pauseOnInputTitle =>
      _t('Wait while I use the PC', 'আমি PC ধরলে থেমে যাবে');
  String get pauseOnInputDesc => _t(
    'It goes on when you let go of the mouse and keyboard.',
    'Mouse keyboard ছেড়ে দিলে আবার শুরু করবে।',
  );
  String get sayResultTitle =>
      _t('PC says the result aloud', 'কাজ শেষে PC মুখে বলবে');
  String get rulesTitle => _t('Your own rules', 'আপনার নিজের নিয়ম');
  String get rulesHint =>
      _t('Always open email in Chrome', 'Email সবসময় Chrome-এ খুলবে');
  String get settingNotTaken => _t(
    'The PC did not take that setting. Update SayDesk on the PC.',
    'PC setting-টা নেয়নি। PC-র SayDesk update দিন।',
  );

  String get sharingTitle => _t('Between phone and PC', 'Phone আর PC-র মধ্যে');
  String get appTitle => _t('This app', 'এই app');
  String get languageTitle => _t('Language', 'ভাষা');
  String get languageOfPhone => _t('Auto', 'Auto');

  String get thisPc => _t('This PC', 'এই PC');
  String get removePc => _t('Remove this PC', 'এই PC বাদ দিন');
  String get removePcTitle => _t('Remove this PC?', 'PC-টা বাদ দেবেন?');
  String get removePcBody => _t(
    'To use it again, scan the QR code on the PC again.',
    'আবার লাগলে PC-র QR code নতুন করে scan করতে হবে।',
  );
  String get usageTitle => _t('Today', 'আজকে');
  String usage(int commands, int talks) => _t(
    '$commands commands, $talks voice talks',
    '$commandsটা command, $talksবার কথা',
  );
  String get usageUnknown => _t('Not known yet', 'এখনো জানা যায়নি');
  String get aiOnPc => _t(
    'The AI and its keys are set up on the PC. No key is kept on this phone.',
    'AI আর তার key সব PC-তেই থাকে। Phone-এ কোনো key রাখা হয় না।',
  );
  String get version => _t('Version', 'Version');

  // --- Floating button page ---
  String get bubbleIntro => _t(
    'A small button over all your apps. Tap it and talk to the PC; hold it to stop the PC.',
    'সব app-এর উপরে ছোট একটা button থাকবে। চাপ দিয়ে PC-র সাথে কথা বলুন, ধরে রাখলে PC থেমে যাবে।',
  );
  String get bubbleAndroidOnly =>
      _t('This works on Android phones only.', 'এটা শুধু Android phone-এ চলে।');
  String get bubbleShow => _t('Show the button', 'Button দেখাবে');
  String get bubbleNeedsOverlay => _t(
    'Allow “Display over other apps” below first.',
    'আগে নিচের “Display over other apps” চালু করুন।',
  );
  String get alwaysTitle => _t('Always listening', 'সবসময় শুনবে');
  String get alwaysDesc => _t(
    'Just start talking, no tap needed. A TV or other people can set it off too.',
    'চাপ দিতে হবে না, কথা বললেই শুরু হবে। TV বা অন্য কারো কথাতেও চালু হয়ে যেতে পারে।',
  );
  String get alwaysNeeds => _t(
    'Needs the microphone and “Display over other apps”. After the phone restarts, turn it on here again.',
    'Mic আর “Display over other apps” দুটোর permission লাগবে। Phone restart দিলে এখানে এসে আবার চালু করতে হবে।',
  );
  String get notchTitle =>
      _t('Keep it below the camera', 'Camera-র নিচে থাকবে');
  String get notchDesc => _t(
    'So it never covers the green microphone dot.',
    'তাহলে mic-এর সবুজ dot কখনো ঢাকা পড়বে না।',
  );
  String get permissionsTitle =>
      _t('What the phone must allow', 'যে permission লাগবে');
  String get overlayPermission =>
      _t('Display over other apps', 'Display over other apps');
  String get overlayWhy => _t(
    'For the button. Find SayDesk in the list that opens and turn it on.',
    'Button দেখানোর জন্য। যে list খুলবে, ওখানে SayDesk খুঁজে চালু করুন।',
  );
  String get micPermission => _t('Microphone', 'Microphone');
  String get micWhy => _t(
    'To hear you. Android shows a green dot while it is on.',
    'আপনার কথা শোনার জন্য। চালু থাকলে Android উপরে সবুজ dot দেখায়।',
  );
  String get notificationPermission => _t('Notifications', 'Notification');
  String get notificationWhy => _t(
    'For questions, timers and finished work while another app is open.',
    'অন্য app-এ থাকলেও PC-র প্রশ্ন, timer আর কাজ শেষের খবর পাবেন।',
  );
  String get allowed => _t('Allowed', 'দেওয়া আছে');
  String get allowIt => _t('Allow', 'Permission দিন');
  String get openPhoneSettings => _t('Open settings', 'Settings খুলুন');
  String get noPopup => _t(
    'No pop-up? Then allow it in the phone settings.',
    'কোনো popup আসেনি? তাহলে phone-এর settings থেকে দিন।',
  );
  String get privacyTitle =>
      _t('Where your voice goes', 'আপনার কথা কোথায় যায়');
  String get privacyBody => _t(
    'While it only waits, the sound stays on the phone and is thrown away. '
        'During a talk it goes to your PC, and from there to Google Gemini. '
        'Always listening uses about 2 to 5 percent of the battery per hour.',
    'শুধু অপেক্ষা করার সময় শব্দ phone-এই থাকে, সাথে সাথে মুছেও যায়। '
        'কথা শুরু হলে সেটা আপনার PC-তে যায়, সেখান থেকে Google Gemini-তে। '
        'সবসময় শুনলে ঘণ্টায় 2 থেকে 5 শতাংশ battery যায়।',
  );
}
