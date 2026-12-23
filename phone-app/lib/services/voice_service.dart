/// কথা বলে command দেওয়ার interface।
///
/// আসল কাজটা phone-এর নিজের speech recognition করে (speech_to_text
/// package দিয়ে)। Mic permission না থাকলে বা phone-এ voice service
/// না থাকলে [init] false ফেরত দেয়, আর app সেটা সৎভাবে জানিয়ে দেয় —
/// ভুয়া শোনার ভান করে না।
library;

import 'package:speech_to_text/speech_to_text.dart';

abstract interface class VoiceService {
  bool get isListening;

  /// Voice চালু করা যায় কিনা দেখা। প্রথমবার mic permission চাইবে।
  /// চালু করা গেলে true, না গেলে false।
  Future<bool> init();

  /// শোনা শুরু করা। [localeId] যেমন 'bn_BD' বা 'en_US'।
  /// ওই ভাষা phone-এ না থাকলে phone-এর নিজের ভাষায় শুনবে আর
  /// ফেরত দেবে null, যাতে app ব্যবহারকারীকে সেটা জানাতে পারে।
  /// ঠিক ভাষায় শুনতে পারলে সেই localeId-টাই ফেরত দেবে।
  Future<String?> start({
    required String localeId,
    required void Function(String words, bool isFinal) onWords,
    required void Function() onDone,
  });

  Future<void> stop();
}

class SpeechVoiceService implements VoiceService {
  final SpeechToText _speech = SpeechToText();
  bool _ready = false;

  /// শোনা শেষ হলে কাকে জানাতে হবে। Phone নিজে থামিয়ে দিলেও
  /// (কথা না পেলে বা ভুল হলে) app যেন আটকে না থাকে।
  void Function()? _pendingDone;

  @override
  bool get isListening => _speech.isListening;

  @override
  Future<bool> init() async {
    if (_ready) return true;
    try {
      _ready = await _speech.initialize(
        onError: (_) => _pendingDone?.call(),
        onStatus: (status) {
          // 'notListening' comes before the last words; 'done' after.
          if (status == 'done') {
            _pendingDone?.call();
          }
        },
      );
    } catch (_) {
      _ready = false;
    }
    return _ready;
  }

  @override
  Future<String?> start({
    required String localeId,
    required void Function(String words, bool isFinal) onWords,
    required void Function() onDone,
  }) async {
    if (!_ready && !await init()) {
      onDone();
      return null;
    }
    _pendingDone = onDone;

    // চাওয়া ভাষাটা এই phone-এ সত্যিই আছে কিনা আগে দেখে নেওয়া।
    String? useLocale;
    try {
      final locales = await _speech.locales();
      final wanted = localeId.replaceAll('_', '-').toLowerCase();
      for (final locale in locales) {
        final id = locale.localeId.replaceAll('_', '-').toLowerCase();
        if (id == wanted || id.startsWith('${wanted.split('-').first}-')) {
          useLocale = locale.localeId;
          break;
        }
      }
    } catch (_) {
      useLocale = null;
    }

    await _speech.listen(
      onResult: (result) {
        onWords(result.recognizedWords, result.finalResult);
        if (result.finalResult) onDone();
      },
      listenOptions: SpeechListenOptions(
        localeId: useLocale,
        partialResults: true,
        cancelOnError: true,
        listenFor: const Duration(seconds: 30),
        pauseFor: const Duration(seconds: 4),
      ),
    );
    return useLocale;
  }

  @override
  Future<void> stop() async {
    try {
      await _speech.stop();
    } catch (_) {
      // থামাতে গিয়ে ভুল হলেও app আটকে থাকবে না।
    }
  }
}
