/// Setting tab: ভাষা বদলানো, connection-এর তথ্য, PC বাদ দেওয়া,
/// আর relay নিয়ে সৎ খবর।
library;

import 'package:flutter/material.dart';

import '../protocol.dart';
import '../services/overlay_service.dart';
import 'voice_setup_screen.dart';
import '../state/app_controller.dart';
import '../theme/app_theme.dart';
import '../widgets/brand_widgets.dart';

class SettingsTab extends StatelessWidget {
  const SettingsTab({super.key, required this.controller});

  final AppController controller;

  Future<void> _confirmUnpair(BuildContext context) async {
    final s = controller.strings;
    final yes = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(s.unpairConfirmTitle),
        content: Text(s.unpairConfirmBody),
        // Safe Cancel is the white primary; remove is red outline.
        actions: [
          FilledButton(
            onPressed: () => Navigator.of(context).pop(false),
            child: Text(s.cancel),
          ),
          OutlinedButton(
            style: SayDeskButtons.dangerOutline,
            onPressed: () => Navigator.of(context).pop(true),
            child: Text(s.unpair),
          ),
        ],
      ),
    );
    if (yes == true) await controller.unpair();
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: controller,
      builder: (context, _) {
        final s = controller.strings;
        final pairing = controller.pairing;

        return ListView(
          padding: const EdgeInsets.fromLTRB(16, 16, 16, 24),
          children: [
            const SectionTitle('Live voice replies'),
            const SizedBox(height: 12),
            IntrinsicHeight(
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  for (final (quiet, icon, title, desc) in const [
                    (
                      false,
                      Icons.record_voice_over_outlined,
                      'Voice',
                      'Hear replies aloud',
                    ),
                    (
                      true,
                      Icons.notes_rounded,
                      'Text only',
                      'Read replies silently',
                    ),
                  ]) ...[
                    if (quiet) const SizedBox(width: 12),
                    Expanded(
                      child: _AnswerChoice(
                        icon: icon,
                        title: title,
                        desc: desc,
                        chosen: controller.quietVoice == quiet,
                        onTap: () => controller.setQuietVoice(quiet),
                      ),
                    ),
                  ],
                ],
              ),
            ),
            const SizedBox(height: 8),
            const Text(
              'Applies to your next phone session. Choose a voice in Settings on your PC.',
              style: TextStyle(
                color: SayDeskColors.textSecondary,
                fontSize: 13,
                height: 1.45,
              ),
            ),
            const SizedBox(height: 24),
            const SectionTitle('Voice controls'),
            const SizedBox(height: 12),
            GlassCard(
              padding: EdgeInsets.zero,
              child: ListTile(
                contentPadding: const EdgeInsets.symmetric(
                  horizontal: 16,
                  vertical: 8,
                ),
                leading: IconChip(
                  icon: switch (controller.overlayState.mode) {
                    OverlayMode.off => Icons.chat_bubble_outline,
                    OverlayMode.bubble => Icons.touch_app_outlined,
                    OverlayMode.armed => Icons.hearing_outlined,
                    OverlayMode.connecting => Icons.sync,
                    OverlayMode.talking => Icons.mic_none_outlined,
                  },
                ),
                title: Text(switch (controller.overlayState.mode) {
                  OverlayMode.off => 'Floating button is off',
                  OverlayMode.bubble => 'Floating button is on',
                  OverlayMode.armed => 'Always listening is on',
                  OverlayMode.connecting => 'Starting voice…',
                  OverlayMode.talking => 'Talking to the PC',
                }, style: const TextStyle(fontWeight: FontWeight.w600)),
                subtitle: const Text(
                  'Manage microphone access, hands-free listening and notifications.',
                ),
                trailing: const Icon(
                  Icons.chevron_right,
                  color: SayDeskColors.textSecondary,
                ),
                onTap: () => Navigator.of(context).push(
                  MaterialPageRoute<void>(
                    builder: (_) => VoiceSetupScreen(controller: controller),
                  ),
                ),
              ),
            ),
            const SizedBox(height: 24),
            SectionTitle(s.pcSettingsTitle),
            const SizedBox(height: 8),
            Text(
              s.pcSettingsNote,
              style: const TextStyle(
                color: SayDeskColors.textSecondary,
                height: 1.45,
              ),
            ),
            const SizedBox(height: 16),
            _PcSettingsCard(controller: controller),
            const SizedBox(height: 24),
            SectionTitle(s.connectionTitle),
            const SizedBox(height: 16),
            GlassCard(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  if (pairing != null) ...[
                    _InfoRow(
                      icon: Icons.computer_outlined,
                      title: s.pcNameLabel,
                      subtitle: controller.pcName ?? 'PC',
                    ),
                    const Divider(height: 24),
                    _InfoRow(
                      icon: Icons.wifi_outlined,
                      title: s.addressLabel,
                      subtitle: pairing.addressLabel,
                    ),
                    const SizedBox(height: 16),
                  ],
                  Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    children: [
                      OutlinedButton.icon(
                        // Connect হওয়ার চেষ্টা চলার সময় আবার চাপার মানে নেই।
                        onPressed:
                            controller.linkState == LinkState.connecting ||
                                controller.isConnected
                            ? null
                            : controller.reconnect,
                        icon: const Icon(Icons.refresh),
                        label: Text(s.reconnect),
                      ),
                      OutlinedButton.icon(
                        // Connected-ই না থাকলে কাটার কিছু নেই, button বন্ধ থাকে।
                        onPressed:
                            controller.linkState == LinkState.disconnected
                            ? null
                            : controller.disconnect,
                        icon: const Icon(Icons.cloud_off_outlined),
                        label: Text(s.disconnect),
                      ),
                      OutlinedButton.icon(
                        onPressed: () => _confirmUnpair(context),
                        icon: const Icon(Icons.link_off),
                        label: Text(s.unpair),
                        style: OutlinedButton.styleFrom(
                          foregroundColor: const Color(0xFFFCA5A5),
                          side: BorderSide(
                            color: SayDeskColors.danger.withValues(alpha: 0.55),
                          ),
                        ),
                      ),
                    ],
                  ),
                ],
              ),
            ),
            const SizedBox(height: 24),
            SectionTitle(s.relayTitle),
            const SizedBox(height: 16),
            GlassCard(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  if (pairing != null) ...[
                    _InfoRow(
                      icon: pairing.mode == ConnectionMode.relay
                          ? Icons.cloud_outlined
                          : Icons.wifi_outlined,
                      title: pairing.mode == ConnectionMode.relay
                          ? s.modeRelay
                          : s.modeDirect,
                      subtitle: pairing.addressLabel,
                    ),
                    const SizedBox(height: 12),
                  ],
                  Text(
                    s.relaySettingsNote,
                    style: const TextStyle(
                      color: SayDeskColors.textSecondary,
                      height: 1.45,
                    ),
                  ),
                ],
              ),
            ),
            const SizedBox(height: 24),
            SectionTitle(s.providerTitle),
            const SizedBox(height: 8),
            Text(
              s.providerIntro,
              style: const TextStyle(
                color: SayDeskColors.textSecondary,
                height: 1.45,
              ),
            ),
            const SizedBox(height: 16),
            // Read-only rows: nothing here is tappable and there is
            // nowhere to enter a key on the phone. Every provider
            // exists on the PC; the phone cannot tell which are set
            // up there, so the badge says where setup happens
            // instead of claiming on/off.
            GlassCard(
              padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 6),
              child: Column(
                children: [
                  _ProviderRow(
                    icon: Icons.check_circle_outline,
                    title: s.providerBuiltInTitle,
                    desc: s.providerBuiltInDesc,
                    badge: s.providerActive,
                    active: true,
                  ),
                  const Divider(height: 1),
                  _ProviderRow(
                    icon: Icons.record_voice_over_outlined,
                    title: s.providerGeminiTitle,
                    desc: s.providerGeminiDesc,
                    badge: s.providerSetUpOnPc,
                    active: false,
                  ),
                  const Divider(height: 1),
                  _ProviderRow(
                    icon: Icons.chat_bubble_outline,
                    title: s.providerChatGptTitle,
                    desc: s.providerChatGptDesc,
                    badge: s.providerSetUpOnPc,
                    active: false,
                  ),
                  const Divider(height: 1),
                  _ProviderRow(
                    icon: Icons.code_outlined,
                    title: s.providerClaudeCodeTitle,
                    desc: s.providerClaudeCodeDesc,
                    badge: s.providerSetUpOnPc,
                    active: false,
                  ),
                  const Divider(height: 1),
                  _ProviderRow(
                    icon: Icons.key_outlined,
                    title: s.providerClaudeApiTitle,
                    desc: s.providerClaudeApiDesc,
                    badge: s.providerSetUpOnPc,
                    active: false,
                  ),
                  const Divider(height: 1),
                  _ProviderRow(
                    icon: Icons.key_outlined,
                    title: s.providerOpenAiTitle,
                    desc: s.providerOpenAiDesc,
                    badge: s.providerSetUpOnPc,
                    active: false,
                  ),
                  const Divider(height: 1),
                  _ProviderRow(
                    icon: Icons.terminal_outlined,
                    title: s.providerAntigravityTitle,
                    desc: s.providerAntigravityDesc,
                    badge: s.providerSetUpOnPc,
                    active: false,
                  ),
                  const Divider(height: 1),
                  _ProviderRow(
                    icon: Icons.memory_outlined,
                    title: s.providerLocalTitle,
                    desc: s.providerLocalDesc,
                    badge: s.providerSetUpOnPc,
                    active: false,
                  ),
                ],
              ),
            ),
            const SizedBox(height: 24),
            SectionTitle(s.aboutTitle),
            const SizedBox(height: 16),
            GlassCard(
              padding: const EdgeInsets.all(16),
              child: Row(
                children: [
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        const Text(
                          'SayDesk',
                          style: TextStyle(
                            fontSize: 16,
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                        const SizedBox(height: 4),
                        Text(
                          '${s.versionLabel} $appVersion',
                          style: const TextStyle(
                            color: SayDeskColors.textSecondary,
                            fontSize: 13,
                          ),
                        ),
                      ],
                    ),
                  ),
                ],
              ),
            ),
          ],
        );
      },
    );
  }
}

