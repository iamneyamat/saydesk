/// Tell the PC what to do: what was said and done in the middle, and
/// below it, under the thumb, the buttons, the text box and the
/// microphone.
library;

import 'package:flutter/material.dart';

import '../state/app_controller.dart';
import '../state/own_buttons.dart';
import '../theme/app_theme.dart';
import '../widgets/brand_widgets.dart';
import 'commands_page.dart';
import 'files_page.dart';
import 'own_buttons_page.dart';

class TalkTab extends StatefulWidget {
  const TalkTab({super.key, required this.controller});

  final AppController controller;

  @override
  State<TalkTab> createState() => _TalkTabState();
}

class _TalkTabState extends State<TalkTab> {
  final TextEditingController _text = TextEditingController();
  final FocusNode _focus = FocusNode();

  /// The question that was answered here already.
  DateTime? _answeredAt;

  AppController get _c => widget.controller;

  @override
  void dispose() {
    _text.dispose();
    _focus.dispose();

    super.dispose();
  }

  void _say(String? message) {
    if (!mounted || message == null) return;
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(SnackBar(content: Text(message)));
  }

  /// The list shows what was sent; words are needed only when it did
  /// not go out at once.
  void _tell(SendResult result) {
    if (result != SendResult.sent) _say(_c.strings.sendResult(result));
  }

  void _send() {
    if (_text.text.trim().isEmpty) return;
    final result = _c.sendCommand(_text.text);
    if (result != SendResult.notConnected) _text.clear();
    _tell(result);
  }

  void _fill(String text) {
    _text.text = text;
    _text.selection = TextSelection.collapsed(offset: text.length);
    _focus.requestFocus();
  }

  Future<void> _toggleVoice() async => _say(await _c.toggleTalk());

  void _action(String action, String label) {
    if (!_c.sendAction(action, label)) _say(_c.strings.connectFirst);
  }

  Future<void> _openCommands() async {
    final example = await Navigator.of(context).push<String>(
      MaterialPageRoute(builder: (_) => CommandsPage(controller: _c)),
    );
    if (example != null && mounted) _fill(example);
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: _c,
    builder: (context, _) {
      final shared = _c.takeSharedText();
      if (shared != null) {
        WidgetsBinding.instance.addPostFrameCallback((_) {
          if (mounted) _fill(shared);
        });
      }
      return LayoutBuilder(
        builder: (context, room) => Column(
          children: [
            Expanded(child: _c.log.isEmpty ? _empty() : _history()),
            // A phone on its side: the text box matters more.
            if (room.maxHeight >= 180) _quickRow(),
            _composer(),
          ],
        ),
      );
    },
  );

