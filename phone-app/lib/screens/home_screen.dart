/// Pairing হয়ে যাওয়ার পরের মূল screen।
///
/// উপরে PC-র অবস্থা (connected / disconnected / sleeping), মাঝে তিনটা
/// tab (Command, Live screen, Setting), আর নিচে বড় লাল Stop button —
/// Stop button সব tab-এ সবসময় দেখা যায়।
library;

import 'package:flutter/material.dart';

import '../protocol.dart';
import '../state/app_controller.dart';
import '../theme/app_theme.dart';
import '../widgets/brand_widgets.dart';
import 'command_tab.dart';
import 'live_tab.dart';
import 'settings_tab.dart';

class HomeScreen extends StatefulWidget {
  const HomeScreen({super.key, required this.controller});

  final AppController controller;

  @override
  State<HomeScreen> createState() => _HomeScreenState();
}

class _HomeScreenState extends State<HomeScreen> {
  int _tab = 0;

  /// Permission/routine dialog একবারে একটাই দেখানো হয়।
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

  /// PC permission চাইলে বা routine-এর প্রস্তাব দিলে dialog দেখিয়ে
  /// জবাবটা PC-তে ফেরত পাঠানো। কোন tab-এ থাকলেও dialog আসবে।
  Future<void> _showNextPrompt() async {
    if (!mounted || _promptShowing) return;
    final controller = widget.controller;
    final s = controller.strings;
    final confirm = controller.pendingConfirm;
    final brainQuestion = confirm == null
        ? controller.pendingBrainQuestion
        : null;
    final routine = (confirm == null && brainQuestion == null)
        ? controller.pendingRoutine
        : null;
    if (confirm == null && brainQuestion == null && routine == null) {
      return;
    }

    _promptFor = confirm ?? brainQuestion ?? routine;
    if (brainQuestion != null) {
      _promptShowing = true;
      final answer = await showDialog<String>(
        context: context,
        // Answer, or say "I don't know" — tapping outside must not
        // leave the PC waiting with nobody answering.
        barrierDismissible: false,
        builder: (context) =>
            _BrainQuestionDialog(question: brainQuestion.question),
      );
      _promptShowing = false;
      if (!mounted) return;
      if (_promptFor == null) return _showNextPromptIfQueued();
      // Null = "I don't know": an empty answer tells the PC to stop
      // instead of guessing.
      controller.answerBrainQuestion(answer ?? '');
      _showNextPromptIfQueued();
      return;
    }

    _promptShowing = true;
    final isConfirm = confirm != null;
    final message = isConfirm ? confirm.message : routine!.message;
    final approved = await showDialog<bool>(
      context: context,
      // বাইরে tap করে এড়িয়ে যাওয়া যাবে না; হ্যাঁ বা না, একটা বাছতেই হবে,
      // নাহলে PC জবাবের অপেক্ষায় ঝুলে থাকবে।
      barrierDismissible: false,
      builder: (context) => AlertDialog(
        title: Text(isConfirm ? s.confirmTitle : s.routineTitle),
        content: Text(
          (message != null && message.trim().isNotEmpty)
              ? message
              : (isConfirm ? s.confirmFallback : s.routineFallback),
        ),
        // Safe answer is the white primary; the risky yes is a
        // red outline (routine Allow: neutral outline).
        actions: [
          FilledButton(
            onPressed: () => Navigator.of(context).pop(false),
            child: Text(isConfirm ? s.noButton : s.routineNotNow),
          ),
          OutlinedButton(
            style: isConfirm
                ? SayDeskButtons.dangerOutline
                : SayDeskButtons.neutralOutline,
            onPressed: () => Navigator.of(context).pop(true),
            child: Text(isConfirm ? s.yesButton : s.routineAllow),
          ),
        ],
      ),
    );
    _promptShowing = false;
    if (!mounted) return;
    if (_promptFor == null) return _showNextPromptIfQueued();

    if (isConfirm) {
      controller.answerConfirm(confirm, approved ?? false);
    } else {
      controller.answerRoutine(approved ?? false);
    }
    _showNextPromptIfQueued();
  }

  /// লাইনে আরেকটা থাকলে সেটাও দেখানো।
  void _showNextPromptIfQueued() {
    final controller = widget.controller;
    if (controller.pendingConfirm != null ||
        controller.pendingBrainQuestion != null ||
        controller.pendingRoutine != null) {
      WidgetsBinding.instance.addPostFrameCallback((_) => _showNextPrompt());
    }
  }

