/// Command tab: লিখে বা কথা বলে command পাঠানো, quick button, আর log।
///
/// Voice button আসল: phone-এর speech recognition দিয়ে কথা লেখা হয়,
/// তারপর ব্যবহারকারী দেখে পাঠান চাপে। Voice চালু না হলে সেটা
/// সৎভাবে জানিয়ে দেওয়া হয়।
library;

import 'package:flutter/material.dart';

import '../services/overlay_service.dart';
import '../services/voice_service.dart';
import '../state/app_controller.dart';
import '../theme/app_theme.dart';
import '../widgets/brand_widgets.dart';

class CommandTab extends StatefulWidget {
  const CommandTab({super.key, required this.controller});

  final AppController controller;

  @override
  State<CommandTab> createState() => _CommandTabState();
}

class _CommandTabState extends State<CommandTab> {
  final TextEditingController _text = TextEditingController();
  String _helpQuery = '';
  VoiceService get _voice => widget.controller.phoneSpeech;
  bool _listening = false;

  /// Spoken words not sent yet. The phone can report "not listening"
  /// a moment before the final words, so this is kept on its own.
  bool _spoken = false;

  @override
  void dispose() {
    _text.dispose();
    if (_listening) _voice.stop();
    super.dispose();
  }

  void _showMessage(String message) {
    if (!mounted) return;
    ScaffoldMessenger.of(context)
        .showSnackBar(SnackBar(content: Text(message)));
  }

  void _send() {
    final controller = widget.controller;
    final s = controller.strings;
    if (_text.text.trim().isEmpty) {
      _showMessage(s.commandEmpty);
      return;
    }
    final result = controller.sendCommand(_text.text);
    if (result != SendResult.notConnected) _text.clear();
    _showMessage(s.sendResult(result));
  }

  bool get _talkingLive =>
      widget.controller.overlayState.mode == OverlayMode.talking ||
      widget.controller.overlayState.mode == OverlayMode.connecting;

  Future<void> _toggleVoice() async {
    final controller = widget.controller;
    final s = controller.strings;

    // Live voice: the PC hears every word at once and sees its own
    // screen. Without it (no Android service) the phone writes the
    // words down and sends them as a command.
    final overlay = controller.overlayState;
    if (_talkingLive) {
      await controller.stopTalkFromApp();
      return;
    }
    if (!_listening && overlay.supported) {
      if (!controller.isConnected) {
        _showMessage(s.notConnectedAction);
        return;
      }
      if (!overlay.micPermission) {
        await controller.requestMicPermission();
        if (!mounted || !controller.overlayState.micPermission) return;
      }
      await controller.startTalkFromApp();
      return;
    }

    if (_listening) {
      _spoken = false;
      await _voice.stop();
      if (mounted) setState(() => _listening = false);
      return;
    }

    final ready = await _voice.init();
    if (!mounted) return;
    if (!ready) {
      _showMessage(s.voiceUnavailable);
      return;
    }

    _spoken = true;
    setState(() => _listening = true);
    _showMessage(s.voiceListening);

    final usedLocale = await _voice.start(
      localeId: controller.voiceLocaleId,
      onWords: (words, isFinal) {
        if (!mounted || words.isEmpty) return;
        setState(() {
          _text.text = words;
          _text.selection = TextSelection.collapsed(offset: words.length);
        });
        // Said is sent. Anything risky still asks Yes / No first,
        // and the words stay in the log.
        if (isFinal && _spoken) {
          _spoken = false;
          _send();
        }
      },
      onDone: () {
        if (mounted) setState(() => _listening = false);
      },
    );

    if (!mounted) return;
    if (usedLocale == null && controller.voiceLocaleId.startsWith('bn')) {
      _showMessage(s.voiceNoBangla);
    }
    if (!_voice.isListening && mounted) {
      setState(() => _listening = false);
    }
  }

