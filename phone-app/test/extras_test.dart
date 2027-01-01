/// Own buttons, waking the PC, what the app was opened with, drawings,
/// finished jobs and the shared clipboard.
library;

import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:remote_pc_agent/l10n/strings.dart';
import 'package:remote_pc_agent/protocol.dart';
import 'package:remote_pc_agent/screens/home_screen.dart';
import 'package:remote_pc_agent/screens/own_buttons_page.dart';
import 'package:remote_pc_agent/services/phone_files.dart';
import 'package:remote_pc_agent/services/wake.dart';
import 'package:remote_pc_agent/state/app_controller.dart';
import 'package:remote_pc_agent/state/file_transfers.dart';
import 'package:remote_pc_agent/state/own_buttons.dart';
import 'package:remote_pc_agent/widgets/live_picture.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'link_recovery_test.dart' show FakePc, until, wifi;

const _files = MethodChannel('remote_pc_agent/files');

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  final messenger =
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
  setUp(() => SharedPreferences.setMockInitialValues({}));

  group('own buttons', () {
    const work = OwnButton(
      id: 'w',
      name: 'Start work',
      lines: ['open chrome', 'open outlook', 'set volume to 20'],
    );

    test('the lines run one after the other, once each', () async {
      final pc = await FakePc.start();
      final app = AppController();
      await app.tryPair(wifi(pc));
      expect(app.runButton(work), isTrue);
      expect(app.running, isTrue);
      expect(app.runButton(work), isFalse, reason: 'one at a time');
      await until('all lines', () => app.runningButton == null);
      expect([for (final c in pc.commands) c['text']], work.lines);
      app.dispose();
      await pc.stop();
    });

    test('Stop, and a lost connection, end it', () async {
      final pc = await FakePc.start()
        ..answers = false;
      final app = AppController();
      await app.tryPair(wifi(pc));
      app.runButton(work);
      await until('the first line', () => pc.commands.isNotEmpty);
      app.stopAll();
      expect(app.runningButton, isNull);
      app.runButton(work);
      expect(app.runningButton, isNotNull);
      await pc.dropAll();
      await until('ended', () => app.runningButton == null);
      expect(app.runButton(work), isFalse, reason: 'not connected');
      app.dispose();
      await pc.stop();
    });

    test('a line that fails ends it, and says where', () {
      final app = AppController()..debugMarkConnected();
      addTearDown(app.dispose);
      expect(AppStrings.english.buttonStopped('A', 'b'), contains('b'));
      // Without a connection behind it the first line cannot go out.
      expect(app.runButton(work), isTrue);
      expect(app.runningButton, isNull);
    });

    test('they are remembered; a broken save is no trouble', () async {
      final app = AppController();
      await app.init();
      await app.saveButton(work);
      app.dispose();
      final again = AppController();
      await again.init();
      expect(again.ownButtons.single.lines, work.lines);
      await again.deleteButton(work);
      expect(again.ownButtons, isEmpty);
      again.dispose();
      expect(OwnButton.listFrom('{"no'), isEmpty);
      expect(OwnButton.listFrom('[1, {"id":"a","name":" ","lines":[]}]'), []);
      expect(
        OwnButton.linesOf(List.filled(40, 'x').join('\n')),
        hasLength(OwnButton.mostLines),
      );
    });

    testWidgets('making one, changing it, and deleting it', (tester) async {
      final app = AppController();
      addTearDown(app.dispose);
      await tester.pumpWidget(
        MaterialApp(home: OwnButtonsPage(controller: app)),
      );
      expect(find.text('No buttons yet.'), findsOneWidget);
      await tester.tap(find.text('New button'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Save'));
      await tester.pump();
      expect(
        find.text('Give it a name and at least one line.'),
        findsOneWidget,
      );
      await tester.enterText(find.byType(TextField).first, 'Movie');
      await tester.enterText(find.byType(TextField).last, 'open vlc\n\nmute');
      await tester.tap(find.text('Save'));
      await tester.pumpAndSettle();
      expect(find.text('Movie'), findsOneWidget);
      expect(app.ownButtons.single.lines, ['open vlc', 'mute']);

      await tester.tap(find.text('Movie'));
      await tester.pumpAndSettle();
      await tester.tap(find.byTooltip('Delete'));
      await tester.pumpAndSettle();
      expect(find.text('Delete “Movie”?'), findsOneWidget);
      await tester.tap(find.text('Delete'));
      await tester.pumpAndSettle();
      expect(app.ownButtons, isEmpty);
    });
  });

  group('waking', () {
    test('the signal is the address sixteen times', () {
      final packet = wakePacket('0A-1b:2C-3d-4E-5f')!;
      expect(packet, hasLength(102));
      expect(packet.take(6), everyElement(0xff));
      for (var i = 0; i < 16; i++) {
        expect(packet.sublist(6 + i * 6, 12 + i * 6), [
          0x0a, 0x1b, 0x2c, 0x3d, 0x4e, 0x5f, //
        ]);
      }
      expect(wakePacket('0A-1B'), isNull);
      expect(wakeAddresses('192.168.0.77'), [
        '255.255.255.255',
        '192.168.0.255',
      ]);
      expect(wakeAddresses('my-pc'), ['255.255.255.255']);
    });

    test('only offered when the PC told its address', () async {
      final pc = await FakePc.start();
      final app = AppController();
      await app.tryPair(wifi(pc));
      expect(app.canWakePc, isFalse);
      app.dispose();
      pc.helloExtras = {'lanMac': '0A-1B-2C-3D-4E-5F'};
      final second = AppController();
      await second.tryPair(wifi(pc));
      await second.disconnect();
      expect(second.canWakePc, isTrue);
      second.dispose();
      await pc.stop();
    });
  });

  group('opened with something', () {
    setUp(() => debugDefaultTargetPlatformOverride = TargetPlatform.android);
    tearDown(() {
      debugDefaultTargetPlatformOverride = null;
      messenger.setMockMethodCallHandler(_files, null);
    });

    Future<AppController> openedWith(Map<String, Object?> what) async {
      Map<String, Object?>? waiting = what;
      messenger.setMockMethodCallHandler(_files, (call) async {
        if (call.method != 'takeOpened') return null;
        final now = waiting;
        waiting = null;
        return now;
      });
      final app = AppController();
      await app.init();
      await pumpEventQueue();
      return app;
    }

    test('text goes to the text box, once', () async {
      final app = await openedWith({'text': 'https://example.com'});
      expect(app.takeOpenTab(), 'talk');
      expect(app.takeSharedText(), 'https://example.com');
      expect(app.takeSharedText(), isNull);
      app.dispose();
    });

    test('shared files wait for the PC and then go by themselves', () async {
      final pc = await FakePc.start();
      final app = await openedWith({
        'files': [
          {'uri': 'content://x', 'name': 'a.jpg', 'size': 12},
          {'uri': 'content://y', 'name': 'b.jpg', 'size': 7},
          {'uri': '', 'name': 'broken', 'size': 7},
        ],
      });
      expect(app.fileMoves.map((m) => m.name), ['a.jpg', 'b.jpg']);
      expect(app.fileMoves.every((m) => m.state == MoveState.moving), isTrue);
      await app.tryPair(wifi(pc));
      await pumpEventQueue();
      await Future<void>.delayed(const Duration(milliseconds: 200));
      expect(pc.filesPut, ['a.jpg', 'b.jpg']);
      app.dispose();
      await pc.stop();
    });

    test('an answer that makes no sense is nothing', () {
      expect(Opened.from('x'), isNull);
      expect(Opened.from({'open': 3}), isNull);
      expect(PhoneFile.from({'uri': '', 'size': 1}), isNull);
      expect(PhoneFile.from({'uri': 'a', 'size': -1}), isNull);
    });
  });

  group('from the PC', () {
    test('a finished job brings its picture to the line it said', () {
      final app = AppController()..debugMarkConnected();
      addTearDown(app.dispose);
      final picture = Uint8List.fromList([1, 2, 3]);
      app
        ..debugHandleEvent(const BrainRunning(true))
        ..debugHandleEvent(const ResultReceived(ok: true, message: 'All set.'));
      app.debugHandleEvent(
        TaskDone(ok: true, message: 'All set.', goal: 'x', picture: picture),
      );
      expect(app.log.where((e) => e.text == 'All set.'), hasLength(1));
      expect(app.log.first.picture, picture);
      for (var i = 0; i < 7; i++) {
        app.debugHandleEvent(
          TaskDone(ok: true, message: 'Job $i', goal: 'x', picture: picture),
        );
      }
      expect(app.log.where((e) => e.picture != null), hasLength(5));
    });

    test('running follows what the PC says', () {
      final app = AppController()..debugMarkConnected();
      addTearDown(app.dispose);
      expect(app.running, isFalse);
      app.debugHandleEvent(const BrainRunning(true));
      expect(app.running, isTrue);
      app.debugHandleEvent(const BrainRunning(false));
      expect(app.running, isFalse);
    });

    test('copied text lands in the phone only when that is on', () async {
      debugDefaultTargetPlatformOverride = TargetPlatform.android;
      addTearDown(() => debugDefaultTargetPlatformOverride = null);
      final copied = <Object?>[];
      messenger.setMockMethodCallHandler(_files, (call) async {
        if (call.method == 'copyText') {
          copied.add((call.arguments as Map)['text']);
        }
        return null;
      });
      addTearDown(() => messenger.setMockMethodCallHandler(_files, null));
      final app = AppController()..debugMarkConnected();
      app.debugHandleEvent(const ClipboardReceived('one'));
      await pumpEventQueue();
      expect(copied, isEmpty);
      app.updatePcSettings(clipboardSync: true);
      app.debugHandleEvent(const ClipboardReceived('two'));
      await pumpEventQueue();
      expect(copied, ['two']);
      app.dispose();
      debugDefaultTargetPlatformOverride = null;
    });

    testWidgets('drawings are drawn over the picture', (tester) async {
      final app = AppController()..debugMarkConnected();
      addTearDown(app.dispose);
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: LivePicture(controller: app, onSent: (_) {}),
          ),
        ),
      );
      app.debugSetFrame(_dot, 1920, 1080);
      final marks = DrawMark.list([
        {'shape': 'circle', 'x': 100, 'y': 100, 'w': 200, 'h': 100},
        {
          'shape': 'arrow',
          'x': 0,
          'y': 0,
          'from': [0, 0],
          'to': [500, 500],
        },
        {'shape': 'underline', 'x': 10, 'y': 10, 'w': 90, 'h': 20},
        {'shape': 'text', 'x': 700, 'y': 900, 'text': 'এখানে'},
        {'shape': 'box', 'x': 'broken'},
      ]);
      expect(marks, hasLength(4));
      app.debugHandleEvent(DrawingReceived(marks));
      await tester.pump();
      expect(tester.takeException(), isNull);
      expect(app.drawing, hasLength(4));
    });
  });

  testWidgets('a file of the PC comes in without a question', (tester) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.android;
    messenger.setMockMethodCallHandler(
      _files,
      (call) async => call.method == 'create' ? 'content://new' : null,
    );
    addTearDown(() => messenger.setMockMethodCallHandler(_files, null));
    final app = AppController()..debugMarkConnected();
    addTearDown(app.dispose);
    await tester.pumpWidget(MaterialApp(home: HomeScreen(controller: app)));
    app.debugHandleEvent(
      const FileNews(
        kind: 'file_offer',
        id: 3,
        name: 'plan.pdf',
        size: 2516582,
      ),
    );
    await tester.pump();
    expect(find.text('Getting plan.pdf'), findsOneWidget);
    expect(app.fileMoves.single.state, MoveState.moving);
    await tester.tap(find.byTooltip('Cancel'));
    await tester.pump();
    expect(app.fileMoves, isEmpty);
    debugDefaultTargetPlatformOverride = null;
  });

  testWidgets('the language changes at once, and is remembered', (
    tester,
  ) async {
    final app = AppController();
    addTearDown(app.dispose);
    await tester.pumpWidget(MaterialApp(home: HomeScreen(controller: app)));
    expect(find.text('What should the PC do?'), findsOneWidget);
    await app.setLanguage(AppLanguage.bangla);
    await tester.pump();
    expect(find.text('PC-কে দিয়ে কী করাবেন?'), findsOneWidget);
    final prefs = await SharedPreferences.getInstance();
    expect(prefs.getString('language'), 'bn');
  });
}

final _dot = base64Decode(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8Xw8AAwMCAO+ip1sAAAAASUVORK5CYII=',
);