  void _stop() {
    final controller = widget.controller;
    final s = controller.strings;
    final sent = controller.stopAll();
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(content: Text(sent ? s.stopSent : s.notConnectedAction)),
    );
  }

  @override
  Widget build(BuildContext context) {
    final controller = widget.controller;
    return ListenableBuilder(
      listenable: controller,
      builder: (context, _) {
        final s = controller.strings;
        if (_promptShowing) {
          WidgetsBinding.instance.addPostFrameCallback((_) {
            if (mounted) _closeAnsweredPrompt();
          });
        }
        if (controller.pendingConfirm != null ||
            controller.pendingBrainQuestion != null ||
            controller.pendingRoutine != null) {
          WidgetsBinding.instance.addPostFrameCallback(
            (_) => _showNextPrompt(),
          );
        }
        return Scaffold(
          appBar: AppBar(
            title: const Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Mascot(size: 34),
                SizedBox(width: 8),
                SayDeskWordmark(fontSize: 20),
              ],
            ),
            actions: [
              if (controller.isConnected) _StatusPill(controller: controller),
              // Always one tap away. While something runs, the big red
              // bar at the bottom takes its place.
              if (!_running(controller))
                IconButton(
                  tooltip: s.stopButton,
                  onPressed: _stop,
                  icon: const Icon(Icons.stop_circle_outlined),
                  color: const Color(0xFFFCA5A5),
                ),
              const SizedBox(width: 8),
            ],
          ),
          body: AmbientBackground(
            child: Column(
              children: [
                if (!controller.isConnected)
                  _StatusBanner(controller: controller),
                _NoticeBanner(controller: controller),
                _AnnotationBanner(
                  controller: controller,
                  onViewLive: () => setState(() => _tab = 1),
                ),
                _BrainProgressBar(controller: controller),
                Expanded(
                  child: TweenAnimationBuilder<double>(
                    key: ValueKey(_tab),
                    tween: Tween(begin: 0, end: 1),
                    duration: const Duration(milliseconds: 180),
                    curve: Curves.easeOut,
                    builder: (context, opacity, child) =>
                        Opacity(opacity: opacity, child: child),
                    child: IndexedStack(
                      index: _tab,
                      children: [
                        CommandTab(controller: controller),
                        LiveTab(controller: controller),
                        SettingsTab(controller: controller),
                      ],
                    ),
                  ),
                ),
              ],
            ),
          ),
          bottomNavigationBar: DecoratedBox(
            decoration: const BoxDecoration(
              color: SayDeskColors.navySurface,
              border: Border(top: BorderSide(color: SayDeskColors.border)),
            ),
            child: SafeArea(
              top: false,
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  if (_running(controller))
                    Padding(
                      padding: const EdgeInsets.fromLTRB(16, 12, 16, 4),
                      child: GradientButton(
                        onPressed: _stop,
                        icon: Icons.stop_circle_outlined,
                        label: s.stopButton,
                        gradient: SayDeskGradients.danger,
                      ),
                    ),
                  NavigationBar(
                    selectedIndex: _tab,
                    onDestinationSelected: (index) =>
                        setState(() => _tab = index),
                    destinations: [
                      NavigationDestination(
                        icon: const Icon(Icons.terminal_outlined),
                        selectedIcon: const Icon(Icons.terminal_outlined),
                        label: s.tabCommand,
                      ),
                      NavigationDestination(
                        icon: const Icon(Icons.monitor_outlined),
                        selectedIcon: const Icon(Icons.monitor_outlined),
                        label: s.tabLive,
                      ),
                      NavigationDestination(
                        icon: const Icon(Icons.settings_outlined),
                        selectedIcon: const Icon(Icons.settings_outlined),
                        label: s.tabSettings,
                      ),
                    ],
                  ),
                ],
              ),
            ),
          ),
        );
      },
    );
  }
}

bool _running(AppController controller) =>
    controller.brainWorking || controller.voiceActive;

/// Connected: one small line in the top bar is enough.
class _StatusPill extends StatelessWidget {
  const _StatusPill({required this.controller});

  final AppController controller;