/// One of two ways to answer: the chosen one has the violet edge.
class _AnswerChoice extends StatelessWidget {
  const _AnswerChoice({
    required this.icon,
    required this.title,
    required this.desc,
    required this.chosen,
    required this.onTap,
  });

  final IconData icon;
  final String title;
  final String desc;
  final bool chosen;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    return Semantics(
      inMutuallyExclusiveGroup: true,
      checked: chosen,
      button: true,
      child: Material(
        color: chosen ? SayDeskColors.actionSoft : SayDeskColors.navySurface,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(SayDeskRadius.card),
          side: BorderSide(
            color: chosen ? SayDeskColors.violet : SayDeskColors.border,
            width: chosen ? 2 : 1,
          ),
        ),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: onTap,
          child: Container(
            constraints: const BoxConstraints(minHeight: 116),
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Icon(
                      icon,
                      color: chosen
                          ? SayDeskColors.lilac
                          : SayDeskColors.textSecondary,
                    ),
                    const Spacer(),
                    if (chosen)
                      const Icon(
                        Icons.check_circle_rounded,
                        size: 18,
                        color: SayDeskColors.lilac,
                      ),
                  ],
                ),
                const SizedBox(height: 12),
                Text(
                  title,
                  style: const TextStyle(
                    fontSize: 14,
                    fontWeight: FontWeight.w600,
                  ),
                ),
                const SizedBox(height: 2),
                Text(
                  desc,
                  style: const TextStyle(
                    color: SayDeskColors.textSecondary,
                    fontSize: 13,
                    height: 1.35,
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Icon + label + value row inside a glass card.
class _InfoRow extends StatelessWidget {
  const _InfoRow({
    required this.icon,
    required this.title,
    required this.subtitle,
  });

  final IconData icon;
  final String title;
  final String subtitle;

  @override
  Widget build(BuildContext context) {
    return Row(
      children: [
        IconChip(icon: icon, size: 40, iconSize: 20),
        const SizedBox(width: 16),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(title, style: const TextStyle(fontWeight: FontWeight.w600)),
              const SizedBox(height: 4),
              Text(
                subtitle,
                style: const TextStyle(
                  color: SayDeskColors.textSecondary,
                  fontSize: 13,
                ),
              ),
            ],
          ),
        ),
      ],
    );
  }
}

