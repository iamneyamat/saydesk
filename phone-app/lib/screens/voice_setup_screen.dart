/// Floating button and voice setup, in simple English.
///
/// Explains each permission before asking, because Android sends the
/// user to a Settings screen for "Display over other apps" — there is
/// no pop-up for it. State is re-checked every time the app resumes,
/// so coming back from Settings updates this screen by itself.
library;

import 'package:flutter/material.dart';

import '../services/overlay_service.dart';
import '../state/app_controller.dart';
import '../theme/app_theme.dart';
import '../widgets/brand_widgets.dart';

class VoiceSetupScreen extends StatefulWidget {
  const VoiceSetupScreen({super.key, required this.controller});

  final AppController controller;

  @override
  State<VoiceSetupScreen> createState() => _VoiceSetupScreenState();
}

class _VoiceSetupScreenState extends State<VoiceSetupScreen>
    with WidgetsBindingObserver {
  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    widget.controller.refreshOverlay();
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    super.dispose();
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    // Back from Android Settings: permissions may have changed.
    if (state == AppLifecycleState.resumed) {
      widget.controller.refreshOverlay();
    }
  }

  @override
  Widget build(BuildContext context) {
    final controller = widget.controller;
    return Scaffold(
      appBar: AppBar(title: const Text('Floating button & voice')),
      body: ListenableBuilder(
        listenable: controller,
        builder: (context, _) {
          final state = controller.overlayState;
          final theme = Theme.of(context);
          if (!state.supported) {
            return const Center(
              child: EmptyState(
                title: 'The floating button works on Android only.',
                body: 'You can still type and send commands in this app.',
              ),
            );
          }
          return AmbientBackground(
            child: ListView(
              padding: const EdgeInsets.fromLTRB(16, 16, 16, 24),
              children: [
                GlassCard(
                  accentBorder: true,
                  padding: const EdgeInsets.all(16),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      const Mascot(size: 64),
                      const SizedBox(height: 12),
                      Text(
                        'Talk to your PC from any app',
                        style: theme.textTheme.titleLarge,
                      ),
                      const SizedBox(height: 8),
                      const Text(
                        'The SayDesk mascot floats over other apps. Tap it and '
                        'speak Bangla, Banglish or English. It also shows what '
                        'the PC is doing: listening, thinking, working, paused, '
                        'or waiting for your yes. Hold it to stop the PC task. '
                        'With a Gemini key on the PC, the PC talks back on this '
                        'phone. Without one, the phone turns your words into a '
                        'command. The key stays on the PC.',
                        style: TextStyle(
                          color: SayDeskColors.textSecondary,
                          height: 1.5,
                        ),
                      ),
                    ],
                  ),
                ),
                const SizedBox(height: 24),
                const SectionTitle('Step 1: permissions'),
                const SizedBox(height: 16),
                _PermissionRow(
                  icon: Icons.layers_outlined,
                  title: 'Display over other apps',
                  body:
                      'This lets the small button float over other apps. '
                      'Android has no pop-up for this: the button below '
                      'opens a Settings list. Find "SayDesk" in '
                      'the list and turn it on, then come back here.',
                  granted: state.canDrawOverlays,
                  buttonLabel: 'Open Settings',
                  onPressed: controller.openOverlaySettings,
                ),
                _PermissionRow(
                  icon: Icons.mic_none_outlined,
                  title: 'Microphone',
                  body:
                      'Needed so the phone can hear you. While listening '
                      'is on, Android shows a green dot at the top of '
                      'the screen. That dot is normal and cannot be hidden.',
                  granted: state.micPermission,
                  buttonLabel: 'Allow microphone',
                  onPressed: controller.requestMicPermission,
                  onOpenAppSettings: controller.openAppSettings,
                ),
                _PermissionRow(
                  icon: Icons.notifications_outlined,
                  title: 'Notifications',
                  body:
                      'Shows a small "listening" note with a Stop button, '
                      'so you always know when the mic is on.',
                  granted: state.notificationPermission,
                  buttonLabel: 'Allow notifications',
                  onPressed: controller.requestNotificationPermission,
                  onOpenAppSettings: controller.openAppSettings,
                ),
                const SizedBox(height: 16),
                const SectionTitle('Step 2: floating button'),
                const SizedBox(height: 16),
                GlassCard(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 16,
                    vertical: 6,
                  ),
                  child: SwitchListTile(
                    contentPadding: EdgeInsets.zero,
                    title: const Text('Show floating button'),
                    subtitle: Text(
                      state.canDrawOverlays
                          ? 'Drag it anywhere; it snaps to the edge. '
                                'Tap it to talk. Long-press it to stop the '
                                'PC task. Hide it from its panel.'
                          : 'Turn on "Display over other apps" first.',
                    ),
                    value: state.bubbleVisible,
                    // Turning off must always work, even if the
                    // overlay permission was taken away meanwhile.
                    onChanged: (state.canDrawOverlays || state.bubbleVisible)
                        ? (on) => on
                              ? controller.showBubble()
                              : controller.hideBubble()
                        : null,
                  ),
                ),
                const SizedBox(height: 16),
                GlassCard(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 16,
                    vertical: 6,
                  ),
                  child: SwitchListTile(
                    contentPadding: EdgeInsets.zero,
                    title: const Text('Keep button below the camera notch'),
                    subtitle: const Text(
                      'The button stays under the status bar and camera '
                      'cutout, so it never covers the green mic dot. '
                      'Turn this off to drag it right to the top edge.',
                    ),
                    value: state.notchAvoid,
                    onChanged: (value) => controller.setNotchAvoid(value),
                  ),
                ),
                const SizedBox(height: 24),
                const SectionTitle('Step 3: always listening (optional)'),
                const SizedBox(height: 16),
                GlassCard(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 16,
                    vertical: 6,
                  ),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      SwitchListTile(
                        contentPadding: EdgeInsets.zero,
                        title: const Text('Always listening'),
                        subtitle: const Text(
                          'There is no wake word: when clear speech is heard near '
                          'the phone, a voice session starts by itself. '
                          'TV sound or other people talking can also start it.',
                        ),
                        value: state.alwaysListening,
                        // Turning off must always work, even if a
                        // permission was taken away meanwhile.
                        onChanged:
                            ((state.micPermission && state.canDrawOverlays) ||
                                state.alwaysListening)
                            ? (on) => controller.setAlwaysListening(on)
                            : null,
                      ),
                      if (!state.micPermission || !state.canDrawOverlays)
                        const Padding(
                          padding: EdgeInsets.only(top: 4),
                          child: Text(
                            'Always listening needs the microphone and '
                            '"Display over other apps" permissions first. '
                            'You must turn it on here, inside the app. '
                            'Android does not allow it to start by itself '
                            'after a restart. If the phone kills it, open '
                            'this app and turn it on again.',
                          ),
                        ),
                    ],
                  ),
                ),
                const SizedBox(height: 16),
                GlassCard(
                  padding: const EdgeInsets.all(16),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Row(
                        children: [
                          Icon(
                            switch (state.mode) {
                              OverlayMode.off => Icons.circle_outlined,
                              OverlayMode.bubble => Icons.touch_app_outlined,
                              OverlayMode.armed => Icons.hearing_outlined,
                              OverlayMode.connecting => Icons.sync,
                              OverlayMode.talking => Icons.mic_none_outlined,
                            },
                            color:
                                state.mode == OverlayMode.talking ||
                                    state.mode == OverlayMode.armed
                                ? SayDeskColors.violet
                                : SayDeskColors.cyan,
                          ),
                          const SizedBox(width: 8),
                          Expanded(
                            child: Text(
                              switch (state.mode) {
                                OverlayMode.off => 'Floating button is off',
                                OverlayMode.bubble =>
                                  'Button is showing. Mic is off.',
                                OverlayMode.armed =>
                                  'Listening for speech… mic is on.',
                                OverlayMode.connecting =>
                                  'Starting voice on the PC…',
                                OverlayMode.talking =>
                                  'Talking to the PC. Mic is on.',
                              },
                              style: const TextStyle(
                                fontWeight: FontWeight.w600,
                              ),
                            ),
                          ),
                        ],
                      ),
                      if (state.statusText.isNotEmpty) ...[
                        const SizedBox(height: 8),
                        Text(state.statusText),
                      ],
                      if (state.brainState != BubbleBrainState.idle) ...[
                        const SizedBox(height: 8),
                        Text(switch (state.brainState) {
                          BubbleBrainState.working => 'PC is working.',
                          BubbleBrainState.thinking => 'PC is thinking.',
                          BubbleBrainState.paused =>
                            'PC task is paused. Resume it in the app or '
                                'from the button panel.',
                          BubbleBrainState.idle => '',
                        }, style: const TextStyle(fontWeight: FontWeight.w600)),
                      ],
                      if (state.errorText != null &&
                          state.errorText!.isNotEmpty) ...[
                        const SizedBox(height: 8),
                        Text(
                          state.errorText!,
                          style: TextStyle(color: theme.colorScheme.error),
                        ),
                      ],
                      const SizedBox(height: 12),
                      Wrap(
                        spacing: 10,
                        runSpacing: 10,
                        children: [
                          GradientButton(
                            expand: false,
                            onPressed:
                                state.micPermission &&
                                    state.mode != OverlayMode.talking &&
                                    state.mode != OverlayMode.connecting
                                ? controller.startTalkFromApp
                                : null,
                            icon: Icons.mic_none_outlined,
                            label: 'Talk now',
                          ),
                          OutlinedButton.icon(
                            onPressed:
                                state.mode == OverlayMode.talking ||
                                    state.mode == OverlayMode.connecting
                                ? controller.stopTalkFromApp
                                : null,
                            icon: const Icon(Icons.stop),
                            label: const Text('Stop talking'),
                          ),
                        ],
                      ),
                    ],
                  ),
                ),
                const SizedBox(height: 24),
                const SectionTitle('Battery and privacy'),
                const SizedBox(height: 16),
                const GlassCard(
                  padding: EdgeInsets.all(16),
                  child: Text(
                    '• Always listening keeps the mic open. Expect roughly '
                    '2–5% battery per hour. Your phone may be different.\n'
                    '• Before speech is detected, sound stays on this '
                    'phone and is thrown away. Nothing is sent.\n'
                    '• During a voice session, your voice goes to your PC, '
                    'and from the PC to Google Gemini, so it can answer. '
                    'Commands run on your PC.\n'
                    '• The green dot at the top means the mic is on. '
                    'Turn always listening off here, or tap Stop in the '
                    'notification, any time.\n'
                    '• If your phone brand stops background apps, allow '
                    'this app in battery settings so listening is not killed.',
                    style: TextStyle(height: 1.55),
                  ),
                ),
              ],
            ),
          );
        },
      ),
    );
  }
}