  @override
  Widget build(BuildContext context) {
    final s = controller.strings;
    final locked = controller.pcState == PcState.locked;
    final name = controller.pcName?.trim() ?? '';
    final state = locked ? s.statusLocked : s.statusConnected;
    final label = locked || name.isEmpty ? state : name;
    return Semantics(
      label: [state, name, ?controller.routeLabel].join(', '),
      excludeSemantics: true,
      child: Tooltip(
        message: [state, name, ?controller.routeLabel].join('\n'),
        triggerMode: TooltipTriggerMode.tap,
        child: Container(
          constraints: const BoxConstraints(maxWidth: 170, minHeight: 36),
          padding: const EdgeInsets.symmetric(horizontal: 12),
          decoration: BoxDecoration(
            color: SayDeskColors.navySurface,
            borderRadius: BorderRadius.circular(SayDeskRadius.pill),
            border: Border.all(color: SayDeskColors.border),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              StatusDot(
                color: locked ? SayDeskColors.warning : SayDeskColors.success,
                size: 8,
              ),
              const SizedBox(width: 8),
              Flexible(
                child: Text(
                  label,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(
                    fontSize: 13,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// No connection: what is wrong and one button that helps.
class _StatusBanner extends StatelessWidget {
  const _StatusBanner({required this.controller});

  final AppController controller;

  @override
  Widget build(BuildContext context) {
    final s = controller.strings;
    final (
      Color color,
      IconData icon,
      String text,
    ) = switch (controller.linkState) {
      LinkState.connected =>
        controller.pcState == PcState.locked
            ? (SayDeskColors.warning, Icons.lock_outlined, s.statusLocked)
            : (
                SayDeskColors.success,
                Icons.check_circle_outline,
                s.statusConnected,
              ),
      LinkState.connecting => (
        SayDeskColors.warning,
        Icons.sync,
        s.statusConnecting,
      ),
      LinkState.reconnecting => (
        SayDeskColors.warning,
        Icons.sync_problem,
        s.statusReconnecting,
      ),
      LinkState.pcOffline => (
        SayDeskColors.textSecondary,
        Icons.desktop_access_disabled_outlined,
        s.statusPcOffline,
      ),
      LinkState.disconnected =>
        controller.pcState == PcState.sleeping
            ? (
                SayDeskColors.textSecondary,
                Icons.bedtime_outlined,
                s.statusSleeping,
              )
            : (
                SayDeskColors.danger,
                Icons.cloud_off_outlined,
                s.statusDisconnected,
              ),
    };

    final pcName = controller.pcName;
    final subtitle = [
      if (pcName != null && pcName.isNotEmpty) pcName,
      ?controller.routeLabel,
      if (controller.linkState == LinkState.pcOffline) s.pcOfflineNote,
      if (controller.linkState == LinkState.disconnected &&
          controller.pcState == PcState.sleeping)
        s.wakeNote,
    ].join('  •  ');

    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 4, 16, 0),
      child: GlassCard(
        padding: const EdgeInsets.fromLTRB(16, 4, 4, 4),
        child: Row(
          children: [
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    children: [
                      Icon(icon, color: color, size: 19),
                      const SizedBox(width: 8),
                      Flexible(
                        child: Text(
                          text,
                          style: const TextStyle(
                            fontSize: 16,
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                      ),
                    ],
                  ),
                  if (subtitle.isNotEmpty) ...[
                    const SizedBox(height: 4),
                    Text(
                      subtitle,
                      style: const TextStyle(
                        color: SayDeskColors.textSecondary,
                        fontSize: 13,
                      ),
                    ),
                  ],
                ],
              ),
            ),
            if (!controller.isConnected &&
                controller.linkState != LinkState.connecting)
              TextButton(
                onPressed: controller.reconnect,
                child: Text(s.reconnect),
              ),
          ],
        ),
      ),
    );
  }
}

/// News from the PC (timer finished, reminder, routine note):
/// a banner that stays until dismissed or 20 seconds pass. The
/// same news is in the log and, with permission, a notification.
class _NoticeBanner extends StatelessWidget {
  const _NoticeBanner({required this.controller});

  final AppController controller;

  @override
  Widget build(BuildContext context) {
    final notice = controller.notice;
    final message = notice?.message?.trim() ?? '';
    if (notice == null || message.isEmpty) return const SizedBox.shrink();
    final s = controller.strings;
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 12, 16, 0),
      child: GlassCard(
        accentBorder: true,
        padding: const EdgeInsets.fromLTRB(16, 12, 8, 12),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Icon(
              notice.isTimer
                  ? Icons.timer_outlined
                  : Icons.notifications_outlined,
              color: SayDeskColors.lilac,
            ),
            const SizedBox(width: 12),
            Expanded(
              child: Semantics(
                liveRegion: true,
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      notice.title ??
                          (notice.isTimer ? s.timerNoticeTitle : s.noticeTitle),
                      style: const TextStyle(fontWeight: FontWeight.w600),
                    ),
                    const SizedBox(height: 2),
                    Text(message),
                  ],
                ),
              ),
            ),
            IconButton(
              icon: const Icon(Icons.close),
              tooltip: s.dismissButton,
              onPressed: controller.dismissNotice,
            ),
          ],
        ),
      ),
    );
  }
}