/// একটা provider-এর খবর: নাম, ব্যাখ্যা, আর গায়ে সত্যি status-টা।
/// Tap হয় না — এটা button না, শুধু লেখা।
class _ProviderRow extends StatelessWidget {
  const _ProviderRow({
    required this.icon,
    required this.title,
    required this.desc,
    required this.badge,
    required this.active,
  });

  final IconData icon;
  final String title;
  final String desc;

  /// null means no status claim is made.
  final String? badge;
  final bool active;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 12),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Container(
            width: 40,
            height: 40,
            decoration: BoxDecoration(
              color: active ? SayDeskColors.action : SayDeskColors.navyRaised,
              borderRadius: BorderRadius.circular(SayDeskRadius.control),
              border: active ? null : Border.all(color: SayDeskColors.border),
            ),
            child: Icon(
              icon,
              size: 20,
              color: active ? Colors.white : SayDeskColors.textSecondary,
            ),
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
                Text(
                  desc,
                  style: const TextStyle(
                    color: SayDeskColors.textSecondary,
                    fontSize: 13,
                    height: 1.4,
                  ),
                ),
              ],
            ),
          ),
          if (badge != null) ...[
            const SizedBox(width: 8),
            Container(
              padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
              decoration: BoxDecoration(
                color: active
                    ? SayDeskColors.actionSoft
                    : SayDeskColors.navyRaised,
                borderRadius: BorderRadius.circular(SayDeskRadius.pill),
                border: active ? null : Border.all(color: SayDeskColors.border),
              ),
              child: Text(
                badge!,
                style: TextStyle(
                  color: active
                      ? SayDeskColors.lilac
                      : SayDeskColors.textSecondary,
                  fontSize: 13,
                  fontWeight: FontWeight.w600,
                ),
              ),
            ),
          ],
        ],
      ),
    );
  }
}

