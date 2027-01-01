/// The app once it is paired: which PC on top, the open tab in the
/// middle, and under it the work that runs now with its Stop, on every
/// tab in the same place.
library;

import 'package:flutter/material.dart';

import '../l10n/strings.dart';
import '../protocol.dart';
import '../state/app_controller.dart';
import '../state/file_transfers.dart';
import '../theme/app_theme.dart';
import '../widgets/brand_widgets.dart';
import '../widgets/job_bar.dart';
import 'files_page.dart';
import 'live_tab.dart';
import 'settings_tab.dart';
import 'talk_tab.dart';

class HomeScreen extends StatefulWidget {
  const HomeScreen({super.key, required this.controller});

  final AppController controller;

  @override
  State<HomeScreen> createState() => _HomeScreenState();
}

class _HomeScreenState extends State<HomeScreen> {
  int _tab = 0;

  /// One question at a time.
  bool _promptShowing = false;

  /// The question in the open dialog. When it was answered on the
  /// bubble, or the PC gave up waiting, the dialog closes by itself.
  Object? _promptFor;

  void _closeAnsweredPrompt() {
    final shown = _promptFor;
    final controller = widget.controller;
    if (!_promptShowing ||
        shown == null ||
        identical(shown, controller.pendingConfirm) ||
        identical(shown, controller.pendingBrainQuestion) ||
        identical(shown, controller.pendingRoutine)) {
      return;
    }
    _promptFor = null;
    Navigator.of(context, rootNavigator: true).pop();
  }

  Future<void> _showNextPrompt() async {
    if (!mounted || _promptShowing) return;
    final controller = widget.controller;
    final confirm = controller.pendingConfirm;
    final question = confirm == null ? controller.pendingBrainQuestion : null;
    final routine = confirm == null && question == null
        ? controller.pendingRoutine
        : null;
    final what = confirm ?? question ?? routine;
    if (what == null) return;

    _promptFor = what;
    _promptShowing = true;
    final s = controller.strings;
    final answer = await showDialog<Object>(
      context: context,
      // An answer is needed: the PC waits for it.
      barrierDismissible: false,
      builder: (context) => question != null
          ? TextDialog(
              title: s.questionTitle,
              body: question.question,
              hint: s.questionHint,
              send: s.sendAnswer,
              cancel: s.iDontKnow,
            )
          : _YesNoDialog(
              title: confirm != null ? s.confirmTitle : s.routineTitle,
              body: _or(
                confirm?.message ?? routine?.message,
                confirm != null ? s.confirmFallback : s.routineFallback,
              ),
              yes: confirm == null ? s.allow : _or(confirm.yes, s.yes),
              no: confirm == null ? s.notNow : s.no,
              risky: confirm != null,
            ),
    );
    _promptShowing = false;
    if (!mounted) return;
    // Null: it closed because it was answered somewhere else.
    if (_promptFor != null) {
      if (confirm != null) {
        controller.answerConfirm(confirm, answer == true);
      } else if (question != null) {
        // Empty = "I don't know": the PC stops instead of guessing.
        controller.answerBrainQuestion(answer is String ? answer : '');
      } else {
        controller.answerRoutine(answer == true);
      }
    }
    if (_somethingAsked) {
      WidgetsBinding.instance.addPostFrameCallback((_) => _showNextPrompt());
    }
  }

  static String _or(String? text, String fallback) =>
      text == null || text.trim().isEmpty ? fallback : text;

  bool get _somethingAsked {
    final c = widget.controller;
    return c.pendingConfirm != null ||
        c.pendingBrainQuestion != null ||
        c.pendingRoutine != null;
  }

  void _afterBuild() {
    if (!mounted) return;
    if (_promptShowing) _closeAnsweredPrompt();
    if (_somethingAsked) _showNextPrompt();
    final tab = widget.controller.takeOpenTab();
    if (tab != null) setState(() => _tab = tab == 'screen' ? 1 : 0);
  }

