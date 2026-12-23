/// Phone parity with the PC: 73-command catalog, annotation
/// marks, brain pause/resume/redirect, PC settings, usage, and
/// timer notices. Old PCs that do not send the new messages must
/// keep working, and an old PC answering "unknown_type" must turn
/// into an honest status, never a fake success.
library;

import 'dart:convert';

import 'package:flutter/material.dart' hide OverlayState;
import 'package:flutter_test/flutter_test.dart';
import 'package:remote_pc_agent/l10n/strings.dart';
import 'package:remote_pc_agent/protocol.dart';
import 'package:remote_pc_agent/screens/home_screen.dart';
import 'package:remote_pc_agent/screens/live_tab.dart';
import 'package:remote_pc_agent/services/overlay_service.dart';
import 'package:remote_pc_agent/state/app_controller.dart';

// 1x1 transparent PNG, enough for the live picture.
final _png = base64Decode(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8Xw8AAwMCAO+ip1sAAAAASUVORK5CYII=',
);

void main() {
  group('catalog', () {
    test('built-in fallback mirrors the PC 73 commands', () {
      expect(fallbackCatalog.length, 73);
      final names = fallbackCatalog.map((e) => e.name).toSet();
      expect(names.length, 73);
      for (final name in [
        'timer_set',
        'timer_list',
        'timer_cancel',
        'next_tab',
        'zoom_in',
        'undo_last',
        'usage_status',
        'screen_record',
        'repeat_last',
        'demo',
      ]) {
        expect(names, contains(name));
      }
      final undo = fallbackCatalog.firstWhere((e) => e.name == 'undo_last');
      expect(undo.firstExample, 'undo');
    });

    test('help result catalog decodes flat and nested', () {
      final flat =
          decodePcMessage(
                '{"type":"result","id":"c1","ok":true,"message":"help",'
                '"commands":[{"name":"timer_set","description":"Set a timer",'
                '"example":"set a timer for 10 minutes","params":"seconds"}]}',
              )!
              as ResultReceived;
      expect(flat.commands.single.name, 'timer_set');
      expect(flat.commands.single.description, 'Set a timer');

      final nested =
          decodePcMessage(
                '{"type":"result","id":"c2","ok":true,"message":"help",'
                '"data":{"commands":[{"name":"undo_last","description":"Undo"}]}}',
              )!
              as ResultReceived;
      expect(nested.commands.single.name, 'undo_last');

      final own =
          decodePcMessage(
                '{"type":"catalog","commands":[{"name":"usage_status"}]}',
              )!
              as ResultReceived;
      expect(own.commands.single.name, 'usage_status');
    });

    test('server catalog replaces the fallback in the controller', () {
      final controller = AppController();
      addTearDown(controller.dispose);
      expect(controller.catalogFromPc, isFalse);
      expect(controller.catalog.length, 73);

      controller.debugHandleEvent(
        const ResultReceived(
          id: 'catalog-1',
          ok: true,
          message: 'help',
          commands: [CatalogEntry(name: 'only_one', description: 'One')],
        ),
      );
      expect(controller.catalogFromPc, isTrue);
      expect(controller.catalog.single.name, 'only_one');
    });
  });

  group('annotation', () {
    test('0..1000 grid and 0..1 both decode to fractions', () {
      final grid =
          decodePcMessage(
                '{"type":"annotation","x":500,"y":250,"px":960,"py":270,'
                '"label":"Save button","radiusPx":46,"monitor":"all"}',
              )!
              as AnnotationReceived;
      expect(grid.x, 0.5);
      expect(grid.y, 0.25);
      expect(grid.label, 'Save button');
      expect(grid.px, 960);

      final fraction =
          decodePcMessage(
                '{"type":"annotation","x":0.25,"y":0.75,"label":"Menu"}',
              )!
              as AnnotationReceived;
      expect(fraction.x, 0.25);
      expect(fraction.y, 0.75);

      expect(decodePcMessage('{"type":"annotation","label":"x"}'), isNull);
    });

    test('annotation inside a result is kept', () {
      final result =
          decodePcMessage(
                '{"type":"result","ok":true,"message":"Here it is",'
                '"annotation":{"x":100,"y":900,"label":"Start"}}',
              )!
              as ResultReceived;
      expect(result.annotation?.label, 'Start');
      expect(result.annotation?.y, 0.9);
    });
  });

  group('brain pause / resume / redirect', () {
    test('events decode', () {
      final paused =
          decodePcMessage(
                '{"type":"brain_paused","reason":"You are using the mouse"}',
              )!
              as BrainPaused;
      expect(paused.reason, 'You are using the mouse');
      expect(decodePcMessage('{"type":"brain_resumed"}'), isA<BrainResumed>());
      final redirected =
          decodePcMessage('{"type":"brain_redirected","goal":"Open Notepad"}')!
              as BrainRedirected;
      expect(redirected.goal, 'Open Notepad');
    });

    test('phone messages have the exact wire shape', () {
      expect(PhoneMessages.brainPause('p1'), {
        'type': 'brain_pause',
        'id': 'p1',
      });
      expect(PhoneMessages.brainResume('p2'), {
        'type': 'brain_resume',
        'id': 'p2',
      });
      expect(PhoneMessages.brainRedirect('p3', 'Open Notepad'), {
        'type': 'brain_redirect',
        'id': 'p3',
        'goal': 'Open Notepad',
      });
    });

    test('progress carries step and duration when the PC sends them', () {
      final progress =
          decodePcMessage(
                '{"type":"brain_progress","message":"Opening Chrome",'
                '"step":2,"maxSteps":15,"durationMs":1500}',
              )!
              as BrainProgress;
      expect(progress.step, 2);
      expect(progress.maxSteps, 15);
      expect(progress.duration, const Duration(milliseconds: 1500));
    });

    test('controller tracks steps, pause, redirect, resume', () {
      final controller = AppController();
      addTearDown(controller.dispose);
      controller.debugMarkConnected();

      controller.debugHandleEvent(
        const BrainProgress(message: 'Opening Chrome'),
      );
      controller.debugHandleEvent(
        const BrainProgress(message: 'Looking at the screen'),
      );
      expect(controller.brainSteps.length, 2);
      expect(controller.brainSteps.first.duration, isNotNull);

      expect(controller.pauseBrain(), isTrue);
      expect(controller.brainPaused, isTrue);
      expect(controller.resumeBrain(), isTrue);
      expect(controller.brainPaused, isFalse);

      controller.debugHandleEvent(
        const BrainPaused(reason: 'You grabbed the mouse'),
      );
      expect(controller.brainPaused, isTrue);
      expect(controller.brainPauseReason, 'You grabbed the mouse');
      controller.debugHandleEvent(const BrainResumed());
      expect(controller.brainPaused, isFalse);

      expect(controller.redirectBrain('Open Notepad'), isTrue);
      expect(controller.brainRedirectedGoal, 'Open Notepad');
    });

    test('old PC rejecting pause takes the banner back honestly', () {
      final controller = AppController();
      addTearDown(controller.dispose);
      controller.debugMarkConnected();
      controller.debugHandleEvent(
        const BrainProgress(message: 'Opening Chrome'),
      );
      expect(controller.pauseBrain(), isTrue);
      expect(controller.brainPaused, isTrue);

      // The pause was the first silent message: id brain-pause-1.
      controller.debugHandleEvent(
        const ResultReceived(
          id: 'brain-pause-1',
          ok: false,
          error: 'unknown_type',
          message: "Unknown message type 'brain_pause'.",
        ),
      );
      expect(controller.brainPaused, isFalse);
      expect(controller.log.first.kind, LogKind.fail);
    });
  });

  group('settings and usage', () {
    test('settings update sends only the changed field, both names', () {
      expect(PhoneMessages.settingsUpdate('s1', privateMode: true), {
        'type': 'settings_update',
        'id': 's1',
        'settings': {'privateMode': true},
      });
      final autonomy = PhoneMessages.settingsUpdate(
        's2',
        autonomy: AutonomyLevel.askEveryAction,
        voiceReply: true,
      );
      expect(autonomy['settings'], {
        'autonomy': 'ask_every_action',
        'autonomyLevel': 'ask_every_action',
        'voiceReply': true,
        'speakReplies': true,
      });
    });

    test('settings from the PC decode and are adopted', () {
      final event =
          decodePcMessage(
                '{"type":"settings","settings":{"privateMode":true,'
                '"autonomyLevel":"ask_never_except_destructive",'
                '"speakReplies":true,"customInstructions":"Use Chrome",'
                '"annotateOnly":true,"pauseOnUserInput":false}}',
              )!
              as SettingsReceived;
      expect(event.settings.privateMode, isTrue);
      expect(event.settings.autonomy, AutonomyLevel.askNeverExceptDestructive);
      expect(event.settings.voiceReply, isTrue);

      final controller = AppController();
      addTearDown(controller.dispose);
      controller.debugHandleEvent(event);
      expect(controller.pcSettings.privateMode, isTrue);
      expect(controller.settingsSync, SettingsSync.fromPc);
    });

    test('old PC rejecting settings keeps them phone-only', () {
      final controller = AppController();
      addTearDown(controller.dispose);
      controller.debugMarkConnected();
      controller.updatePcSettings(privateMode: true);
      expect(controller.pcSettings.privateMode, isTrue);
      expect(controller.settingsSync, SettingsSync.sent);

      controller.debugHandleEvent(
        const ResultReceived(
          id: 'settings-1',
          ok: false,
          error: 'unknown_type',
          message: "Unknown message type 'settings_update'.",
        ),
      );
      expect(controller.settingsSync, SettingsSync.phoneOnly);
      expect(controller.pcSettings.privateMode, isTrue);
    });

    test('usage decodes from data and from the message alone', () {
      final withData =
          decodePcMessage(
                '{"type":"result","ok":true,'
                '"message":"Today: 12 commands, 3 live sessions.",'
                '"data":{"date":"2026-12-20","commandsToday":12,'
                '"liveSessionsToday":3}}',
              )!
              as ResultReceived;
      expect(withData.usage?.commandsToday, 12);
      expect(withData.usage?.liveSessionsToday, 3);

      final messageOnly =
          decodePcMessage(
                '{"type":"result","ok":true,'
                '"message":"Today: 5 commands, 1 live sessions."}',
              )!
              as ResultReceived;
      expect(messageOnly.usage?.commandsToday, 5);
      expect(messageOnly.usage?.liveSessionsToday, 1);
    });
  });

  group('notices', () {
    test('timer notices are recognised with and without kind', () {
      final reminder =
          decodePcMessage(
                '{"type":"notice","message":"Reminder: drink water"}',
              )!
              as NoticeReceived;
      expect(reminder.isTimer, isTrue);
      final finished =
          decodePcMessage(
                '{"type":"notice","message":"Timer finished (10 minutes)."}',
              )!
              as NoticeReceived;
      expect(finished.isTimer, isTrue);
      final routine =
          decodePcMessage('{"type":"notice","message":"Routine turned off"}')!
              as NoticeReceived;
      expect(routine.isTimer, isFalse);
    });
  });

  group('strings', () {
    test('new parity strings exist in Bangla and English', () {
      for (final s in [AppStrings.bangla, AppStrings.english]) {
        final all = [
          s.moreCommandsTitle,
          s.chipTimer10,
          s.chipUndo,
          s.chipNextTab,
          s.chipZoomIn,
          s.chipUsage,
          s.chipShowMeWhere,
          s.cmdTimer10,
          s.cmdUndo,
          s.cmdNextTab,
          s.cmdZoomIn,
          s.cmdUsage,
          s.showMeWhere('Save'),
          s.helpTitle,
          s.catalogFromPc(73),
          s.catalogBuiltIn(73),
          s.pausedTitle,
          s.resumeButton,
          s.pauseButton,
          s.redirectButton,
          s.redirected('Notepad'),
          s.stepsTitle,
          s.timerNoticeTitle,
          s.marked('Save'),
          s.viewLiveButton,
          s.pcSettingsTitle,
          s.privateModeTitle,
          s.privateModeDesc,
          s.voiceReplyTitle,
          s.annotateOnlyTitle,
          s.pauseOnInputTitle,
          s.autonomyRisky,
          s.autonomyEvery,
          s.autonomyNever,
          s.customInstructionsTitle,
          s.settingsSavedPhoneOnly,
          s.usageToday(3, 1),
          s.pauseNotSupported,
        ];
        for (final text in all) {
          expect(text.trim(), isNotEmpty);
          expect(text.toLowerCase().contains('coming soon'), isFalse);
        }
      }
    });
  });

  group('bubble state', () {
    test('OverlayState parses brain state and notch option', () {
      final state = OverlayState.fromMap({
        'supported': true,
        'mode': 'bubble',
        'brainState': 'paused',
        'notchAvoid': false,
      });
      expect(state.brainState, BubbleBrainState.paused);
      expect(state.notchAvoid, isFalse);

      final older = OverlayState.fromMap({'supported': true, 'mode': 'armed'});
      expect(older.brainState, BubbleBrainState.idle);
      expect(older.notchAvoid, isTrue);
    });
  });

  group('parity UI', () {
    Future<AppController> pumpHome(WidgetTester tester) async {
      tester.view.physicalSize = const Size(1080, 2600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final controller = AppController();
      addTearDown(controller.dispose);
      await tester.pumpWidget(
        MaterialApp(home: HomeScreen(controller: controller)),
      );
      await tester.pump();
      return controller;
    }

    testWidgets('paused banner has Resume and steps show durations', (
      tester,
    ) async {
      final controller = await pumpHome(tester);
      controller.debugMarkConnected();
      controller.debugHandleEvent(
        const BrainProgress(message: 'Opening Chrome'),
      );
      controller.debugHandleEvent(
        const BrainProgress(message: 'Looking at the screen'),
      );
      await tester.pump();
      expect(find.text('Steps so far'), findsOneWidget);
      expect(find.text('Pause'), findsOneWidget);
      expect(find.text('Change task'), findsOneWidget);

      controller.debugHandleEvent(const BrainPaused(reason: 'Paused by you.'));
      await tester.pump();
      expect(find.text('Paused by you.'), findsOneWidget);
      expect(find.text('Resume'), findsOneWidget);

      await tester.tap(find.text('Resume'));
      await tester.pump();
      expect(controller.brainPaused, isFalse);
    });

    testWidgets('timer notice banner shows and dismisses', (tester) async {
      final controller = await pumpHome(tester);
      controller.debugHandleEvent(
        const NoticeReceived(message: 'Reminder: drink water'),
      );
      await tester.pump();
      expect(find.text('Timer finished'), findsOneWidget);
      expect(find.text('Reminder: drink water'), findsWidgets);

      await tester.tap(find.byIcon(Icons.close).first);
      await tester.pump();
      expect(controller.notice, isNull);
      expect(find.text('Timer finished'), findsNothing);
    });

    testWidgets('new command chips and help list are on the command tab', (
      tester,
    ) async {
      await pumpHome(tester);
      for (final label in [
        'Timer 10 min',
        'Undo',
        'Next tab',
        'Zoom in',
        'Usage today',
        'Show me where',
      ]) {
        expect(find.text(label, skipOffstage: false), findsWidgets);
      }
      expect(
        find.text('All commands (73)', skipOffstage: false),
        findsOneWidget,
      );

      await tester.ensureVisible(find.text('All commands (73)'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('All commands (73)'));
      await tester.pumpAndSettle();
      expect(
        find.text(
          'Set a timer or reminder that notifies when it finishes',
          skipOffstage: false,
        ),
        findsOneWidget,
      );
    });

    testWidgets('settings tab has PC settings and usage', (tester) async {
      final controller = await pumpHome(tester);
      await tester.tap(
        find.descendant(
          of: find.byType(NavigationBar),
          matching: find.byIcon(Icons.settings_outlined),
        ),
      );
      await tester.pumpAndSettle();

      await tester.ensureVisible(find.text('Private mode'));
      await tester.pumpAndSettle();
      expect(find.text('Private mode'), findsOneWidget);
      expect(find.text('Voice reply', skipOffstage: false), findsOneWidget);
      expect(
        find.text('Ask only when risky', skipOffstage: false),
        findsOneWidget,
      );
      expect(find.text('Usage today', skipOffstage: false), findsWidgets);

      final privateSwitch = find.ancestor(
        of: find.text('Private mode'),
        matching: find.byType(SwitchListTile),
      );
      await tester.tap(
        find.descendant(of: privateSwitch, matching: find.byType(Switch)),
      );
      await tester.pump();
      expect(controller.pcSettings.privateMode, isTrue);
    });

    testWidgets('annotation marker renders on the live picture', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1080, 2000);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final controller = AppController();
      addTearDown(controller.dispose);
      controller.debugSetFrame(_png, 1920, 1080);
      controller.debugHandleEvent(
        const AnnotationReceived(x: 0.5, y: 0.5, label: 'Save button'),
      );
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(body: LiveTab(controller: controller)),
        ),
      );
      await tester.pump();
      expect(find.text('Save button'), findsOneWidget);
      expect(find.text('Marked: Save button'), findsOneWidget);
      expect(find.byTooltip('Show me where'), findsOneWidget);
      controller.dismissAnnotation();
    });
  });
}
