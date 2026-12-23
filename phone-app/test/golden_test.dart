/// Golden screenshot harness for the phone UI.
///
/// Renders the main screens at a phone size so design changes can
/// be reviewed without a device:
///   flutter test test/golden_test.dart --update-goldens
/// writes PNGs to test/goldens/. Without --update-goldens it
/// compares against them (small pixel differences fail).
///
/// Real Roboto is loaded from the Flutter SDK cache when present,
/// so text renders as text instead of test-font blocks. On a
/// machine without that cache the goldens still run, just uglier —
/// regenerate them where the font exists before judging design.
///
/// The pictures are made on Windows. Linux draws letters a little
/// differently, so GitHub Actions leaves this file out
/// (`flutter test --exclude-tags golden`).
@Tags(['golden'])
library;

import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:remote_pc_agent/protocol.dart';
import 'package:remote_pc_agent/screens/home_screen.dart';
import 'package:remote_pc_agent/screens/live_full_screen.dart';
import 'package:remote_pc_agent/screens/pairing_screen.dart';
import 'package:remote_pc_agent/screens/voice_setup_screen.dart';
import 'package:remote_pc_agent/state/app_controller.dart';
import 'package:remote_pc_agent/theme/app_theme.dart';

Future<void> _loadRoboto() async {
  final roots = [
    Platform.environment['FLUTTER_ROOT'],
    '${Platform.environment['HOME']}/workspace/.sdks/flutter',
  ].whereType<String>();
  for (final root in roots) {
    final dir = Directory('$root/bin/cache/artifacts/material_fonts');
    if (!dir.existsSync()) continue;
    final icons = FontLoader('MaterialIcons');
    final iconFile = File('${dir.path}/MaterialIcons-Regular.otf');
    if (iconFile.existsSync()) {
      icons.addFont(
        iconFile.readAsBytes().then((b) => ByteData.sublistView(b)),
      );
      await icons.load();
    }
    // Register under both names: theme overrides ask for
    // SayDeskTest, styles without a family fall back to Roboto
    // (e.g. the confirm dialog's red-outline button).
    for (final family in ['SayDeskTest', 'Roboto']) {
      final loader = FontLoader(family);
      for (final name in [
        'Roboto-Regular.ttf',
        'Roboto-Medium.ttf',
        'Roboto-Bold.ttf',
      ]) {
        final file = File('${dir.path}/$name');
        if (file.existsSync()) {
          loader.addFont(
            file.readAsBytes().then((b) => ByteData.sublistView(b)),
          );
        }
      }
      await loader.load();
    }
    return;
  }
}