  /// Lock আর sleep-এর আগে সাবধান করা: দুটো থেকেই phone দিয়ে
  /// ফিরিয়ে আনা যায় না, সেটা আগেই পরিষ্কার বলে অনুমতি নেওয়া হয়।
  Future<bool> _confirmRiskyAction(String action) async {
    final s = widget.controller.strings;
    final (title, body, yesLabel) = switch (action) {
      'lock' => (s.lockConfirmTitle, s.lockConfirmBody, s.yesLock),
      'sleep' => (s.sleepConfirmTitle, s.sleepConfirmBody, s.yesSleep),
      _ => ('', '', ''),
    };
    if (title.isEmpty) return true;
    final yes = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(title),
        content: Text(body),
        // Safe No is the white primary; lock/sleep yes is red outline.
        actions: [
          FilledButton(
            onPressed: () => Navigator.of(context).pop(false),
            child: Text(s.noButton),
          ),
          OutlinedButton(
            style: SayDeskButtons.dangerOutline,
            onPressed: () => Navigator.of(context).pop(true),
            child: Text(yesLabel),
          ),
        ],
      ),
    );
    return yes == true;
  }

  Future<void> _quickAction(String action, String label) async {
    final controller = widget.controller;
    final s = controller.strings;

    if (!await _confirmRiskyAction(action)) return;
    if (!mounted) return;

    final confirmed = action == 'lock' || action == 'sleep';
    if (!controller.sendAction(action, label, confirmed: confirmed)) {
      _showMessage(s.notConnectedAction);
    }
  }

  /// Vision click-এর হ্যাঁ/না: জবাব সাধারণ command লেখা হয়ে যায়,
  /// PC সেটা বুঝে click করে বা করে না।
  DateTime? _answeredVisionAt;

  void _sendYesNo(bool yes) {
    final controller = widget.controller;
    final s = controller.strings;
    setState(() => _answeredVisionAt = controller.log.first.time);
    _showMessage(
      s.sendResult(controller.sendCommand(yes ? 'yes' : 'no', canWait: false)),
    );
  }

  /// PC-র সাজানো কাছাকাছি command-এ tap করলে সেটাই আবার পাঠানো হয়।
  void _sendSuggestion(String suggestion) {
    final controller = widget.controller;
    final s = controller.strings;
    _showMessage(s.sendResult(controller.sendCommand(suggestion)));
  }

  /// "Show me where" chip: the command needs a target, so it goes
  /// in the box for the user to finish instead of sending half a
  /// command. The PC marks the place; it does not click.
  void _fillShowMeWhere() {
    final s = widget.controller.strings;
    setState(() {
      _text.text = s.showMeWhere('');
      _text.selection = TextSelection.collapsed(offset: _text.text.length);
    });
  }

  void _fillExample(String example) {
    setState(() {
      _text.text = example;
      _text.selection = TextSelection.collapsed(offset: example.length);
    });
  }

  @override
  Widget build(BuildContext context) {
    final controller = widget.controller;
    return ListenableBuilder(
      listenable: controller,
      builder: (context, _) {
        final s = controller.strings;
        final connecting =
            controller.overlayState.mode == OverlayMode.connecting;
        final micOn = _listening || _talkingLive;
        final quickButtons = <(IconData, String, String)>[
          (Icons.photo_camera_outlined, s.screenshot, 'screenshot'),
          (Icons.volume_down_outlined, s.volumeDown, 'volume_down'),
          (Icons.volume_up_outlined, s.volumeUp, 'volume_up'),
          (Icons.volume_off_outlined, s.mute, 'volume_mute'),
          (Icons.lock_outlined, s.lockPc, 'lock'),
          (Icons.bedtime_outlined, s.sleepPc, 'sleep'),
        ];

        return ListView(
          padding: const EdgeInsets.fromLTRB(16, 16, 16, 24),
          children: [
            // Talking comes first: one big button, then the same thing
            // by typing.
            const SizedBox(height: 8),
            const Text(
              'Tell your PC what to do',
              textAlign: TextAlign.center,
              style: TextStyle(
                fontSize: 28,
                fontWeight: FontWeight.w600,
                letterSpacing: -0.5,
                height: 1.15,
              ),
            ),
            const SizedBox(height: 24),
            Center(
              child: Tooltip(
                message: s.voiceTooltip,
                child: Material(
                  color: micOn ? SayDeskColors.teal : SayDeskColors.action,
                  shape: const CircleBorder(),
                  clipBehavior: Clip.antiAlias,
                  child: InkWell(
                    onTap: _toggleVoice,
                    child: SizedBox(
                      width: 96,
                      height: 96,
                      child: Icon(
                        micOn ? Icons.stop_rounded : Icons.mic_rounded,
                        size: 44,
                        color: micOn ? SayDeskColors.navy : Colors.white,
                      ),
                    ),
                  ),
                ),
              ),
            ),
            const SizedBox(height: 12),
            Semantics(
              liveRegion: true,
              child: Text(
                controller.liveWords ??
                    (connecting
                        ? 'Getting ready to listen'
                        : micOn
                        ? s.voiceListening
                        : 'Tap and talk'),
                textAlign: TextAlign.center,
                maxLines: 6,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(
                  color: controller.liveWords != null
                      ? SayDeskColors.textPrimary
                      : micOn
                      ? SayDeskColors.teal
                      : SayDeskColors.textSecondary,
                  fontSize: 14,
                  fontWeight: FontWeight.w600,
                ),
              ),
            ),
            const SizedBox(height: 16),
            Center(
              child: SegmentedButton<String>(
                segments: const [
                  ButtonSegment(value: 'bn_BD', label: Text('Bangla')),
                  ButtonSegment(value: 'en_US', label: Text('English')),
                ],
                selected: {controller.voiceLocaleId},
                onSelectionChanged: (selection) =>
                    controller.setVoiceLocale(selection.first),
                showSelectedIcon: false,
              ),
            ),
            const SizedBox(height: 24),
            TextField(
              controller: _text,
              minLines: 1,
              maxLines: 5,
              textInputAction: TextInputAction.send,
              onSubmitted: (_) => _send(),
              style: const TextStyle(
                color: SayDeskColors.textPrimary,
                fontSize: 16,
                height: 1.4,
              ),
              decoration: InputDecoration(
                hintText: s.commandHint,
                hintMaxLines: 2,
                suffixIcon: Padding(
                  padding: const EdgeInsets.all(6),
                  child: IconButton.filled(
                    tooltip: s.sendButton,
                    style: IconButton.styleFrom(
                      backgroundColor: SayDeskColors.action,
                      foregroundColor: Colors.white,
                      minimumSize: const Size(44, 44),
                      shape: RoundedRectangleBorder(
                        borderRadius: BorderRadius.circular(12),
                      ),
                    ),
                    onPressed: _send,
                    icon: const Icon(Icons.arrow_upward_rounded),
                  ),
                ),
              ),
            ),
            const SizedBox(height: 24),
            SectionTitle(s.quickTitle),
            const SizedBox(height: 16),
            GridView.count(
              crossAxisCount: 3,
              shrinkWrap: true,
              physics: const NeverScrollableScrollPhysics(),
              mainAxisSpacing: 12,
              crossAxisSpacing: 12,
              childAspectRatio: 1.25,
              children: [
                for (final (icon, label, action) in quickButtons)
                  Material(
                    color: Colors.transparent,
                    child: Ink(
                      decoration: BoxDecoration(
                        color: SayDeskColors.navySurface,
                        borderRadius: BorderRadius.circular(SayDeskRadius.card),
                      ),
                      child: InkWell(
                        onTap: () => _quickAction(action, label),
                        borderRadius: BorderRadius.circular(SayDeskRadius.card),
                        child: Padding(
                          padding: const EdgeInsets.all(8),
                          child: Column(
                            mainAxisAlignment: MainAxisAlignment.center,
                            children: [
                              Icon(
                                icon,
                                size: 26,
                                color: (action == 'lock' || action == 'sleep')
                                    ? const Color(0xFFFCA5A5)
                                    : SayDeskColors.textPrimary,
                              ),
                              const SizedBox(height: 8),
                              Text(
                                label,
                                textAlign: TextAlign.center,
                                maxLines: 2,
                                overflow: TextOverflow.ellipsis,
                                style: const TextStyle(
                                  color: SayDeskColors.textPrimary,
                                  fontSize: 13,
                                  fontWeight: FontWeight.w600,
                                  height: 1.25,
                                ),
                              ),
                            ],
                          ),
                        ),
                      ),
                    ),
                  ),
              ],
            ),
            const SizedBox(height: 24),
            SectionTitle(s.moreCommandsTitle),
            const SizedBox(height: 12),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: [
                for (final (icon, label, command)
                    in <(IconData, String, String)>[
                      (Icons.timer_outlined, s.chipTimer10, s.cmdTimer10),
                      (
                        Icons.list_alt_outlined,
                        s.chipTimerList,
                        s.cmdTimerList,
                      ),
                      (Icons.undo_outlined, s.chipUndo, s.cmdUndo),
                      (Icons.tab_outlined, s.chipNextTab, s.cmdNextTab),
                      (
                        Icons.tab_unselected_outlined,
                        s.chipPreviousTab,
                        s.cmdPreviousTab,
                      ),
                      (Icons.add_box_outlined, s.chipNewTab, s.cmdNewTab),
                      (Icons.zoom_in_outlined, s.chipZoomIn, s.cmdZoomIn),
                      (Icons.zoom_out_outlined, s.chipZoomOut, s.cmdZoomOut),
                      (
                        Icons.center_focus_strong_outlined,
                        s.chipZoomReset,
                        s.cmdZoomReset,
                      ),
                      (Icons.bar_chart_outlined, s.chipUsage, s.cmdUsage),
                    ])
                  ActionChip(
                    avatar: Icon(icon, size: 18),
                    label: Text(label),
                    onPressed: () => _sendSuggestion(command),
                  ),
                ActionChip(
                  avatar: const Icon(Icons.my_location_outlined, size: 18),
                  label: Text(s.chipShowMeWhere),
                  onPressed: _fillShowMeWhere,
                ),
              ],
            ),
            const SizedBox(height: 24),
            SectionTitle(s.helpTitle),
            const SizedBox(height: 8),
            Text(
              controller.catalogFromPc
                  ? s.catalogFromPc(controller.catalog.length)
                  : s.catalogBuiltIn(controller.catalog.length),
              style: const TextStyle(
                color: SayDeskColors.textSecondary,
                fontSize: 13,
                height: 1.4,
              ),
            ),
            const SizedBox(height: 12),
            GlassCard(
              padding: EdgeInsets.zero,
              child: ExpansionTile(
                title: Text(
                  '${s.helpTitle} (${controller.catalog.length})',
                  style: const TextStyle(fontWeight: FontWeight.w600),
                ),
                subtitle: Text(s.helpNote),
                children: [
                  Padding(
                    padding: const EdgeInsets.fromLTRB(16, 0, 16, 8),
                    child: TextField(
                      onChanged: (value) => setState(
                        () => _helpQuery = value.trim().toLowerCase(),
                      ),
                      decoration: const InputDecoration(
                        hintText: 'Search commands',
                        prefixIcon: Icon(Icons.search_outlined),
                        isDense: true,
                      ),
                    ),
                  ),
                  for (final entry in controller.catalog.where((e) {
                    if (_helpQuery.isEmpty) return true;
                    return e.name.toLowerCase().contains(_helpQuery) ||
                        e.description.toLowerCase().contains(_helpQuery) ||
                        e.example.toLowerCase().contains(_helpQuery);
                  }))
                    ListTile(
                      dense: true,
                      title: Text(
                        entry.description.isEmpty
                            ? entry.name
                            : entry.description,
                        style: const TextStyle(fontSize: 14),
                      ),
                      subtitle: Text(
                        [
                          entry.name,
                          if (entry.example.isNotEmpty && entry.example != '—')
                            entry.example,
                        ].join('  •  '),
                        style: const TextStyle(fontSize: 12),
                      ),
                      trailing: entry.firstExample == null
                          ? null
                          : const Icon(Icons.edit_outlined, size: 18),
                      onTap: entry.firstExample == null
                          ? null
                          : () => _fillExample(entry.firstExample!),
                    ),
                ],
              ),
            ),
            const SizedBox(height: 24),
            SectionTitle(s.logTitle),
            const SizedBox(height: 16),
            if (controller.log.isEmpty)
              GlassCard(
                padding: EdgeInsets.zero,
                child: EmptyState(title: s.logEmpty),
              )
            else
              GlassCard(
                padding: const EdgeInsets.symmetric(
                  horizontal: 16,
                  vertical: 8,
                ),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    for (final (index, entry) in controller.log.indexed) ...[
                      if (index > 0) const Divider(height: 1),
                      Padding(
                        padding: const EdgeInsets.symmetric(vertical: 10),
                        child: Row(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Container(
                              width: 34,
                              height: 34,
                              decoration: BoxDecoration(
                                shape: BoxShape.circle,
                                color: switch (entry.kind) {
                                  LogKind.sent => SayDeskColors.teal,
                                  LogKind.ok => SayDeskColors.success,
                                  LogKind.fail => SayDeskColors.danger,
                                  LogKind.info => SayDeskColors.textSecondary,
                                }.withValues(alpha: 0.16),
                              ),
                              child: Icon(
                                switch (entry.kind) {
                                  LogKind.sent => Icons.arrow_upward,
                                  LogKind.ok => Icons.check_circle_outline,
                                  LogKind.fail => Icons.error_outline,
                                  LogKind.info => Icons.info_outline,
                                },
                                size: 19,
                                color: switch (entry.kind) {
                                  LogKind.sent => SayDeskColors.lilac,
                                  LogKind.ok => SayDeskColors.success,
                                  LogKind.fail => const Color(0xFFFCA5A5),
                                  LogKind.info => SayDeskColors.textSecondary,
                                },
                              ),
                            ),
                            const SizedBox(width: 12),
                            Expanded(
                              child: Column(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  Text(
                                    entry.text,
                                    style: const TextStyle(height: 1.4),
                                  ),
                                  const SizedBox(height: 4),
                                  Text(
                                    _timeLabel(entry.time),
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
                      // Vision click জিনিসটা খুঁজে পেয়েছে: সবচেয়ে নতুন
                      // entry হলে হ্যাঁ/না button, যাতে পুরনো প্রশ্নে ভুল
                      // করে click না হয়ে যায়।
                      if (entry.needsConfirmation &&
                          index == 0 &&
                          entry.time != _answeredVisionAt)
                        Padding(
                          padding: const EdgeInsets.fromLTRB(46, 0, 0, 12),
                          child: Row(
                            children: [
                              GradientButton(
                                onPressed: () => _sendYesNo(true),
                                label: s.yesButton,
                                expand: false,
                              ),
                              const SizedBox(width: 12),
                              OutlinedButton(
                                onPressed: () => _sendYesNo(false),
                                child: Text(s.noButton),
                              ),
                            ],
                          ),
                        ),
                      // PC কাছাকাছি command সাজিয়ে পাঠালে tap করার মতো করে দেখানো।
                      if (entry.suggestions.isNotEmpty)
                        Padding(
                          padding: const EdgeInsets.fromLTRB(46, 0, 0, 12),
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              Text(
                                s.suggestionsTitle,
                                style: const TextStyle(
                                  color: SayDeskColors.textSecondary,
                                  fontSize: 13,
                                ),
                              ),
                              const SizedBox(height: 8),
                              Wrap(
                                spacing: 8,
                                runSpacing: 8,
                                children: [
                                  for (final suggestion in entry.suggestions)
                                    ActionChip(
                                      label: Text(suggestion),
                                      onPressed: () =>
                                          _sendSuggestion(suggestion),
                                    ),
                                ],
                              ),
                            ],
                          ),
                        ),
                    ],
                  ],
                ),
              ),
          ],
        );
      },
    );
  }

  String _timeLabel(DateTime time) {
    String two(int n) => n.toString().padLeft(2, '0');
    return '${two(time.hour)}:${two(time.minute)}:${two(time.second)}';
  }
}
