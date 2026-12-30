/// Brain loop on the phone: brain_progress (one replace-line),
/// the "Brain: ..." line, and brain_question -> brain_answer.
/// Old PCs never send these, so nothing here may break the old flow.
library;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:remote_pc_agent/protocol.dart';
import 'package:remote_pc_agent/screens/home_screen.dart';
import 'package:remote_pc_agent/state/app_controller.dart';

void main() {
  group('brain messages from the PC', () {
    test('brain_progress decodes, empty progress is dropped', () {
      final event = decodePcMessage(
        '{"type":"brain_progress","message":"Opening Chrome"}',
      );
      expect(event, isA<BrainProgress>());
      expect((event! as BrainProgress).message, 'Opening Chrome');
      expect(
        decodePcMessage('{"type":"brain_progress","message":"  "}'),
        isNull,
      );
      expect(decodePcMessage('{"type":"brain_progress"}'), isNull);
    });

    test('brain_question decodes id + question (message fallback too)', () {
      final event = decodePcMessage(
        '{"type":"brain_question","id":"q1",'
        '"question":"Which file did you mean?",'
        '"message":"Which file did you mean?"}',
      );
      expect(event, isA<BrainQuestion>());
      final question = event! as BrainQuestion;
      expect(question.id, 'q1');
      expect(question.question, 'Which file did you mean?');

      final fallback =
          decodePcMessage(
                '{"type":"brain_question","id":7,"message":"Open it here?"}',
              )!
              as BrainQuestion;
      expect(fallback.id, '7');
      expect(fallback.question, 'Open it here?');

      expect(decodePcMessage('{"type":"brain_question","id":"q2"}'), isNull);
    });

    test('brain_answer goes back in the exact wire shape', () {
      expect(PhoneMessages.brainAnswer('q1', 'The big one'), {
        'type': 'brain_answer',
        'id': 'q1',
        'answer': 'The big one',
      });
      // Empty answer = "I don't know"; the PC stops, never guesses.
      expect(PhoneMessages.brainAnswer('q1', ''), {
        'type': 'brain_answer',
        'id': 'q1',
        'answer': '',
      });
    });
  });

  group('brain state in the controller', () {
    test('progress replaces itself, Brain line stays, result clears', () {
      final controller = AppController();
      addTearDown(controller.dispose);

      expect(controller.brainProgress, isNull);
      expect(controller.brainLine, isNull);

      controller.debugHandleEvent(
        const BrainProgress(
          message: 'Brain: Gemini free - long tasks may struggle',
        ),
      );
      expect(controller.brainLine, startsWith('Brain: Gemini free'));

      controller.debugHandleEvent(
        const BrainProgress(message: 'Looking at the screen'),
      );
      expect(controller.brainProgress, 'Looking at the screen');
      expect(controller.brainLine, startsWith('Brain: Gemini free'));

      controller.debugHandleEvent(
        const BrainProgress(message: 'Opening Chrome'),
      );
      // Replaced, not stacked; and not spammed into the log.
      expect(controller.brainProgress, 'Opening Chrome');
      expect(controller.log, isEmpty);

      controller.debugHandleEvent(
        const BrainProgress(message: 'Switching brain - Brain: ChatGPT'),
      );
      expect(controller.brainLine, 'Brain: ChatGPT');

      controller.debugHandleEvent(
        const ResultReceived(ok: true, message: 'Done'),
      );
      expect(controller.brainProgress, isNull);
      expect(controller.brainLine, 'Brain: ChatGPT');
    });

    test('question queues, answering clears it', () {
      final controller = AppController();
      addTearDown(controller.dispose);

      controller.debugHandleEvent(
        const BrainQuestion(id: 'q1', question: 'Which one?'),
      );
      expect(controller.pendingBrainQuestion?.id, 'q1');

      controller.answerBrainQuestion('  The first one  ');
      expect(controller.pendingBrainQuestion, isNull);

      // Answering with nothing pending is a no-op, never a crash.
      controller.answerBrainQuestion('again');
      expect(controller.pendingBrainQuestion, isNull);
    });
  });

  group('brain UI', () {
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

    testWidgets('progress bar shows Brain line + latest progress only', (
      tester,
    ) async {
      final controller = await pumpHome(tester);
      expect(find.byIcon(Icons.psychology), findsNothing);

      controller.debugHandleEvent(
        const BrainProgress(message: 'Brain: ChatGPT'),
      );
      await tester.pump();
      // Shown once, not duplicated as brain line + progress.
      expect(find.text('Brain: ChatGPT'), findsOneWidget);

      controller.debugHandleEvent(
        const BrainProgress(message: 'Opening Chrome'),
      );
      await tester.pump();
      expect(find.text('Brain: ChatGPT'), findsOneWidget);
      expect(find.text('Opening Chrome'), findsOneWidget);

      controller.debugHandleEvent(
        const BrainProgress(message: 'Clicking the search box'),
      );
      await tester.pump();
      // The headline moved on; the earlier step stays in the
      // steps list with its duration.
      expect(find.text('Clicking the search box'), findsWidgets);
      expect(find.text('Steps so far'), findsNothing);
      await tester.tap(find.text('Clicking the search box'));
      await tester.pump();
      expect(find.text('Steps so far'), findsOneWidget);
      expect(find.text('Opening Chrome'), findsOneWidget);
    });

    testWidgets('question dialog: type an answer and send it', (tester) async {
      final controller = await pumpHome(tester);

      controller.debugHandleEvent(
        const BrainQuestion(id: 'q1', question: 'Which file did you mean?'),
      );
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 300));

      expect(find.text('One question'), findsOneWidget);
      expect(find.text('Which file did you mean?'), findsOneWidget);
      // Send stays disabled until something is typed.
      final send = tester.widget<FilledButton>(
        find.widgetWithText(FilledButton, 'Answer'),
      );
      expect(send.onPressed, isNull);

      await tester.enterText(find.byType(TextField).last, 'report.pdf');
      await tester.pump();
      await tester.tap(find.text('Answer'));
      await tester.pumpAndSettle();

      expect(find.text('One question'), findsNothing);
      expect(controller.pendingBrainQuestion, isNull);
    });

    testWidgets('question dialog: I don\'t know closes it too', (tester) async {
      final controller = await pumpHome(tester);

      controller.debugHandleEvent(
        const BrainQuestion(id: 'q2', question: 'Delete both files?'),
      );
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 300));
      expect(find.text('Delete both files?'), findsOneWidget);

      await tester.tap(find.text("I don't know"));
      await tester.pumpAndSettle();

      expect(find.text('One question'), findsNothing);
      expect(controller.pendingBrainQuestion, isNull);
    });
  });
}