  @override
  Widget build(BuildContext context) {
    final controller = widget.controller;
    return ListenableBuilder(
      listenable: controller,
      builder: (context, _) {
        final s = controller.strings;
        final c = context.look;
        WidgetsBinding.instance.addPostFrameCallback((_) => _afterBuild());
        return Scaffold(
          body: SafeArea(
            bottom: false,
            child: LayoutBuilder(
              builder: (context, room) => Column(
                children: [
                  _PcBar(controller: controller),
                  // On its side with the keyboard open there is room for
                  // the text box only.
                  if (room.maxHeight >= 200)
                    ConstrainedBox(
                      constraints: BoxConstraints(
                        maxHeight: room.maxHeight * 0.45,
                      ),
                      child: SingleChildScrollView(
                        child: _Strips(
                          controller: controller,
                          onSeeScreen: _tab == 1
                              ? null
                              : () => setState(() => _tab = 1),
                        ),
                      ),
                    ),
                  Expanded(
                    child: IndexedStack(
                      index: _tab,
                      children: [
                        TalkTab(controller: controller),
                        LiveTab(controller: controller),
                        SettingsTab(controller: controller),
                      ],
                    ),
                  ),
                ],
              ),
            ),
          ),
          bottomNavigationBar: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              if (controller.running) JobBar(controller: controller),
              Divider(color: c.line),
              NavigationBar(
                selectedIndex: _tab,
                onDestinationSelected: (index) => setState(() => _tab = index),
                destinations: [
                  NavigationDestination(
                    icon: const Icon(Icons.chat_bubble_outline),
                    selectedIcon: const Icon(Icons.chat_bubble),
                    label: s.tabTalk,
                  ),
                  NavigationDestination(
                    icon: const Icon(Icons.monitor_outlined),
                    selectedIcon: const Icon(Icons.monitor),
                    label: s.tabScreen,
                  ),
                  NavigationDestination(
                    icon: const Icon(Icons.settings_outlined),
                    selectedIcon: const Icon(Icons.settings),
                    label: s.tabSettings,
                  ),
                ],
              ),
            ],
          ),
        );
      },
    );
  }
}

class _YesNoDialog extends StatelessWidget {
  const _YesNoDialog({
    required this.title,
    required this.body,
    required this.yes,
    required this.no,
    required this.risky,
  });

  final String title;
  final String body;
  final String yes;
  final String no;
  final bool risky;

  @override
  Widget build(BuildContext context) => AlertDialog(
    title: Text(title),
    content: SingleChildScrollView(child: Text(body)),
    actions: [
      if (risky)
        DangerButton(
          label: yes,
          onPressed: () => Navigator.of(context).pop(true),
        )
      else
        OutlinedButton(
          onPressed: () => Navigator.of(context).pop(true),
          child: Text(yes),
        ),
      FilledButton(
        onPressed: () => Navigator.of(context).pop(false),
        child: Text(no),
      ),
    ],
  );
}

/// The state of the connection in words, with its colour.
(Color, String) linkInWords(AppController controller, Look c) {
  final s = controller.strings;
  return switch (controller.linkState) {
    LinkState.connected when controller.pcState == PcState.locked => (
      c.warning,
      s.locked,
    ),
    LinkState.connected => (
      c.success,
      [s.connected, ?controller.routeLabel].join(', '),
    ),
    LinkState.connecting => (c.warning, s.connecting),
    LinkState.reconnecting => (c.warning, s.reconnecting),
    LinkState.pcOffline => (c.dim, s.pcOffline),
    LinkState.disconnected when controller.pcState == PcState.sleeping => (
      c.dim,
      s.sleeping,
    ),
    LinkState.disconnected => (c.dangerText, s.disconnected),
  };
}

/// Which PC this is and how it is. Opens what can be done to it.
class _PcBar extends StatelessWidget {
  const _PcBar({required this.controller});

  final AppController controller;

  @override
  Widget build(BuildContext context) {
    final type = Theme.of(context).textTheme;
    final c = context.look;
    final (colour, state) = linkInWords(controller, c);
    final name = controller.pcName?.trim() ?? '';
    return Semantics(
      button: true,
      child: InkWell(
        onTap: () => showModalBottomSheet<void>(
          context: context,
          builder: (_) => _PcSheet(controller: controller),
        ),
        child: Container(
          constraints: const BoxConstraints(minHeight: 64),
          padding: const EdgeInsets.symmetric(
            horizontal: Gap.edge,
            vertical: Gap.s,
          ),
          decoration: BoxDecoration(
            border: Border(bottom: BorderSide(color: c.line)),
          ),
          child: Row(
            children: [
              const Mark(size: 28, flush: true),
              const SizedBox(width: Gap.m),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      name.isEmpty ? 'SayDesk' : name,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: type.titleMedium,
                    ),
                    Row(
                      children: [
                        StatusDot(color: colour),
                        const SizedBox(width: Gap.s),
                        Flexible(
                          child: Text(
                            state,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: type.bodySmall,
                          ),
                        ),
                      ],
                    ),
                  ],
                ),
              ),
              Icon(Icons.expand_more, color: c.dim),
            ],
          ),
        ),
      ),
    );
  }
}

