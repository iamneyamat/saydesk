/// Pictures of the phone's screens, light and dark, English and Bangla,
/// at a phone's size:
///   flutter test test/golden_test.dart --update-goldens
/// writes them to test/goldens/; without that flag they are compared.
///
/// Letters: Roboto from the Flutter SDK, Bangla from Windows (Nirmala;
/// phones have Noto Sans Bengali, about as wide). The pictures are made
/// on Windows, so GitHub Actions leaves this file out
/// (`flutter test --exclude-tags golden`).
@Tags(['golden'])
library;

import 'dart:convert';
import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_localizations/flutter_localizations.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:remote_pc_agent/l10n/strings.dart';
import 'package:remote_pc_agent/protocol.dart';
import 'package:remote_pc_agent/screens/commands_page.dart';
import 'package:remote_pc_agent/screens/files_page.dart';
import 'package:remote_pc_agent/screens/home_screen.dart';
import 'package:remote_pc_agent/screens/live_full_screen.dart';
import 'package:remote_pc_agent/screens/own_buttons_page.dart';
import 'package:remote_pc_agent/screens/pairing_screen.dart';
import 'package:remote_pc_agent/screens/voice_setup_screen.dart';
import 'package:remote_pc_agent/state/app_controller.dart';
import 'package:remote_pc_agent/state/file_transfers.dart';
import 'package:remote_pc_agent/state/own_buttons.dart';
import 'package:remote_pc_agent/theme/app_theme.dart';
import 'package:remote_pc_agent/widgets/brand_widgets.dart';
import 'package:shared_preferences/shared_preferences.dart';

const _family = 'SayDeskTest';

Future<void> _load(String family, List<File> files) async {
  final loader = FontLoader(family);
  for (final file in files) {
    if (file.existsSync()) {
      loader.addFont(file.readAsBytes().then(ByteData.sublistView));
    }
  }
  await loader.load();
}

Future<void> _loadFonts() async {
  final sdk =
      '${Platform.environment['FLUTTER_ROOT']}/bin/cache/artifacts/material_fonts';
  final roboto = [
    for (final weight in ['Regular', 'Medium', 'Bold'])
      File('$sdk/Roboto-$weight.ttf'),
  ];
  await _load('MaterialIcons', [File('$sdk/MaterialIcons-Regular.otf')]);
  await _load(_family, roboto);
  await _load('Roboto', roboto);
  await _load('Bangla', [File('C:/Windows/Fonts/Nirmala.ttc')]);
}

