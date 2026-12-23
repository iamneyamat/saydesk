/// Pairing screen আর quick button-এর সাবধান-করা dialog যাচাই করা:
/// QR সবার আগে, port আগে থেকে বসানো, ভুল হলে কোন ঘরে কী ভুল সেটা
/// বলা, আর lock/sleep-এর আগে অনুমতি চাওয়া।
library;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:remote_pc_agent/l10n/strings.dart';
import 'package:remote_pc_agent/screens/command_tab.dart';
import 'package:remote_pc_agent/screens/pairing_screen.dart';
import 'package:remote_pc_agent/state/app_controller.dart';

void main() {
  final s = AppStrings.english; // UI is English only

  Future<AppController> pumpPairing(WidgetTester tester) async {
    tester.view.physicalSize = const Size(1080, 2600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final controller = AppController();
    addTearDown(controller.dispose);
    await tester.pumpWidget(
      MaterialApp(home: PairingScreen(controller: controller)),
    );
    await tester.pump();
    return controller;
  }

  testWidgets('QR scan সবার আগে, port আগে থেকে 8765 বসানো, helper লেখা আছে', (
    tester,
  ) async {
    await pumpPairing(tester);

    expect(find.text(s.qrEasiest), findsOneWidget);
    expect(find.text(s.hostHelper), findsOneWidget);
    expect(find.text(s.codeHelper), findsOneWidget);
    expect(find.text(s.portHelper), findsOneWidget);

    // QR-এর কথা manual ঘরগুলোর উপরে।
    final qrY = tester.getTopLeft(find.text(s.qrEasiest)).dy;
    final hostY = tester.getTopLeft(find.text(s.hostLabel)).dy;
    expect(qrY, lessThan(hostY));

    final portField = tester.widget<TextField>(
      find.ancestor(
        of: find.text(s.portLabel),
        matching: find.byType(TextField),
      ),
    );
    expect(portField.controller!.text, '8765');
  });

  testWidgets('খালি ঘরে connect চাপলে কোন ঘরে কী খালি সেটা বলে', (
    tester,
  ) async {
    await pumpPairing(tester);

    await tester.tap(find.text(s.connectButton));
    await tester.pump();

    expect(find.text(s.hostEmpty), findsOneWidget);
    expect(find.text(s.codeEmpty), findsOneWidget);
  });

  testWidgets('IP-র ফরম্যাট ভুল হলে সেটাই বলে, connect চেষ্টা করে না', (
    tester,
  ) async {
    await pumpPairing(tester);

    final fields = find.byType(TextField);
    await tester.enterText(fields.at(0), '192.168.0.999');
    await tester.enterText(fields.at(1), '123456');
    await tester.tap(find.text(s.connectButton));
    await tester.pump();

    expect(find.text(s.hostInvalid), findsOneWidget);
    expect(find.text(s.connectFailed), findsNothing);
  });

  Future<void> pumpCommandTab(WidgetTester tester) async {
    tester.view.physicalSize = const Size(1080, 2600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final controller = AppController();
    addTearDown(controller.dispose);
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(body: CommandTab(controller: controller)),
      ),
    );
    await tester.pump();
  }

  testWidgets('Lock চাপলে আগে সাবধান করে, না বললে কিছু পাঠায় না', (
    tester,
  ) async {
    await pumpCommandTab(tester);

    await tester.tap(find.text(s.lockPc));
    await tester.pumpAndSettle();

    expect(find.text(s.lockConfirmTitle), findsOneWidget);
    expect(find.text(s.lockConfirmBody), findsOneWidget);
    expect(find.text(s.noButton), findsOneWidget);
    expect(find.text(s.yesLock), findsOneWidget);

    await tester.tap(find.text(s.noButton));
    await tester.pumpAndSettle();
    expect(find.text(s.lockConfirmBody), findsNothing);
  });

  testWidgets('Sleep চাপলেও সাবধান করে: phone দিয়ে জাগানো যায় না', (
    tester,
  ) async {
    await pumpCommandTab(tester);

    await tester.tap(find.text(s.sleepPc));
    await tester.pumpAndSettle();

    expect(find.text(s.sleepConfirmBody), findsOneWidget);
    expect(
      s.sleepConfirmBody.contains('cannot wake it from your phone'),
      isTrue,
    );

    await tester.tap(find.text(s.noButton));
    await tester.pumpAndSettle();
    expect(find.text(s.sleepConfirmBody), findsNothing);
  });
}
