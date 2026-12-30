/// Settings in plain groups: how you talk, how the PC works, what goes
/// between the two, the app, and this PC.
library;

import 'package:flutter/material.dart';

import '../l10n/strings.dart';
import '../protocol.dart';
import '../state/app_controller.dart';
import '../theme/app_theme.dart';
import '../widgets/brand_widgets.dart';
import 'own_buttons_page.dart';
import 'voice_setup_screen.dart';

class SettingsTab extends StatelessWidget {
  const SettingsTab({super.key, required this.controller});

  final AppController controller;

  Future<void> _remove(BuildContext context) async {
    final s = controller.strings;
    final yes = await askFirst(
      context,
      title: s.removePcTitle,
      body: s.removePcBody,
      yes: s.removePc,
      no: s.cancel,
    );
    if (yes) await controller.unpair();
  }

  void _open(BuildContext context, Widget page) =>
      Navigator.of(context).push(MaterialPageRoute<void>(builder: (_) => page));

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: controller,
    builder: (context, _) {
      final s = controller.strings;
      final usage = controller.usageToday;
      final overlay = controller.overlayState;
      return ListView(
        padding: const EdgeInsets.fromLTRB(Gap.edge, 0, Gap.edge, Gap.xxl),
        children: [
          SectionTitle(s.talkingTitle),
          _Choice<bool>(
            title: s.answersTitle,
            value: controller.quietVoice,
            options: [(false, s.answersAloud), (true, s.answersWritten)],
            onChanged: controller.setQuietVoice,
          ),
          const Divider(),
          _Choice<String>(
            title: s.speechLanguage,
            note: s.speechLanguageNote,
            value: controller.voiceLocaleId,
            options: [
              ('bn_BD', AppLanguage.bangla.ownName),
              ('en_US', AppLanguage.english.ownName),
            ],
            onChanged: controller.setVoiceLocale,
          ),
          if (overlay.supported) ...[
            const Divider(),
            _Link(
              title: s.bubbleTitle,
              value: !overlay.bubbleVisible
                  ? s.bubbleOff
                  : overlay.alwaysListening
                  ? s.bubbleListening
                  : s.bubbleOn,
              onTap: () =>
                  _open(context, VoiceSetupScreen(controller: controller)),
            ),
          ],

          SectionTitle(
            s.workTitle,
            note: controller.isConnected ? null : s.workOffline,
          ),
          _PcSettingsRows(controller: controller),

          SectionTitle(s.sharingTitle),
          SwitchListTile(
            title: Text(s.clipboardTitle),
            subtitle: Text(s.clipboardDesc),
            value: controller.pcSettings.clipboardSync ?? false,
            onChanged: controller.isConnected
                ? (on) => controller.updatePcSettings(clipboardSync: on)
                : null,
          ),
          const Divider(),
          _Link(
            title: s.ownButtons,
            value: s.buttonsIntro,
            onTap: () => _open(context, OwnButtonsPage(controller: controller)),
          ),

          SectionTitle(s.appTitle),
          _Choice<AppLanguage?>(
            title: s.languageTitle,
            value: controller.chosenLanguage,
            options: [
              (null, s.languageOfPhone),
              for (final one in AppLanguage.values) (one, one.ownName),
            ],
            onChanged: controller.setLanguage,
          ),

          SectionTitle(s.thisPc),
          _Fact(title: controller.pcName ?? 'PC', value: _where()),
          const Divider(),
          _Fact(
            title: s.usageTitle,
            value: usage == null
                ? s.usageUnknown
                : s.usage(usage.commandsToday, usage.liveSessionsToday),
          ),
          const Divider(),
          Padding(
            padding: const EdgeInsets.symmetric(vertical: Gap.m),
            child: Text(s.aiOnPc, style: Theme.of(context).textTheme.bodySmall),
          ),
          Align(
            alignment: Alignment.centerLeft,
            child: DangerButton(
              label: s.removePc,
              onPressed: () => _remove(context),
            ),
          ),
          const SizedBox(height: Gap.xl),
          Text(
            'SayDesk $appVersion',
            style: Theme.of(context).textTheme.bodySmall,
          ),
        ],
      );
    },
  );

  String _where() {
    final pairing = controller.pairing;
    return pairing == null
        ? ''
        : [pairing.addressLabel, ?controller.routeLabel].join(', ');
  }
}

/// A title with two or three choices under it.
class _Choice<T> extends StatelessWidget {
  const _Choice({
    required this.title,
    this.note,
    required this.value,
    required this.options,
    required this.onChanged,
  });

  final String title;
  final String? note;
  final T value;
  final List<(T, String)> options;
  final void Function(T value)? onChanged;

  @override
  Widget build(BuildContext context) {
    final type = Theme.of(context).textTheme;
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: Gap.m),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(title, style: type.bodyMedium),
          const SizedBox(height: Gap.s),
          SegmentedButton<T>(
            showSelectedIcon: false,
            segments: [
              for (final (value, label) in options)
                ButtonSegment(
                  value: value,
                  label: Text(
                    label,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                  ),
                ),
            ],
            selected: {value},
            onSelectionChanged: onChanged == null
                ? null
                : (chosen) => onChanged!(chosen.first),
          ),
          if (note != null) ...[
            const SizedBox(height: Gap.s),
            Text(note!, style: type.bodySmall),
          ],
        ],
      ),
    );
  }
}