/// Lock, sleep, stop, disconnect: rare, and one tap from every tab.
class _PcSheet extends StatelessWidget {
  const _PcSheet({required this.controller});

  final AppController controller;

  Future<void> _ask(
    BuildContext context,
    String action,
    String label,
    String title,
    String body,
  ) async {
    final s = controller.strings;
    final yes = await askFirst(
      context,
      title: title,
      body: body,
      yes: label,
      no: s.no,
    );
    if (!yes || !context.mounted) return;
    final sent = controller.sendAction(action, label, confirmed: true);
    _close(context, sent ? null : s.connectFirst);
  }

  static void _close(BuildContext context, String? message) {
    final messenger = ScaffoldMessenger.of(context);
    Navigator.of(context).pop();
    if (message != null) {
      messenger.showSnackBar(SnackBar(content: Text(message)));
    }
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: controller,
    builder: (context, _) {
      final s = controller.strings;
      final on = controller.isConnected;
      Widget row(IconData icon, String label, VoidCallback? onTap) => ListTile(
        contentPadding: const EdgeInsets.symmetric(horizontal: Gap.edge),
        leading: Icon(icon),
        title: Text(label),
        enabled: onTap != null,
        onTap: onTap,
      );
      return SafeArea(
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              row(
                Icons.stop_circle_outlined,
                s.stopEverything,
                on
                    ? () => _close(
                        context,
                        controller.stopAll() ? s.stopSent : s.connectFirst,
                      )
                    : null,
              ),
              row(
                Icons.lock_outline,
                s.lockPc,
                on
                    ? () => _ask(
                        context,
                        'lock',
                        s.lockPc,
                        s.lockTitle,
                        s.lockBody,
                      )
                    : null,
              ),
              row(
                Icons.bedtime_outlined,
                s.sleepPc,
                on
                    ? () => _ask(
                        context,
                        'sleep',
                        s.sleepPc,
                        s.sleepTitle,
                        s.sleepBody,
                      )
                    : null,
              ),
              if (controller.canWakePc)
                row(Icons.wb_sunny_outlined, s.wakePc, () async {
                  final why = await controller.wakePc();
                  if (context.mounted) _close(context, why ?? s.wakeSent);
                }),
              if (controller.linkState == LinkState.disconnected)
                row(Icons.link, s.reconnect, () {
                  controller.reconnect();
                  _close(context, null);
                })
              else
                row(Icons.link_off, s.disconnect, () {
                  controller.disconnect();
                  _close(context, null);
                }),
              const SizedBox(height: Gap.s),
            ],
          ),
        ),
      );
    },
  );
}

/// What needs a look now, one under the other: no connection, a locked
/// PC, news, a mark on the screen, files.
class _Strips extends StatelessWidget {
  /// So many files at once are still a help and no wall.
  static const _strips = 2;

  const _Strips({required this.controller, required this.onSeeScreen});

  final AppController controller;
  final VoidCallback? onSeeScreen;

  void _say(BuildContext context, String? message) {
    if (message == null || !context.mounted) return;
    ScaffoldMessenger.of(context)
        .showSnackBar(SnackBar(content: Text(message)));
  }