Future<void> main() async {
  TestWidgetsFlutterBinding.ensureInitialized();
  await _loadRoboto();

  Future<AppController> pumpScreen(
    WidgetTester tester,
    Widget Function(AppController) screen,
  ) async {
    tester.view.physicalSize = const Size(780, 1688);
    tester.view.devicePixelRatio = 2;
    addTearDown(tester.view.reset);
    final controller = AppController();
    addTearDown(controller.dispose);
    await tester.pumpWidget(
      MaterialApp(
        // Force the loaded Roboto family everywhere; M3 label
        // styles otherwise fall back to the block test font.
        theme: SayDeskTheme.dark.copyWith(
          textTheme: SayDeskTheme.dark.textTheme.apply(
            fontFamily: 'SayDeskTest',
          ),
          primaryTextTheme: SayDeskTheme.dark.primaryTextTheme.apply(
            fontFamily: 'SayDeskTest',
          ),
          appBarTheme: SayDeskTheme.dark.appBarTheme.copyWith(
            titleTextStyle: SayDeskTheme.dark.appBarTheme.titleTextStyle
                ?.copyWith(fontFamily: 'SayDeskTest'),
          ),
          segmentedButtonTheme: SegmentedButtonThemeData(
            style: SayDeskTheme.dark.segmentedButtonTheme.style?.copyWith(
              textStyle: const WidgetStatePropertyAll(
                TextStyle(
                  fontFamily: 'SayDeskTest',
                  fontSize: 14,
                  fontWeight: FontWeight.w600,
                ),
              ),
            ),
          ),
          textButtonTheme: TextButtonThemeData(
            style: SayDeskTheme.dark.textButtonTheme.style?.copyWith(
              textStyle: const WidgetStatePropertyAll(
                TextStyle(
                  fontFamily: 'SayDeskTest',
                  fontSize: 14,
                  fontWeight: FontWeight.w600,
                ),
              ),
            ),
          ),
          outlinedButtonTheme: OutlinedButtonThemeData(
            style: SayDeskTheme.dark.outlinedButtonTheme.style?.copyWith(
              textStyle: const WidgetStatePropertyAll(
                TextStyle(
                  fontFamily: 'SayDeskTest',
                  fontSize: 14,
                  fontWeight: FontWeight.w600,
                ),
              ),
            ),
          ),
          // Dialog + filled-button styles captured the un-family'd
          // text theme at construction; re-point them too, or
          // confirm dialogs render in block test font.
          dialogTheme: SayDeskTheme.dark.dialogTheme.copyWith(
            titleTextStyle: SayDeskTheme.dark.dialogTheme.titleTextStyle
                ?.copyWith(fontFamily: 'SayDeskTest'),
            contentTextStyle: SayDeskTheme.dark.dialogTheme.contentTextStyle
                ?.copyWith(fontFamily: 'SayDeskTest'),
          ),
          filledButtonTheme: FilledButtonThemeData(
            style: SayDeskTheme.dark.filledButtonTheme.style?.copyWith(
              textStyle: const WidgetStatePropertyAll(
                TextStyle(
                  fontFamily: 'SayDeskTest',
                  fontSize: 16,
                  fontWeight: FontWeight.w600,
                ),
              ),
            ),
          ),
          chipTheme: SayDeskTheme.dark.chipTheme.copyWith(
            labelStyle: const TextStyle(
              fontFamily: 'SayDeskTest',
              fontSize: 13,
              fontWeight: FontWeight.w600,
            ),
          ),
          listTileTheme: SayDeskTheme.dark.listTileTheme.copyWith(
            titleTextStyle: const TextStyle(
              fontFamily: 'SayDeskTest',
              color: Colors.white,
              fontSize: 16,
              fontWeight: FontWeight.w600,
            ),
            subtitleTextStyle: const TextStyle(
              fontFamily: 'SayDeskTest',
              color: Color(0xFF94A3B8),
              fontSize: 13,
              height: 1.4,
            ),
          ),
        ),
        themeMode: ThemeMode.dark,
        debugShowCheckedModeBanner: false,
        home: screen(controller),
      ),
    );
    // Let the mascot asset actually decode before capturing.
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 150)),
    );
    await tester.pump(const Duration(milliseconds: 300));
    return controller;
  }

  testWidgets('golden: pairing', (tester) async {
    await pumpScreen(tester, (c) => PairingScreen(controller: c));
    await expectLater(
      find.byType(MaterialApp),
      matchesGoldenFile('goldens/phone-pairing.png'),
    );
  });

  testWidgets('golden: home command tab', (tester) async {
    await pumpScreen(tester, (c) => HomeScreen(controller: c));
    await expectLater(
      find.byType(MaterialApp),
      matchesGoldenFile('goldens/phone-home-command.png'),
    );
  });

  testWidgets('golden: connected and working', (tester) async {
    final controller = await pumpScreen(tester, (c) => HomeScreen(controller: c));
    controller.debugMarkConnected();
    controller.debugHandleEvent(const BrainProgress(message: 'Opening Chrome'));
    controller.debugHandleEvent(
      const BrainProgress(message: 'Looking at the screen'),
    );
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    await expectLater(
      find.byType(MaterialApp),
      matchesGoldenFile('goldens/phone-working.png'),
    );
  });

  testWidgets('golden: home live tab', (tester) async {
    await pumpScreen(tester, (c) => HomeScreen(controller: c));
    await tester.tap(
      find.descendant(
        of: find.byType(NavigationBar),
        matching: find.byIcon(Icons.monitor_outlined),
      ),
    );
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    await expectLater(
      find.byType(MaterialApp),
      matchesGoldenFile('goldens/phone-home-live.png'),
    );
  });

  /// A plain stand-in for a PC desktop with one open window.
  Future<Uint8List> desktop() async {
    final recorder = ui.PictureRecorder();
    final canvas = Canvas(recorder);
    void box(double x, double y, double w, double h, int color) => canvas
        .drawRect(Rect.fromLTWH(x, y, w, h), Paint()..color = Color(color));
    box(0, 0, 1280, 720, 0xFF1E5A8A);
    box(240, 90, 800, 480, 0xFFF5F5F5);
    box(240, 90, 800, 36, 0xFFDADADA);
    for (var i = 0; i < 6; i++) {
      box(280, 170 + i * 40, 600 - i * 50, 12, 0xFF888888);
    }
    box(0, 680, 1280, 40, 0xFF202020);
    final image = await recorder.endRecording().toImage(1280, 720);
    final bytes = await image.toByteData(format: ui.ImageByteFormat.png);
    return bytes!.buffer.asUint8List();
  }

  for (final (name, size, typing) in [
    ('sideways', const Size(1688, 780), false),
    ('typing', const Size(780, 1688), true),
  ]) {
    testWidgets('golden: live full screen $name', (tester) async {
      final frame = (await tester.runAsync(desktop))!;
      await pumpScreen(tester, (c) {
        c.debugSetFrame(frame, 1280, 720);
        return LiveFullScreen(controller: c);
      });
      tester.view.physicalSize = size;
      await tester.pump();
      if (typing) {
        await tester.tap(find.byTooltip('Type and keys'));
        await tester.pump();
      }
      await tester.runAsync(
        () => precacheImage(
          MemoryImage(frame),
          tester.element(find.byType(LiveFullScreen)),
        ),
      );
      await tester.pump(const Duration(milliseconds: 300));
      await expectLater(
        find.byType(MaterialApp),
        matchesGoldenFile('goldens/phone-live-full-$name.png'),
      );
    });
  }

  testWidgets('golden: home settings tab', (tester) async {
    await pumpScreen(tester, (c) => HomeScreen(controller: c));
    await tester.tap(
      find.descendant(
        of: find.byType(NavigationBar),
        matching: find.byIcon(Icons.settings_outlined),
      ),
    );
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    await expectLater(
      find.byType(MaterialApp),
      matchesGoldenFile('goldens/phone-home-settings.png'),
    );
  });

  testWidgets('golden: lock confirm dialog', (tester) async {
    await pumpScreen(tester, (c) => HomeScreen(controller: c));
    // Real dialog, real code path: Quick actions -> Lock PC.
    // Safe No must be the white primary, Yes a red outline.
    await tester.ensureVisible(find.text('Lock PC'));
    await tester.pump(const Duration(milliseconds: 300));
    await tester.tap(find.text('Lock PC'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 350));
    expect(find.byType(AlertDialog), findsOneWidget);
    await expectLater(
      find.byType(MaterialApp),
      matchesGoldenFile('goldens/phone-confirm-lock.png'),
    );
  });

  testWidgets('golden: voice setup', (tester) async {
    await pumpScreen(tester, (c) => VoiceSetupScreen(controller: c));
    await expectLater(
      find.byType(MaterialApp),
      matchesGoldenFile('goldens/phone-voice-setup.png'),
    );
  });
}