class _Link extends StatelessWidget {
  const _Link({required this.title, required this.value, required this.onTap});

  final String title;
  final String value;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) => ListTile(
    title: Text(title),
    subtitle: Text(value),
    trailing: const Icon(Icons.chevron_right),
    onTap: onTap,
  );
}

class _Fact extends StatelessWidget {
  const _Fact({required this.title, required this.value});

  final String title;
  final String value;

  @override
  Widget build(BuildContext context) => ListTile(
    title: Text(title),
    subtitle: value.isEmpty ? null : Text(value),
  );
}

/// What the PC keeps. Changed here, it goes to the PC at once.
class _PcSettingsRows extends StatefulWidget {
  const _PcSettingsRows({required this.controller});

  final AppController controller;

  @override
  State<_PcSettingsRows> createState() => _PcSettingsRowsState();
}

class _PcSettingsRowsState extends State<_PcSettingsRows> {
  final TextEditingController _rules = TextEditingController();
  String? _fromPc;

  @override
  void dispose() {
    _rules.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final controller = widget.controller;
    final s = controller.strings;
    final type = Theme.of(context).textTheme;
    final settings = controller.pcSettings;
    final on = controller.isConnected;
    // Follow the PC's rules, but never over what is being typed.
    final rules = settings.customInstructions ?? '';
    if (_fromPc == null || (_rules.text == _fromPc && rules != _fromPc)) {
      _rules.text = rules;
      _fromPc = rules;
    }
    final speed = settings.workSpeed ?? 'normal';
    Widget toggle(
      String title,
      String? desc,
      bool value,
      void Function(bool on) change,
    ) => SwitchListTile(
      title: Text(title),
      subtitle: desc == null ? null : Text(desc),
      value: value,
      onChanged: on ? change : null,
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _Choice<String>(
          title: s.speedTitle,
          note: s.speedNote(speed),
          value: speed,
          options: [
            ('careful', s.speedCareful),
            ('normal', s.speedNormal),
            ('fast', s.speedFast),
          ],
          onChanged: on
              ? (speed) => controller.updatePcSettings(workSpeed: speed)
              : null,
        ),
        const Divider(),
        const SizedBox(height: Gap.m),
        Text(s.askTitle, style: type.bodyMedium),
        RadioGroup<AutonomyLevel>(
          groupValue: settings.autonomy ?? AutonomyLevel.askWhenRisky,
          onChanged: (level) {
            if (level != null) controller.updatePcSettings(autonomy: level);
          },
          child: Column(
            children: [
              for (final (level, title, desc) in [
                (AutonomyLevel.askWhenRisky, s.askRisky, s.askRiskyDesc),
                (AutonomyLevel.askEveryAction, s.askEvery, s.askEveryDesc),
                (
                  AutonomyLevel.askNeverExceptDestructive,
                  s.askNever,
                  s.askNeverDesc,
                ),
              ])
                // The ring stands on the line of the words above it: a
                // Radio has 11 of air around it.
                Transform.translate(
                  offset: const Offset(-11, 0),
                  child: RadioListTile<AutonomyLevel>(
                    contentPadding: EdgeInsets.zero,
                    horizontalTitleGap: 0,
                    enabled: on,
                    value: level,
                    title: Text(title),
                    subtitle: Text(desc),
                  ),
                ),
            ],
          ),
        ),
        const Divider(),
        toggle(
          s.privateTitle,
          s.privateDesc,
          settings.privateMode ?? false,
          (v) => controller.updatePcSettings(privateMode: v),
        ),
        const Divider(),
        toggle(
          s.showOnlyTitle,
          s.showOnlyDesc,
          settings.annotateOnly ?? false,
          (v) => controller.updatePcSettings(annotateOnly: v),
        ),
        const Divider(),
        toggle(
          s.pauseOnInputTitle,
          s.pauseOnInputDesc,
          settings.pauseOnUserInput ?? true,
          (v) => controller.updatePcSettings(pauseOnUserInput: v),
        ),
        const Divider(),
        toggle(
          s.sayResultTitle,
          null,
          settings.voiceReply ?? false,
          (v) => controller.updatePcSettings(voiceReply: v),
        ),
        const Divider(),
        const SizedBox(height: Gap.m),
        Text(s.rulesTitle, style: type.bodyMedium),
        const SizedBox(height: Gap.s),
        TextField(
          controller: _rules,
          enabled: on,
          minLines: 2,
          maxLines: 6,
          onChanged: (_) => setState(() {}),
          decoration: InputDecoration(hintText: s.rulesHint),
        ),
        // Only while there is something to save.
        if (on && _rules.text.trim() != rules.trim())
          Align(
            alignment: Alignment.centerRight,
            child: Padding(
              padding: const EdgeInsets.only(top: Gap.s),
              child: FilledButton(
                onPressed: () {
                  _fromPc = _rules.text.trim();
                  controller.updatePcSettings(customInstructions: _fromPc);
                  FocusScope.of(context).unfocus();
                },
                child: Text(s.save),
              ),
            ),
          ),
        if (controller.settingsSync == SettingsSync.phoneOnly && on)
          Padding(
            padding: const EdgeInsets.only(top: Gap.s),
            child: Text(
              s.settingNotTaken,
              style: type.bodySmall!.copyWith(color: context.look.warning),
            ),
          ),
      ],
    );
  }
}
