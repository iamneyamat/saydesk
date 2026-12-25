import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:remote_pc_agent/protocol.dart';

void main() {
  test('Settings shows the version the APK is built with', () {
    final line = File('pubspec.yaml')
        .readAsLinesSync()
        .firstWhere((l) => l.startsWith('version:'));
    expect(line.split(':')[1].trim().split('+').first, appVersion);
  });
}