  @override
  Widget build(BuildContext context) {
    final s = controller.strings;
    final c = context.look;
    final type = Theme.of(context).textTheme;
    final notice = controller.notice;
    final news = notice?.message?.trim() ?? '';
    final mark = controller.annotation;
    return Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        if (!controller.isConnected &&
            controller.linkState != LinkState.connecting)
          _offline(context, s, c, type)
        else if (controller.isConnected && controller.pcState == PcState.locked)
          Strip(
            colour: c.warning,
            child: Text(s.lockedNote, style: type.bodyMedium),
          ),
        if (news.isNotEmpty)
          Strip(
            onClose: controller.dismissNotice,
            closeTooltip: s.close,
            child: Semantics(
              liveRegion: true,
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    notice?.title ??
                        (notice!.isTimer ? s.timerNotice : s.newsNotice),
                    style: type.titleSmall,
                  ),
                  Text(news),
                ],
              ),
            ),
          ),
        if (mark != null && onSeeScreen != null)
          Strip(
            onClose: controller.dismissAnnotation,
            closeTooltip: s.clearMark,
            actions: [
              FilledButton(onPressed: onSeeScreen, child: Text(s.seeIt)),
            ],
            child: Text(s.marked(mark.label), style: type.titleSmall),
          ),
        // A few; the rest is on the page of files.
        for (final move in controller.fileMoves.take(_strips))
          _FileStrip(controller: controller, move: move),
        if (controller.fileMoves.length > _strips)
          TextButton(
            onPressed: () => Navigator.of(context).push(
              MaterialPageRoute<void>(
                builder: (_) => FilesPage(controller: controller),
              ),
            ),
            child: Text(s.moreFiles(controller.fileMoves.length - _strips)),
          ),
      ],
    );
  }

  Widget _offline(BuildContext context, AppStrings s, Look c, TextTheme type) {
    // The bar above says the state; here is what it means.
    final note = switch (controller.linkState) {
      LinkState.pcOffline => s.pcOfflineNote,
      _ when controller.pcState == PcState.sleeping => s.pcOfflineNote,
      LinkState.reconnecting => s.waitNote,
      _ => s.connectFirst,
    };
    return Strip(
      colour: c.warning,
      actions: [
        FilledButton(onPressed: controller.reconnect, child: Text(s.reconnect)),
        if (controller.canWakePc)
          OutlinedButton(
            onPressed: () async {
              final why = await controller.wakePc();
              if (context.mounted) _say(context, why ?? s.wakeSent);
            },
            child: Text(s.wakePc),
          ),
      ],
      child: Semantics(
        liveRegion: true,
        child: Text(note, style: type.bodyMedium),
      ),
    );
  }
}

class _FileStrip extends StatelessWidget {
  const _FileStrip({required this.controller, required this.move});

  final AppController controller;
  final FileMove move;

  @override
  Widget build(BuildContext context) {
    final s = controller.strings;
    switch (move.state) {
      case MoveState.offered:
        return Strip(
          actions: [
            FilledButton(
              onPressed: () => controller.acceptFile(move),
              child: Text(s.saveFile),
            ),
            TextButton(
              onPressed: () => controller.cancelFile(move),
              child: Text(s.noThanks),
            ),
          ],
          child: Text(s.fileOffered(move.name, sizeInWords(move.size))),
        );
      case MoveState.moving:
        return Strip(
          onClose: () => controller.cancelFile(move),
          closeTooltip: s.cancel,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                move.toPc ? s.sendingFile(move.name) : s.gettingFile(move.name),
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
              ),
              const SizedBox(height: Gap.s),
              LinearProgressIndicator(value: move.part),
              const SizedBox(height: Gap.xs),
              Text(
                controller.isConnected
                    ? '${sizeInWords(move.safe)} / ${sizeInWords(move.size)}'
                    : s.waitsForPc,
                style: Theme.of(context).textTheme.bodySmall,
              ),
            ],
          ),
        );
      case MoveState.done:
        return Strip(
          onClose: () => controller.dismissFile(move),
          closeTooltip: s.close,
          actions: [
            if (!move.toPc)
              OutlinedButton(
                onPressed: () => controller.openFile(move),
                child: Text(s.openFile),
              ),
          ],
          child: Text(
            move.toPc ? s.fileOnPc(move.name) : s.fileOnPhone(move.name),
          ),
        );
      case MoveState.failed:
        return Strip(
          colour: context.look.dangerText,
          onClose: () => controller.dismissFile(move),
          closeTooltip: s.close,
          child: Text(
            [
              s.fileFailed(move.name),
              if (move.message.isNotEmpty) move.message,
            ].join(' '),
          ),
        );
    }
  }
}