class _PermissionRow extends StatelessWidget {
  const _PermissionRow({
    required this.icon,
    required this.title,
    required this.body,
    required this.granted,
    required this.buttonLabel,
    required this.onPressed,
    this.onOpenAppSettings,
  });

  final IconData icon;
  final String title;
  final String body;
  final bool granted;
  final String buttonLabel;
  final Future<Object?> Function() onPressed;

  /// Fallback for when Android no longer shows the permission
  /// pop-up (denied before): the user can still allow it in the
  /// app's system settings page.
  final Future<Object?> Function()? onOpenAppSettings;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.only(bottom: 12),
      child: GlassCard(
        padding: const EdgeInsets.all(16),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            IconChip(
              icon: granted ? Icons.check_circle_outline : icon,
              color: granted ? SayDeskColors.success : null,
              size: 40,
              iconSize: 20,
            ),
            const SizedBox(width: 16),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    title,
                    style: const TextStyle(fontWeight: FontWeight.w600),
                  ),
                  const SizedBox(height: 4),
                  Text(body),
                  const SizedBox(height: 8),
                  if (granted)
                    const Text(
                      'Allowed',
                      style: TextStyle(
                        color: SayDeskColors.success,
                        fontWeight: FontWeight.w600,
                      ),
                    )
                  else
                    Wrap(
                      spacing: 10,
                      runSpacing: 6,
                      crossAxisAlignment: WrapCrossAlignment.center,
                      children: [
                        OutlinedButton(
                          onPressed: () => onPressed(),
                          child: Text(buttonLabel),
                        ),
                        if (onOpenAppSettings != null)
                          TextButton(
                            onPressed: () => onOpenAppSettings!(),
                            child: const Text('Open app settings'),
                          ),
                      ],
                    ),
                  if (!granted && onOpenAppSettings != null) ...[
                    const SizedBox(height: 4),
                    const Text(
                      'If no pop-up appears, Android has stopped '
                      'asking. Use "Open app settings" and allow it '
                      'there.',
                    ),
                  ],
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}
