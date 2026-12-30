/// The work that runs now: what it does, Pause, Change and Stop. Shown
/// over the tabs, so Stop is always in the same place.
library;

import 'package:flutter/material.dart';

import '../state/app_controller.dart';
import '../theme/app_theme.dart';
import 'brand_widgets.dart';

/// Beside every Stop while a talk runs: SayDesk hears nothing until it
/// is pressed again. The work goes on.
class MuteButton extends StatelessWidget {
  const MuteButton({super.key, required this.controller});

  final AppController controller;

  @override
  Widget build(BuildContext context) {
    final s = controller.strings;
    final muted = controller.voiceMuted;
    final icon = Icon(muted ? Icons.mic_off : Icons.mic_none);
    final label = Text(muted ? s.unmute : s.mute);
    void press() => controller.setVoiceMuted(!muted);
    return muted
        ? FilledButton.icon(onPressed: press, icon: icon, label: label)
        : OutlinedButton.icon(onPressed: press, icon: icon, label: label);
  }
}

class JobBar extends StatefulWidget {
  const JobBar({super.key, required this.controller});

  final AppController controller;

  @override
  State<JobBar> createState() => _JobBarState();
}

class _JobBarState extends State<JobBar> {
  bool _open = false;

  AppController get _c => widget.controller;

  Future<void> _change() async {
    final s = _c.strings;
    final goal = await showDialog<String>(
      context: context,
      builder: (_) => TextDialog(
        title: s.changeTaskTitle,
        hint: s.changeTaskHint,
        send: s.changeTask,
        cancel: s.cancel,
      ),
    );
    if (goal != null) _c.redirectBrain(goal);
  }

  void _stop() {
    final s = _c.strings;
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(content: Text(_c.stopAll() ? s.stopSent : s.connectFirst)),
    );
  }

  static String _took(Duration time) {
    if (time.inMinutes >= 1) {
      return '${time.inMinutes}m ${time.inSeconds % 60}s';
    }
    if (time.inSeconds >= 1) return '${time.inSeconds}s';
    // Nobody waits for a tenth of a second.
    if (time.inMilliseconds < 100) return '';
    return '0.${time.inMilliseconds ~/ 100}s';
  }

  @override
  Widget build(BuildContext context) {
    final s = _c.strings;
    final c = context.look;
    final type = Theme.of(context).textTheme;
    final paused = _c.brainPaused;
    final goal = _c.brainRedirectedGoal ?? '';
    final title = paused
        ? _c.brainPauseReason ?? s.paused
        : _c.brainProgress ??
              (_c.voiceActive && !_c.brainWorking
                  ? s.talkingToPc
                  : _c.runningButton?.name ?? s.working);
    final under = goal.isNotEmpty
        ? s.taskChanged(goal)
        : _c.brainLine != null && _c.brainLine != title
        ? _c.brainLine!
        : '';
    final steps = _c.brainSteps;
    final canOpen = steps.length > 1;
    return Material(
      color: c.surface,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Divider(color: c.line),
          InkWell(
            onTap: canOpen ? () => setState(() => _open = !_open) : null,
            child: Padding(
              padding: const EdgeInsets.fromLTRB(
                Gap.edge,
                Gap.m,
                Gap.edge,
                Gap.s,
              ),
              child: Row(
                children: [
                  if (paused)
                    Icon(Icons.pause, size: 20, color: c.warning)
                  else
                    const SizedBox.square(
                      dimension: 18,
                      child: CircularProgressIndicator(strokeWidth: 2),
                    ),
                  const SizedBox(width: Gap.m),
                  Expanded(
                    child: Semantics(
                      liveRegion: true,
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            title,
                            maxLines: 2,
                            overflow: TextOverflow.ellipsis,
                            style: type.titleSmall,
                          ),
                          if (under.isNotEmpty)
                            Text(
                              under,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: type.bodySmall,
                            ),
                        ],
                      ),
                    ),
                  ),
                  if (canOpen)
                    Icon(
                      _open ? Icons.expand_more : Icons.expand_less,
                      color: c.dim,
                      semanticLabel: s.stepsSoFar,
                    ),
                ],
              ),
            ),
          ),
          if (_open && canOpen) _steps(steps, paused, type, c),
          Padding(
            padding: const EdgeInsets.fromLTRB(
              Gap.edge,
              Gap.xs,
              Gap.edge,
              Gap.m,
            ),
            // With large letters Stop goes under the other two.
            child: Wrap(
              alignment: _c.brainWorking
                  ? WrapAlignment.spaceBetween
                  : WrapAlignment.end,
              spacing: Gap.s,
              runSpacing: Gap.s,
              children: [
                if (_c.brainWorking)
                  Wrap(
                    spacing: Gap.s,
                    runSpacing: Gap.s,
                    children: [
                      if (paused)
                        FilledButton(
                          onPressed: _c.resumeBrain,
                          child: Text(s.resume),
                        )
                      else
                        OutlinedButton(
                          onPressed: _c.pauseBrain,
                          child: Text(s.pause),
                        ),
                      OutlinedButton(
                        onPressed: _change,
                        child: Text(s.changeTask),
                      ),
                    ],
                  ),
                Wrap(
                  spacing: Gap.s,
                  runSpacing: Gap.s,
                  children: [
                    if (_c.canMute) MuteButton(controller: _c),
                    DangerButton(
                      label: s.stop,
                      icon: Icons.stop,
                      solid: true,
                      onPressed: _stop,
                    ),
                  ],
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }

  Widget _steps(List<BrainStep> steps, bool paused, TextTheme type, Look c) =>
      ConstrainedBox(
        constraints: const BoxConstraints(maxHeight: 200),
        child: SingleChildScrollView(
          reverse: true,
          padding: const EdgeInsets.symmetric(horizontal: Gap.edge),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(_c.strings.stepsSoFar, style: type.labelMedium),
              for (final step in steps)
                Padding(
                  padding: const EdgeInsets.symmetric(vertical: Gap.xs),
                  child: Row(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Icon(
                        step.duration == null && !paused
                            ? Icons.more_horiz
                            : Icons.check,
                        size: 18,
                        color: c.dim,
                      ),
                      const SizedBox(width: Gap.s),
                      Expanded(
                        child: Text(
                          step.message,
                          style: type.bodySmall!.copyWith(color: c.text),
                        ),
                      ),
                      if (step.duration != null)
                        Text(_took(step.duration!), style: type.bodySmall),
                    ],
                  ),
                ),
            ],
          ),
        ),
      );
}