/// "Show me where" mark arrived: say what was marked and offer
/// the live screen, where the marker is drawn on the picture.
class _AnnotationBanner extends StatelessWidget {
  const _AnnotationBanner({required this.controller, required this.onViewLive});

  final AppController controller;
  final VoidCallback onViewLive;

  @override
  Widget build(BuildContext context) {
    final annotation = controller.annotation;
    if (annotation == null) return const SizedBox.shrink();
    final s = controller.strings;
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 12, 16, 0),
      child: GlassCard(
        padding: const EdgeInsets.fromLTRB(16, 12, 8, 12),
        child: Row(
          children: [
            const Icon(Icons.my_location_outlined, color: SayDeskColors.cyan),
            const SizedBox(width: 12),
            Expanded(
              child: Text(
                annotation.label.isEmpty
                    ? s.marked('')
                    : s.marked(annotation.label),
                style: const TextStyle(fontWeight: FontWeight.w600),
              ),
            ),
            TextButton(onPressed: onViewLive, child: Text(s.viewLiveButton)),
            IconButton(
              icon: const Icon(Icons.close),
              tooltip: s.clearMarkButton,
              onPressed: controller.dismissAnnotation,
            ),
          ],
        ),
      ),
    );
  }
}

/// Brain loop progress: which brain is running, the latest step,
/// the steps so far with durations, a paused banner with Resume,
/// a note when the task was redirected, and Pause / Change task /
/// Stop while it works. Hidden when there is nothing to show.
class _BrainProgressBar extends StatelessWidget {
  const _BrainProgressBar({required this.controller});

  final AppController controller;

  Future<void> _redirect(BuildContext context) async {
    final s = controller.strings;
    final goal = await showDialog<String>(
      context: context,
      builder: (context) => _RedirectDialog(
        title: s.redirectTitle,
        hint: s.redirectHint,
        sendLabel: s.redirectButton,
        cancelLabel: s.cancel,
      ),
    );
    if (goal != null && goal.trim().isNotEmpty) {
      controller.redirectBrain(goal);
    }
  }

  String _durationLabel(Duration duration) {
    if (duration.inMinutes >= 1) {
      return '${duration.inMinutes}m ${duration.inSeconds % 60}s';
    }
    if (duration.inSeconds >= 1) return '${duration.inSeconds}s';
    // Nobody waits for a tenth of a second.
    if (duration.inMilliseconds < 100) return '';
    return '0.${duration.inMilliseconds ~/ 100}s';
  }

