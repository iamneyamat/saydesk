/// The app's own words, read from their source: every line is there in
/// both languages, the Bangla is the spoken kind, and no screen writes
/// words of its own.
library;

import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:remote_pc_agent/l10n/strings.dart';
import 'package:remote_pc_agent/state/app_controller.dart';

String _source(String path) =>
    File(path).readAsStringSync().replaceAll('\r\n', '\n');

/// The texts inside quotes, without comments.
Iterable<String> _quoted(String source) sync* {
  final code = source
      .split('\n')
      .where((line) => !line.trimLeft().startsWith('//'))
      .join('\n');
  for (final m in RegExp(
    r"'((?:[^'\\\n]|\\.)*)'"
    r'|"((?:[^"\\\n]|\\.)*)"',
  ).allMatches(code)) {
    yield m[1] ?? m[2]!;
  }
}

final _bangla = RegExp('[\u0980-\u09FF]');

void main() {
  final texts = _quoted(_source('lib/l10n/strings.dart')).toList();

  test('there is something to check, and no text is empty', () {
    expect(texts.length, greaterThan(300));
    expect(texts.where(_bangla.hasMatch).length, greaterThan(150));
    expect(texts.where((t) => t.trim().isEmpty && t != ' '), isEmpty);
  });

  test('the Bangla is how people talk', () {
    // Words nobody says to a phone, or that the owner does not want.
    const never = [
      'রোজ', 'কুড়ি', 'বোতাম', 'অনুগ্রহ', 'দয়া করে', 'সফলভাবে', //
      'ব্যর্থ', 'সংযোগ', 'সেটিংস', 'নির্বাচন', 'প্রদান', 'সম্পন্ন',
      'উপলব্ধ', 'অনুমতি', 'কম্পিউটার', 'স্ক্রিন', 'ফাইল',
    ];
    for (final text in texts) {
      for (final word in never) {
        expect(text.contains(word), isFalse, reason: '"$word" in: $text');
      }
      // Digits the way phones and prices show them today.
      expect(RegExp('[০-৯]').hasMatch(text), isFalse, reason: text);
      expect(text.contains('—'), isFalse, reason: text);
    }
  });

  test('Bangla and English are different texts for whole sentences', () {
    const en = AppStrings.english;
    const bn = AppStrings.bangla;
    for (final (a, b) in [
      (en.pairIntro, bn.pairIntro),
      (en.lockBody, bn.lockBody),
      (en.privacyBody, bn.privacyBody),
      (en.fileOnPc('a.pdf'), bn.fileOnPc('a.pdf')),
      (en.usage(3, 1), bn.usage(3, 1)),
      (en.speedNote('fast'), bn.speedNote('fast')),
      for (final result in SendResult.values)
        (en.sendResult(result), bn.sendResult(result)),
    ]) {
      expect(_bangla.hasMatch(a), isFalse, reason: a);
      expect(_bangla.hasMatch(b), isTrue, reason: b);
    }
    expect(bn.fileOnPc('a.pdf'), contains('a.pdf'));
    expect(bn.examples.length, en.examples.length);
  });

  test('no screen has words that are only in one language', () {
    final sentence = RegExp(r'[A-Za-z]{3,} [A-Za-z]{2,}|[\u0980-\u09FF]');
    for (final folder in ['lib/screens', 'lib/widgets', 'lib/state']) {
      for (final file in Directory(folder).listSync().whereType<File>()) {
        for (final text in _quoted(_source(file.path))) {
          if (text.contains('.dart')) continue;
          // Words of the PC that the app looks for, not its own.
          if (text == 'Looking at the screen') continue;
          if (text == 'Screen দেখছি') continue;
          expect(
            sentence.hasMatch(text),
            isFalse,
            reason: '${file.path}: "$text" belongs in strings.dart',
          );
        }
      }
    }
  });

  test('the language is the chosen one, else the one of the phone', () {
    expect(AppLanguage.fromCode('bn'), AppLanguage.bangla);
    expect(AppLanguage.fromCode('en'), AppLanguage.english);
    expect(AppLanguage.fromCode(null), isNull);
    expect(AppLanguage.fromCode('fr'), isNull);
    expect(AppStrings.of(AppLanguage.bangla).yes, 'হ্যাঁ');
    expect(AppStrings.of(AppLanguage.english).yes, 'Yes');
  });
}