ThemeData _theme(Brightness brightness) =>
    AppTheme.withFont(brightness, _family, const ['Bangla']);

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(_loadFonts);
  setUpAll(() => debugClock = DateTime(2026, 12, 30, 18, 8));
  tearDownAll(() => debugClock = null);
  setUp(() => SharedPreferences.setMockInitialValues({}));

  Future<AppController> show(
    WidgetTester tester,
    Widget Function(AppController) screen, {
    bool dark = true,
    bool bangla = false,
    double letters = 1,
    Size size = const Size(780, 1688),
    void Function(AppController)? before,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 2;
    addTearDown(tester.view.reset);
    final controller = AppController();
    addTearDown(controller.dispose);
    await controller.setLanguage(
      bangla ? AppLanguage.bangla : AppLanguage.english,
    );
    before?.call(controller);
    await tester.pumpWidget(
      MaterialApp(
        theme: _theme(dark ? Brightness.dark : Brightness.light),
        locale: Locale(bangla ? 'bn' : 'en'),
        supportedLocales: const [Locale('en'), Locale('bn')],
        localizationsDelegates: GlobalMaterialLocalizations.delegates,
        debugShowCheckedModeBanner: false,
        builder: (context, child) => MediaQuery(
          data: MediaQuery.of(context)
              .copyWith(textScaler: TextScaler.linear(letters)),
          child: child!,
        ),
        home: screen(controller),
      ),
    );
    await tester.pump(const Duration(milliseconds: 400));
    return controller;
  }

  Future<void> picture(WidgetTester tester, String name) async {
    await tester.pump(const Duration(milliseconds: 400));
    await expectLater(
      find.byType(MaterialApp),
      matchesGoldenFile('goldens/$name.png'),
    );
  }

  Future<void> tab(WidgetTester tester, IconData icon) async {
    await tester.tap(
      find.descendant(
        of: find.byType(NavigationBar),
        matching: find.byIcon(icon),
      ),
    );
    await tester.pump(const Duration(milliseconds: 400));
  }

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

  Widget home(AppController c) => HomeScreen(controller: c);
  void online(AppController c) => c.debugMarkConnected();

  void busy(AppController c) {
    c
      ..debugMarkConnected()
      ..debugHandleEvent(
        const ResultReceived(ok: true, message: 'Chrome is open.'),
      )
      ..debugHandleEvent(
        const ResultReceived(
          ok: false,
          message: 'I could not find a window named “Budget”.',
        ),
      )
      ..debugHandleEvent(const BrainRunning(true))
      ..debugHandleEvent(const BrainProgress(message: 'Opening Outlook'))
      ..debugHandleEvent(
        const BrainProgress(message: 'Writing the subject line'),
      );
  }

  testWidgets('pairing', (tester) async {
    await show(tester, (c) => PairingScreen(controller: c), dark: false);
    await picture(tester, 'pairing');
  });

  testWidgets('pairing, typed, Bangla', (tester) async {
    final c = await show(
      tester,
      (c) => PairingScreen(controller: c),
      bangla: true,
    );
    await tester.tap(find.text(c.strings.orManual));
    await picture(tester, 'pairing-typed-bn');
  });

  for (final (name, dark, bangla) in [
    ('talk', true, false),
    ('talk-light-bn', false, true),
  ]) {
    testWidgets(name, (tester) async {
      await show(tester, home, dark: dark, bangla: bangla, before: online);
      await picture(tester, name);
    });
  }

  testWidgets('no connection', (tester) async {
    await show(tester, home, dark: false);
    await picture(tester, 'talk-offline');
  });

  for (final (name, dark, bangla) in [
    ('working', true, false),
    ('working-light-bn', false, true),
  ]) {
    testWidgets(name, (tester) async {
      await show(tester, home, dark: dark, bangla: bangla, before: busy);
      await tester.tap(find.text('Writing the subject line'));
      await picture(tester, name);
    });
  }

  const channel = MethodChannel('remote_pc_agent/files');

  /// A phone that can keep files.
  void android(WidgetTester tester) {
    debugDefaultTargetPlatformOverride = TargetPlatform.android;
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      channel,
      (call) async => call.method == 'create' ? 'content://new' : null,
    );
  }

  testWidgets('files that came and went', (tester) async {
    android(tester);
    PastFile file(String name, int size, bool toPc, int hour) => PastFile(
      name: name,
      size: size,
      toPc: toPc,
      when: DateTime(2026, 12, 30, hour, 5),
      uri: toPc ? null : 'content://x',
    );
    SharedPreferences.setMockInitialValues({
      'pastFiles': jsonEncode([
        for (final f in [
          file('budget-2027.xlsx', 48213, false, 18),
          file('IMG_20261230_171200.jpg', 3816582, true, 17),
          file('একটা অনেক লম্বা নামের file যা এক লাইনে ধরে না.pdf', 912000, false, 9),
        ])
          f.toJson(),
      ]),
    });
    final c = await show(
      tester,
      (c) => FilesPage(controller: c),
      bangla: true,
      before: (c) => c
        ..debugMarkConnected()
        ..debugHandleEvent(
          const FileNews(
            kind: 'file_offer',
            id: 3,
            name: 'plan-2027.pdf',
            size: 2516582,
          ),
        ),
    );
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      const MethodChannel('remote_pc_agent/overlay_events'),
      (_) async => null,
    );
    // Not the whole phone: only what was kept.
    debugDefaultTargetPlatformOverride = null;
    await tester.runAsync(c.init);
    await picture(tester, 'files-bn');
    debugDefaultTargetPlatformOverride = null;
  });

  testWidgets('strips: news and a file from the PC', (tester) async {
    android(tester);
    final c = await show(
      tester,
      home,
      bangla: true,
      before: (c) => c
        ..debugMarkConnected()
        ..debugHandleEvent(
          const NoticeReceived(message: 'Reminder: call the bank'),
        )
        ..debugHandleEvent(
          const FileNews(
            kind: 'file_offer',
            id: 3,
            name: 'plan-2027.pdf',
            size: 2516582,
          ),
        ),
    );
    await picture(tester, 'strips-bn');
    c.dismissNotice();
    debugDefaultTargetPlatformOverride = null;
  });

  testWidgets('what can be done to the PC', (tester) async {
    await show(tester, home, bangla: true, before: online);
    await tester.tap(find.text('SayDesk'));
    await picture(tester, 'pc-sheet-bn');
  });

  testWidgets('before locking', (tester) async {
    final c = await show(tester, home, dark: false, before: online);
    await tester.tap(find.text('SayDesk'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    await tester.tap(find.text(c.strings.lockPc));
    await tester.pump();
    await picture(tester, 'confirm-lock');
  });

  testWidgets('screen, nothing yet', (tester) async {
    await show(tester, home, bangla: true, before: online);
    await tab(tester, Icons.monitor_outlined);
    await picture(tester, 'screen-empty-bn');
  });

  testWidgets('screen, live, with drawings', (tester) async {
    final frame = (await tester.runAsync(desktop))!;
    await show(
      tester,
      home,
      before: (c) => c
        ..debugMarkConnected()
        ..setLive(enabled: true)
        ..debugSetFrame(frame, 1280, 720)
        ..debugHandleEvent(
          DrawingReceived(
            DrawMark.list([
              {'shape': 'circle', 'x': 210, 'y': 220, 'w': 400, 'h': 90},
              {'shape': 'text', 'x': 640, 'y': 300, 'text': 'Start here'},
            ]),
          ),
        ),
    );
    await tab(tester, Icons.monitor_outlined);
    await tester.runAsync(
      () => precacheImage(
        MemoryImage(frame),
        tester.element(find.byType(NavigationBar)),
      ),
    );
    await picture(tester, 'screen-live');
  });

  for (final (name, dark, bangla, down) in [
    ('settings-light', false, false, 0.0),
    ('settings-bn', true, true, 0.0),
    ('settings-bn-2', true, true, 700.0),
    ('settings-bn-3', true, true, 1500.0),
  ]) {
    testWidgets(name, (tester) async {
      await show(tester, home, dark: dark, bangla: bangla, before: online);
      await tab(tester, Icons.settings_outlined);
      if (down > 0) {
        await tester.drag(find.byType(ListView).last, Offset(0, -down));
      }
      await picture(tester, name);
    });
  }

  for (final (name, size, typing) in [
    ('full-sideways', const Size(1688, 780), false),
    ('full-typing-bn', const Size(780, 1688), true),
  ]) {
    testWidgets(name, (tester) async {
      final frame = (await tester.runAsync(desktop))!;
      final c = await show(
        tester,
        (c) => LiveFullScreen(controller: c),
        size: size,
        bangla: typing,
        before: (c) => c
          ..debugMarkConnected()
          ..debugSetFrame(frame, 1280, 720),
      );
      if (typing) await tester.tap(find.byTooltip(c.strings.typeAndKeys));
      await tester.runAsync(
        () => precacheImage(
          MemoryImage(frame),
          tester.element(find.byType(LiveFullScreen)),
        ),
      );
      await picture(tester, name);
    });
  }

  testWidgets('own buttons', (tester) async {
    await show(
      tester,
      (c) => OwnButtonsPage(controller: c),
      dark: false,
      bangla: true,
      before: (c) => c.saveButton(
        const OwnButton(
          id: 'a',
          name: 'কাজ শুরু',
          lines: ['chrome খোলো', 'outlook খোলো', 'volume 20 করো'],
        ),
      ),
    );
    await picture(tester, 'own-buttons-bn');
  });

  testWidgets('all commands', (tester) async {
    await show(tester, (c) => CommandsPage(controller: c));
    await picture(tester, 'commands');
  });

  for (final (name, size, whole) in [
    ('full-talking-bn', const Size(1688, 780), true),
    ('screen-talking-bn', const Size(780, 1688), false),
  ]) {
    testWidgets(name, (tester) async {
      final frame = (await tester.runAsync(desktop))!;
      await show(
        tester,
        whole ? (c) => LiveFullScreen(controller: c) : home,
        size: size,
        bangla: true,
        before: (c) => c
          ..debugMarkConnected()
          ..setLive(enabled: true)
          ..debugSetFrame(frame, 1280, 720)
          ..debugTalk('Paint খুলে একটা ঘর আঁকো')
          ..debugHandleEvent(
            DrawingReceived(
              DrawMark.list([
                {
                  'shape': 'sketch',
                  'x': 0,
                  'y': 0,
                  'lines': [
                    {
                      'color': '#0e7c7a',
                      'points': [
                        [420, 700],
                        [420, 480],
                        [510, 380],
                        [600, 480],
                        [600, 700],
                        [420, 700],
                      ],
                    },
                    {
                      'color': '#ed1c24',
                      'points': [
                        [400, 490],
                        [510, 370],
                        [620, 490],
                      ],
                    },
                  ],
                },
              ]),
            ),
          ),
      );
      if (!whole) await tab(tester, Icons.monitor_outlined);
      await tester.runAsync(
        () => precacheImage(
          MemoryImage(frame),
          tester.element(find.byType(Scaffold).first),
        ),
      );
      await picture(tester, name);
    });
  }

  testWidgets('floating button', (tester) async {
    const channel = MethodChannel('remote_pc_agent/overlay');
    final messenger = tester.binding.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(
      channel,
      (call) async => call.method == 'getState'
          ? {
              'supported': true,
              'mode': 'bubble',
              'canDrawOverlays': true,
              'micPermission': true,
              'notificationPermission': false,
            }
          : null,
    );
    addTearDown(() => messenger.setMockMethodCallHandler(channel, null));
    final c = await show(
      tester,
      (c) => VoiceSetupScreen(controller: c),
      bangla: true,
    );
    await c.refreshOverlay();
    await picture(tester, 'floating-button-bn');
  });

  testWidgets('large letters', (tester) async {
    await show(tester, home, bangla: true, letters: 1.5, before: busy);
    await picture(tester, 'large-letters-bn');
  });
}