/// PC settings from the phone: private mode, how much it asks
/// before acting, voice reply, show-me-where mode, pause when the
/// user grabs the PC, standing rules, and today's usage. Every
/// change is saved here and sent to the PC; the note under the
/// card says honestly whether the PC has accepted it.
class _PcSettingsCard extends StatefulWidget {
  const _PcSettingsCard({required this.controller});

  final AppController controller;

  @override
  State<_PcSettingsCard> createState() => _PcSettingsCardState();
}

class _PcSettingsCardState extends State<_PcSettingsCard> {
  final TextEditingController _rules = TextEditingController();
  String? _seededRules;

  @override
  void dispose() {
    _rules.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final controller = widget.controller;
    final s = controller.strings;
    final settings = controller.pcSettings;
    // Seed from the PC value, and follow it if it arrives late —
    // but never overwrite what the user is typing.
    final pcRules = settings.customInstructions ?? '';
    if (_seededRules == null ||
        (_rules.text == _seededRules && pcRules != _seededRules)) {
      _rules.text = pcRules;
      _seededRules = pcRules;
    }
    final autonomy = settings.autonomy ?? AutonomyLevel.askWhenRisky;
    final usage = controller.usageToday;
    return GlassCard(
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 6),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          SwitchListTile(
            contentPadding: EdgeInsets.zero,
            secondary: const Icon(Icons.lock_outline),
            title: Text(s.privateModeTitle),
            subtitle: Text(s.privateModeDesc),
            value: settings.privateMode ?? false,
            onChanged: (value) =>
                controller.updatePcSettings(privateMode: value),
          ),
          const Divider(height: 1),
          SwitchListTile(
            contentPadding: EdgeInsets.zero,
            secondary: const Icon(Icons.record_voice_over_outlined),
            title: Text(s.voiceReplyTitle),
            subtitle: Text(s.voiceReplyDesc),
            value: settings.voiceReply ?? false,
            onChanged: (value) =>
                controller.updatePcSettings(voiceReply: value),
          ),
          const Divider(height: 1),
          SwitchListTile(
            contentPadding: EdgeInsets.zero,
            secondary: const Icon(Icons.my_location_outlined),
            title: Text(s.annotateOnlyTitle),
            subtitle: Text(s.annotateOnlyDesc),
            value: settings.annotateOnly ?? false,
            onChanged: (value) =>
                controller.updatePcSettings(annotateOnly: value),
          ),
          const Divider(height: 1),
          SwitchListTile(
            contentPadding: EdgeInsets.zero,
            secondary: const Icon(Icons.pause_circle_outline),
            title: Text(s.pauseOnInputTitle),
            subtitle: Text(s.pauseOnInputDesc),
            value: settings.pauseOnUserInput ?? true,
            onChanged: (value) =>
                controller.updatePcSettings(pauseOnUserInput: value),
          ),
          const Divider(height: 1),
          Padding(
            padding: const EdgeInsets.symmetric(vertical: 12),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  s.autonomyTitle,
                  style: const TextStyle(fontWeight: FontWeight.w600),
                ),
                const SizedBox(height: 8),
                RadioGroup<AutonomyLevel>(
                  groupValue: autonomy,
                  onChanged: (value) {
                    if (value != null) {
                      controller.updatePcSettings(autonomy: value);
                    }
                  },
                  child: Column(
                    children: [
                      for (final (level, title, desc) in [
                        (
                          AutonomyLevel.askWhenRisky,
                          s.autonomyRisky,
                          s.autonomyRiskyDesc,
                        ),
                        (
                          AutonomyLevel.askEveryAction,
                          s.autonomyEvery,
                          s.autonomyEveryDesc,
                        ),
                        (
                          AutonomyLevel.askNeverExceptDestructive,
                          s.autonomyNever,
                          s.autonomyNeverDesc,
                        ),
                      ])
                        RadioListTile<AutonomyLevel>(
                          contentPadding: EdgeInsets.zero,
                          dense: true,
                          value: level,
                          title: Text(title),
                          subtitle: Text(desc),
                        ),
                    ],
                  ),
                ),
              ],
            ),
          ),
          const Divider(height: 1),
          Padding(
            padding: const EdgeInsets.symmetric(vertical: 12),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Text(
                  s.customInstructionsTitle,
                  style: const TextStyle(fontWeight: FontWeight.w600),
                ),
                const SizedBox(height: 8),
                TextField(
                  controller: _rules,
                  minLines: 2,
                  maxLines: 4,
                  decoration: InputDecoration(
                    hintText: s.customInstructionsHint,
                  ),
                ),
                const SizedBox(height: 8),
                Align(
                  alignment: Alignment.centerRight,
                  child: FilledButton(
                    onPressed: () => controller.updatePcSettings(
                      customInstructions: _rules.text.trim(),
                    ),
                    child: Text(s.saveButton),
                  ),
                ),
              ],
            ),
          ),
          const Divider(height: 1),
          Padding(
            padding: const EdgeInsets.symmetric(vertical: 12),
            child: Row(
              children: [
                const Icon(Icons.bar_chart_outlined),
                const SizedBox(width: 16),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        s.usageTitle,
                        style: const TextStyle(fontWeight: FontWeight.w600),
                      ),
                      const SizedBox(height: 4),
                      Text(
                        usage == null
                            ? s.usageUnknown
                            : s.usageToday(
                                usage.commandsToday,
                                usage.liveSessionsToday,
                              ),
                        style: const TextStyle(
                          color: SayDeskColors.textSecondary,
                          fontSize: 13,
                        ),
                      ),
                    ],
                  ),
                ),
                TextButton(
                  onPressed: controller.isConnected
                      ? controller.requestUsage
                      : null,
                  child: Text(s.refreshButton),
                ),
              ],
            ),
          ),
          if (controller.settingsSync != SettingsSync.unknown)
            Padding(
              padding: const EdgeInsets.only(bottom: 12),
              child: Text(
                switch (controller.settingsSync) {
                  SettingsSync.fromPc => s.settingsFromPc,
                  SettingsSync.sent => s.settingsSentToPc,
                  SettingsSync.phoneOnly => s.settingsSavedPhoneOnly,
                  SettingsSync.unknown => '',
                },
                style: const TextStyle(
                  color: SayDeskColors.textSecondary,
                  fontSize: 13,
                  height: 1.4,
                ),
              ),
            ),
        ],
      ),
    );
  }
}
