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
  int _generation = 0;

  void _finish() {
    final done = _pendingDone;
    _pendingDone = null;
    done?.call();
  }

  @override
  bool get isListening => _speech.isListening;

  @override
  Future<bool> init() async {
    if (_ready) return true;
    try {
      _ready = await _speech.initialize(
        onError: (_) => _finish(),
        onStatus: (status) {
          // 'notListening' comes before the last words; 'done' after.
          if (status == 'done') {
            _finish();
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
    final generation = ++_generation;
    final ready = _ready || await init();
    if (generation != _generation) return null;
    if (!ready) {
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

    if (generation != _generation || _pendingDone == null) return null;
    try {
      await _speech.listen(
        onResult: (result) {
          if (generation != _generation || _pendingDone == null) return;
          onWords(result.recognizedWords, result.finalResult);
          if (result.finalResult && generation == _generation) _finish();
        },
        listenOptions: SpeechListenOptions(
          localeId: useLocale,
          partialResults: true,
          cancelOnError: true,
          listenFor: const Duration(seconds: 90),
          pauseFor: const Duration(seconds: 6),
        ),
      );
    } catch (_) {
      if (generation == _generation) _finish();
      return null;
    }
    if (generation != _generation && _pendingDone == null) {
      await stop();
      return null;
    }
    return useLocale;
  }

  @override
  Future<void> stop() async {
    _generation++;
    final done = _pendingDone;
    _pendingDone = null;
    if (done == null && !_speech.isListening) return;
    try {
      await _speech.cancel();
    } catch (_) {
      // থামাতে গিয়ে ভুল হলেও app আটকে থাকবে না।
    } finally {
      done?.call();
    }
  }
}