  Widget _empty() {
    final s = _c.strings;
    final type = Theme.of(context).textTheme;
    return SingleChildScrollView(
      padding: const EdgeInsets.symmetric(
        horizontal: Gap.edge,
        vertical: Gap.xl,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(s.talkTitle, style: type.headlineSmall),
          const SizedBox(height: Gap.s),
          Text(
            s.talkEmpty,
            style: type.bodyMedium!.copyWith(color: context.look.dim),
          ),
          const SizedBox(height: Gap.s),
          for (final example in s.examples)
            InkWell(
              onTap: () => _fill(example),
              child: Container(
                width: double.infinity,
                constraints: const BoxConstraints(minHeight: 48),
                alignment: Alignment.centerLeft,
                decoration: BoxDecoration(
                  border: Border(bottom: BorderSide(color: context.look.line)),
                ),
                padding: const EdgeInsets.symmetric(vertical: Gap.s),
                child: Text(example, style: type.bodyMedium),
              ),
            ),
        ],
      ),
    );
  }

  Widget _history() {
    final log = _c.log;
    return ListView.builder(
      // The newest is next to the text box.
      reverse: true,
      padding: const EdgeInsets.symmetric(
        horizontal: Gap.edge,
        vertical: Gap.m,
      ),
      itemCount: log.length,
      itemBuilder: (context, index) => _LogLine(
        entry: log[index],
        controller: _c,
        // Only the newest question may still be answered.
        onYesNo:
            index == 0 &&
                log[index].needsConfirmation &&
                log[index].time != _answeredAt
            ? (yes) {
                setState(() => _answeredAt = log[index].time);
                _tell(_c.sendCommand(yes ? 'yes' : 'no', canWait: false));
              }
            : null,
        onSuggestion: (text) => _tell(_c.sendCommand(text)),
      ),
    );
  }

  Widget _quickRow() {
    final s = _c.strings;
    final on = _c.isConnected;
    Widget chip(IconData? icon, String label, VoidCallback? onTap) => Padding(
      padding: const EdgeInsets.only(right: Gap.s),
      child: ActionChip(
        avatar: icon == null ? null : Icon(icon),
        label: Text(label),
        onPressed: onTap,
      ),
    );
    VoidCallback? act(String action, String label) =>
        on ? () => _action(action, label) : null;
    return SizedBox(
      height: 56,
      child: ListView(
        scrollDirection: Axis.horizontal,
        padding: const EdgeInsets.symmetric(horizontal: Gap.edge),
        children: [
          for (final OwnButton button in _c.ownButtons)
            chip(
              Icons.play_arrow,
              button.name,
              on && _c.runningButton == null
                  ? () => _c.runButton(button)
                  : null,
            ),
          chip(
            Icons.photo_camera_outlined,
            s.screenshot,
            act('screenshot', s.screenshot),
          ),
          chip(
            Icons.volume_down_outlined,
            s.volumeDown,
            act('volume_down', s.volumeDown),
          ),
          chip(
            Icons.volume_up_outlined,
            s.volumeUp,
            act('volume_up', s.volumeUp),
          ),
          chip(
            Icons.volume_off_outlined,
            s.soundOff,
            act('volume_mute', s.soundOff),
          ),
          chip(
            Icons.undo,
            s.undo,
            on ? () => _tell(_c.sendCommand(s.undoCommand)) : null,
          ),
          chip(Icons.search, s.allCommands, _openCommands),
          chip(
            Icons.add,
            s.ownButtons,
            () => Navigator.of(context).push(
              MaterialPageRoute<void>(
                builder: (_) => OwnButtonsPage(controller: _c),
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _composer() {
    final s = _c.strings;
    final c = context.look;
    final type = Theme.of(context).textTheme;
    final micOn = _c.talking;
    final heard = _c.talkLine;
    return Padding(
      padding: const EdgeInsets.fromLTRB(Gap.s, Gap.xs, Gap.edge, Gap.m),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (heard != null)
            Padding(
              padding: const EdgeInsets.fromLTRB(Gap.m, 0, 0, Gap.s),
              child: Semantics(
                liveRegion: true,
                child: Text(
                  heard,
                  maxLines: 4,
                  overflow: TextOverflow.ellipsis,
                  style: type.bodyMedium!.copyWith(color: c.accentText),
                ),
              ),
            ),
          Row(
            crossAxisAlignment: CrossAxisAlignment.end,
            children: [
              SizedBox(
                height: 56,
                child: IconButton(
                  tooltip: s.files,
                  icon: Icon(Icons.attach_file, color: c.dim),
                  onPressed: () => Navigator.of(context).push(
                    MaterialPageRoute<void>(
                      builder: (_) => FilesPage(controller: _c),
                    ),
                  ),
                ),
              ),
              Expanded(
                child: TextField(
                  controller: _text,
                  focusNode: _focus,
                  minLines: 1,
                  maxLines: 5,
                  textInputAction: TextInputAction.send,
                  onSubmitted: (_) => _send(),
                  style: type.bodyLarge,
                  decoration: InputDecoration(
                    hintText: s.composerHint,
                    contentPadding: const EdgeInsets.symmetric(
                      horizontal: Gap.l,
                      vertical: Gap.l,
                    ),
                  ),
                ),
              ),
              const SizedBox(width: Gap.s),
              // One place for both: words to send, or a voice to hear.
              ValueListenableBuilder(
                valueListenable: _text,
                builder: (context, value, _) {
                  final write = value.text.trim().isNotEmpty && !micOn;
                  return IconButton.filled(
                    tooltip: write
                        ? s.send
                        : micOn
                        ? s.stopTalking
                        : s.talk,
                    style: IconButton.styleFrom(
                      backgroundColor: micOn ? c.accentSoft : c.accent,
                      foregroundColor: micOn ? c.accentText : Colors.white,
                      fixedSize: const Size(64, 56),
                      iconSize: 28,
                      shape: RoundedRectangleBorder(
                        borderRadius: BorderRadius.circular(Corner.card),
                      ),
                    ),
                    onPressed: write ? _send : _toggleVoice,
                    icon: Icon(
                      write
                          ? Icons.arrow_upward
                          : micOn
                          ? Icons.stop
                          : Icons.mic,
                    ),
                  );
                },
              ),
            ],
          ),
        ],
      ),
    );
  }
}

/// One thing that was said or done.
class _LogLine extends StatelessWidget {
  const _LogLine({
    required this.entry,
    required this.controller,
    required this.onYesNo,
    required this.onSuggestion,
  });

  final LogEntry entry;
  final AppController controller;
  final void Function(bool yes)? onYesNo;
  final void Function(String text) onSuggestion;

  @override
  Widget build(BuildContext context) {
    final s = controller.strings;
    final c = context.look;
    final type = Theme.of(context).textTheme;
    final mine = entry.kind == LogKind.sent;
    final time = clockText(context, entry.time);
    if (mine) {
      return Align(
        alignment: Alignment.centerRight,
        child: Padding(
          padding: const EdgeInsets.only(left: 48, top: Gap.s, bottom: Gap.s),
          child: Container(
            padding: const EdgeInsets.symmetric(
              horizontal: 14,
              vertical: Gap.s + 2,
            ),
            decoration: BoxDecoration(
              color: c.accentSoft,
              borderRadius: BorderRadius.circular(Corner.control),
            ),
            child: SelectableText(entry.text, style: type.bodyMedium),
          ),
        ),
      );
    }
    final failed = entry.kind == LogKind.fail;
    return Padding(
      padding: const EdgeInsets.only(right: 32, top: Gap.xs, bottom: Gap.s),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          SelectableText(
            entry.text,
            style: type.bodyMedium!.copyWith(
              color: failed
                  ? c.dangerText
                  : entry.kind == LogKind.info
                  ? c.dim
                  : c.text,
            ),
          ),
          Text(time, style: type.bodySmall),
          if (entry.picture != null)
            Padding(
              padding: const EdgeInsets.only(top: Gap.s),
              child: ClipRRect(
                borderRadius: BorderRadius.circular(Corner.control),
                child: Image.memory(entry.picture!, cacheWidth: 900),
              ),
            ),
          if (onYesNo != null)
            Padding(
              padding: const EdgeInsets.only(top: Gap.s),
              child: Wrap(
                spacing: Gap.s,
                children: [
                  FilledButton(
                    onPressed: () => onYesNo!(true),
                    child: Text(s.yes),
                  ),
                  OutlinedButton(
                    onPressed: () => onYesNo!(false),
                    child: Text(s.no),
                  ),
                ],
              ),
            ),
          if (entry.suggestions.isNotEmpty) ...[
            const SizedBox(height: Gap.s),
            Text(s.tryOneOfThese, style: type.bodySmall),
            const SizedBox(height: Gap.xs),
            Wrap(
              spacing: Gap.s,
              runSpacing: Gap.xs,
              children: [
                for (final text in entry.suggestions)
                  ActionChip(
                    label: Text(text),
                    onPressed: () => onSuggestion(text),
                  ),
              ],
            ),
          ],
        ],
      ),
    );
  }
}