  @override
  Widget build(BuildContext context) {
    final progress = controller.brainProgress;
    final brainLine = controller.brainLine;
    final paused = controller.brainPaused;
    final redirected = controller.brainRedirectedGoal;
    if (progress == null && brainLine == null && !paused) {
      return const SizedBox.shrink();
    }
    final s = controller.strings;
    final theme = Theme.of(context);
    final showBrainLine = brainLine != null && brainLine != progress;
    final steps = controller.brainSteps;
    final shownSteps = steps.length > 5
        ? steps.sublist(steps.length - 5)
        : steps;
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 12, 16, 0),
      child: GlassCard(
        padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 12),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Expanded(
                  child: Semantics(
                    liveRegion: true,
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        if (showBrainLine)
                          Text(
                            brainLine,
                            style: theme.textTheme.bodySmall?.copyWith(
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                        if (paused)
                          Text(
                            controller.brainPauseReason ?? s.pausedTitle,
                            style: const TextStyle(
                              fontSize: 14,
                              fontWeight: FontWeight.w700,
                              color: SayDeskColors.warning,
                            ),
                          )
                        else if (progress != null)
                          Text(
                            progress,
                            style: const TextStyle(
                              fontSize: 14,
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                        if (redirected != null && redirected.isNotEmpty)
                          Padding(
                            padding: const EdgeInsets.only(top: 2),
                            child: Text(
                              s.redirected(redirected),
                              style: const TextStyle(
                                color: SayDeskColors.textSecondary,
                                fontSize: 13,
                              ),
                            ),
                          ),
                      ],
                    ),
                  ),
                ),
                if (progress != null && !paused)
                  const Padding(
                    padding: EdgeInsets.only(top: 2),
                    child: SizedBox(
                      width: 16,
                      height: 16,
                      child: CircularProgressIndicator(strokeWidth: 2),
                    ),
                  ),
                if (paused)
                  const Icon(
                    Icons.pause_circle_outline,
                    color: SayDeskColors.warning,
                  ),
              ],
            ),
            if (shownSteps.length > 1) ...[
              const SizedBox(height: 10),
              Text(
                s.stepsTitle,
                style: const TextStyle(
                  color: SayDeskColors.textSecondary,
                  fontSize: 12,
                  fontWeight: FontWeight.w600,
                ),
              ),
              const SizedBox(height: 4),
              for (final step in shownSteps)
                Padding(
                  padding: const EdgeInsets.symmetric(vertical: 2),
                  child: Row(
                    children: [
                      Icon(
                        step.duration == null && !paused
                            ? Icons.sync
                            : Icons.check_circle_outline,
                        size: 15,
                        color: SayDeskColors.textSecondary,
                      ),
                      const SizedBox(width: 8),
                      Expanded(
                        child: Text(
                          step.message,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(fontSize: 13),
                        ),
                      ),
                      if (step.duration != null)
                        Text(
                          _durationLabel(step.duration!),
                          style: const TextStyle(
                            color: SayDeskColors.textSecondary,
                            fontSize: 12,
                          ),
                        ),
                    ],
                  ),
                ),
            ],
            if (controller.brainWorking) ...[
              const SizedBox(height: 12),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  if (paused)
                    FilledButton.icon(
                      onPressed: controller.resumeBrain,
                      icon: const Icon(Icons.play_arrow),
                      label: Text(s.resumeButton),
                    )
                  else
                    OutlinedButton.icon(
                      onPressed: controller.pauseBrain,
                      icon: const Icon(Icons.pause),
                      label: Text(s.pauseButton),
                    ),
                  OutlinedButton.icon(
                    onPressed: () => _redirect(context),
                    icon: const Icon(Icons.swap_horiz_outlined),
                    label: Text(s.redirectButton),
                  ),
                ],
              ),
            ],
          ],
        ),
      ),
    );
  }
}

class _RedirectDialog extends StatefulWidget {
  const _RedirectDialog({
    required this.title,
    required this.hint,
    required this.sendLabel,
    required this.cancelLabel,
  });

  final String title;
  final String hint;
  final String sendLabel;
  final String cancelLabel;

  @override
  State<_RedirectDialog> createState() => _RedirectDialogState();
}

class _RedirectDialogState extends State<_RedirectDialog> {
  final TextEditingController _goal = TextEditingController();

  @override
  void dispose() {
    _goal.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return AlertDialog(
      title: Text(widget.title),
      content: TextField(
        controller: _goal,
        autofocus: true,
        minLines: 1,
        maxLines: 3,
        textInputAction: TextInputAction.send,
        onSubmitted: (value) {
          if (value.trim().isNotEmpty) Navigator.of(context).pop(value);
        },
        onChanged: (_) => setState(() {}),
        decoration: InputDecoration(hintText: widget.hint),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: Text(widget.cancelLabel),
        ),
        FilledButton(
          onPressed: _goal.text.trim().isEmpty
              ? null
              : () => Navigator.of(context).pop(_goal.text),
          child: Text(widget.sendLabel),
        ),
      ],
    );
  }
}

/// The brain asks one short question. The user types an answer, or
/// taps "I don't know" (pops null, sent as an empty answer so the
/// PC stops instead of guessing).
class _BrainQuestionDialog extends StatefulWidget {
  const _BrainQuestionDialog({required this.question});

  final String question;

  @override
  State<_BrainQuestionDialog> createState() => _BrainQuestionDialogState();
}

class _BrainQuestionDialogState extends State<_BrainQuestionDialog> {
  final TextEditingController _answer = TextEditingController();

  @override
  void dispose() {
    _answer.dispose();
    super.dispose();
  }

  void _send() {
    final text = _answer.text.trim();
    if (text.isEmpty) return;
    Navigator.of(context).pop(text);
  }

  @override
  Widget build(BuildContext context) {
    return AlertDialog(
      title: const Text('One question'),
      content: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(widget.question),
          const SizedBox(height: 16),
          TextField(
            controller: _answer,
            autofocus: true,
            minLines: 1,
            maxLines: 3,
            textInputAction: TextInputAction.send,
            onSubmitted: (_) => _send(),
            onChanged: (_) => setState(() {}),
            decoration: const InputDecoration(hintText: 'Type your answer'),
          ),
        ],
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: const Text("I don't know"),
        ),
        FilledButton(
          onPressed: _answer.text.trim().isEmpty ? null : _send,
          child: const Text('Send answer'),
        ),
      ],
    );
  }
}
