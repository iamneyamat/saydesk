/// The PC's screen on the whole phone, on its side, with everything
/// needed to work there: click, drag, scroll, type, keys, spoken and
/// written commands, and Stop.
library;

import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../l10n/strings.dart';
import '../state/app_controller.dart';
import '../theme/app_theme.dart';
import '../widgets/live_picture.dart';

class LiveFullScreen extends StatefulWidget {
  const LiveFullScreen({super.key, required this.controller});

  final AppController controller;

  @override
  State<LiveFullScreen> createState() => _LiveFullScreenState();
}

class _LiveFullScreenState extends State<LiveFullScreen> {
  static const _landscape = [
    DeviceOrientation.landscapeLeft,
    DeviceOrientation.landscapeRight,
  ];

  /// Shown on the button, sent to the PC.
  static List<(String, String)> _keys(AppStrings s) => [
    ('Enter', 'enter'),
    ('Backspace', 'backspace'),
    ('Esc', 'esc'),
    ('Tab', 'tab'),
    ('Copy', 'ctrl+c'),
    ('Paste', 'ctrl+v'),
    ('Undo', 'ctrl+z'),
    (s.selectAll, 'ctrl+a'),
    ('Save', 'ctrl+s'),
    ('Windows', 'win'),
    (s.switchApp, 'alt+tab'),
    ('←', 'left'),
    ('↑', 'up'),
    ('↓', 'down'),
    ('→', 'right'),
    ('Delete', 'delete'),
  ];

  final _text = TextEditingController();
  late final bool _liveBefore;
  bool _sideways = true;
  bool _typing = false;
  bool _dragging = false;

  String? _message;
  Timer? _messageTimer;

  @override
  void initState() {
    super.initState();
    _liveBefore = widget.controller.liveEnabled;
    unawaited(SystemChrome.setPreferredOrientations(_landscape));
    unawaited(
      SystemChrome.setEnabledSystemUIMode(SystemUiMode.immersiveSticky),
    );
    // After the first build: this rebuilds the page underneath too.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _watch();
    });
  }

  @override
  void dispose() {
    unawaited(SystemChrome.setPreferredOrientations(const []));
    unawaited(SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge));
    _messageTimer?.cancel();

    _text.dispose();
    super.dispose();
  }

  /// Sharper than in the small view.
  void _watch() {
    final media = MediaQuery.of(context);
    final longest = media.size.longestSide * media.devicePixelRatio;
    widget.controller.setLive(
      enabled: true,
      width: longest.round().clamp(1280, 1920),
    );
  }

  void _leave() {
    widget.controller.setLive(enabled: _liveBefore);
    Navigator.of(context).pop();
  }

  void _say(String message) {
    if (!mounted) return;
    _messageTimer?.cancel();
    setState(() => _message = message);
    _messageTimer = Timer(const Duration(seconds: 3), () {
      if (mounted) setState(() => _message = null);
    });
  }

  void _sent(bool sent) {
    if (!sent) {
      final c = widget.controller;
      _say(
        c.isConnected && !c.canPoint
            ? c.strings.oldPicture
            : c.strings.connectFirst,
      );
    }
  }

  void _turn() {
    setState(() => _sideways = !_sideways);
    unawaited(
      SystemChrome.setPreferredOrientations(
        _sideways ? _landscape : const [DeviceOrientation.portraitUp],
      ),
    );
  }

  void _stop() {
    final controller = widget.controller;
    final sent = controller.stopAll();
    _say(sent ? controller.strings.stopSent : controller.strings.connectFirst);
  }

  void _type() {
    if (_text.text.isEmpty) return;
    final sent = widget.controller.sendTyping(_text.text);
    if (sent) _text.clear();
    _sent(sent);
  }

  bool _command(String text) {
    if (text.trim().isEmpty) return false;
    final controller = widget.controller;
    final result = controller.sendCommand(text);
    _say(
      result == SendResult.notConnected
          ? controller.strings.sendResult(result)
          : text.trim(),
    );
    return result != SendResult.notConnected;
  }

  /// What to show over the picture: trouble first.
  String? _status() {
    final controller = widget.controller;
    final s = controller.strings;
    if (_message != null) return _message;
    switch (controller.linkState) {
      case LinkState.connected:
        break;
      case LinkState.connecting:
        return s.connecting;
      case LinkState.reconnecting:
        return s.reconnecting;
      case LinkState.pcOffline:
        return s.pcOffline;
      case LinkState.disconnected:
        return s.disconnected;
    }
    final newest = controller.log.firstOrNull;
    if (_question() case final question?) return question.text;
    final fresh =
        newest != null &&
        DateTime.now().difference(newest.time) < const Duration(seconds: 6);
    if (fresh && newest.kind == LogKind.fail) return newest.text;
    if (controller.talkLine case final line?) {
      final step = controller.brainProgress;
      return step == null ? line : '$line\n$step';
    }
    if (controller.brainProgress case final step?) return step;
    // What came of the last command.
    return fresh && newest.kind == LogKind.ok ? newest.text : null;
  }

  /// A yes or no the PC waits for, as long as nothing came after it.
  LogEntry? _question() {
    final newest = widget.controller.log.firstOrNull;
    return newest != null && newest.needsConfirmation ? newest : null;
  }

  Future<void> _talk() async {
    final trouble = await widget.controller.toggleTalk();
    if (trouble != null) _say(trouble);
  }

  @override
  Widget build(BuildContext context) {
    final controller = widget.controller;
    return PopScope(
      canPop: false,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop) _leave();
      },
      child: Theme(
        data: AppTheme.dark,
        child: Scaffold(
          backgroundColor: Colors.black,
          body: SafeArea(
            child: Builder(
              builder: (context) {
                final size = MediaQuery.sizeOf(context);
                final wide = size.width > size.height;
                final picture = Expanded(
                  child: Column(
                    children: [
                      Expanded(child: _picture(controller)),
                      if (_typing) _keyboard(widget.controller.strings),
                    ],
                  ),
                );
                final buttons = _buttons(
                  wide ? Axis.vertical : Axis.horizontal,
                );
                return wide
                    ? Row(children: [buttons, picture])
                    : Column(children: [picture, buttons]);
              },
            ),
          ),
        ),
      ),
    );
  }

  Widget _picture(AppController controller) => ListenableBuilder(
    listenable: controller,
    builder: (context, _) {
      final status = _status();
      return Stack(
        fit: StackFit.expand,
        children: [
          if (!controller.hasPicture)
            Center(
              child: Text(
                controller.strings.waitingForScreen,
                style: const TextStyle(color: Colors.white70),
              ),
            )
          else
            LivePicture(
              controller: controller,
              onSent: _sent,
              dragMode: _dragging,
              showButtons: false,
            ),
          if (status != null)
            Positioned(
              top: 8,
              left: 24,
              right: 24,
              child: IgnorePointer(
                // Only a question takes touches; the PC is under it.
                ignoring: _question() == null || _message != null,
                child: Center(
                  child: Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 14,
                      vertical: 8,
                    ),
                    decoration: BoxDecoration(
                      color: const Color(0xE6131415),
                      borderRadius: BorderRadius.circular(Corner.control),
                    ),
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Semantics(
                          liveRegion: true,
                          child: Text(
                            status,
                            maxLines: 3,
                            overflow: TextOverflow.ellipsis,
                            textAlign: TextAlign.center,
                            style: const TextStyle(
                              color: Colors.white,
                              fontSize: 15,
                            ),
                          ),
                        ),
                        if (_question() != null && _message == null) ...[
                          const SizedBox(height: Gap.s),
                          Row(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              OutlinedButton(
                                onPressed: () => _command('no'),
                                child: Text(controller.strings.no),
                              ),
                              const SizedBox(width: Gap.s),
                              FilledButton(
                                onPressed: () => _command('yes'),
                                child: Text(controller.strings.yes),
                              ),
                            ],
                          ),
                        ],
                      ],
                    ),
                  ),
                ),
              ),
            ),
        ],
      );
    },
  );

  Widget _buttons(Axis axis) {
    final s = widget.controller.strings;
    final buttons = [
      _button(Icons.fullscreen_exit, s.leaveFullScreen, _leave),
      _button(Icons.screen_rotation_outlined, s.turnScreen, _turn),
      _button(
        Icons.keyboard_outlined,
        s.typeAndKeys,
        () => setState(() => _typing = !_typing),
        on: _typing,
      ),

      _button(Icons.pan_tool_alt_outlined, s.dragOneFinger, () {
        setState(() => _dragging = !_dragging);
        _say(_dragging ? s.dragOn : s.dragOff);
      }, on: _dragging),
      _button(
        Icons.keyboard_arrow_up,
        s.scrollUp,
        () => _sent(widget.controller.sendScroll(3)),
      ),
      _button(
        Icons.keyboard_arrow_down,
        s.scrollDown,
        () => _sent(widget.controller.sendScroll(-3)),
      ),
    ];
    return Flex(
      direction: axis,
      children: [
        Expanded(
          child: SingleChildScrollView(
            scrollDirection: axis,
            child: Flex(direction: axis, children: buttons),
          ),
        ),
        // Outside the scrolling part, so they are always in sight, and
        // with their names: an icon alone did not say what it is for.
        ListenableBuilder(
          listenable: widget.controller,
          builder: (context, _) {
            final c = widget.controller;
            return Flex(
              direction: axis,
              mainAxisSize: MainAxisSize.min,
              children: [
                _named(
                  c.talking ? Icons.check : Icons.mic,
                  c.talking ? s.stopTalking : s.talk,
                  _talk,
                  fill: c.talking ? null : Look.dark.accent,
                ),
                if (c.canMute)
                  _named(
                    c.voiceMuted ? Icons.mic_off : Icons.mic_none,
                    c.voiceMuted ? s.unmute : s.mute,
                    () => c.setVoiceMuted(!c.voiceMuted),
                    fill: c.voiceMuted ? Look.dark.accent : null,
                  ),
                _named(
                  Icons.stop,
                  s.stop,
                  _stop,
                  tip: s.stopEverything,
                  color: Look.dark.dangerText,
                ),
              ],
            );
          },
        ),
      ],
    );
  }

  Widget _named(
    IconData icon,
    String name,
    VoidCallback onPressed, {
    String? tip,
    Color? fill,
    Color color = Colors.white,
  }) => Tooltip(
    message: tip ?? name,
    child: Semantics(
      button: true,
      child: InkWell(
        onTap: onPressed,
        borderRadius: BorderRadius.circular(Corner.control),
        child: SizedBox(
          width: 68,
          height: 56,
          child: Column(
            mainAxisAlignment: MainAxisAlignment.center,
            children: [
              Container(
                width: 44,
                height: 30,
                decoration: BoxDecoration(
                  color: fill,
                  borderRadius: BorderRadius.circular(Corner.control),
                ),
                child: Icon(icon, size: 22, color: color),
              ),
              const SizedBox(height: 2),
              Text(
                name,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                textScaler: MediaQuery.textScalerOf(context)
                    .clamp(maxScaleFactor: 1.2),
                style: TextStyle(color: color, fontSize: 12, height: 1.3),
              ),
            ],
          ),
        ),
      ),
    ),
  );

  Widget _button(
    IconData icon,
    String name,
    VoidCallback onPressed, {
    bool on = false,
    Color color = Colors.white,
  }) => IconButton(
    tooltip: name,
    isSelected: on,
    onPressed: onPressed,
    style: IconButton.styleFrom(
      minimumSize: const Size(48, 48),
      backgroundColor: on ? Look.dark.accent : Colors.transparent,
    ),
    icon: Icon(icon, color: on ? Colors.white : color),
  );

  /// Always dark here, like everything around the PC's picture.
  Widget _keyboard(AppStrings s) => Material(
    color: Look.dark.surface,
    child: Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        SizedBox(
          height: 48,
          child: ListView(
            scrollDirection: Axis.horizontal,
            padding: const EdgeInsets.symmetric(horizontal: 4),
            children: [
              for (final (name, keys) in _keys(s))
                TextButton(
                  onPressed: () => _sent(widget.controller.sendKey(keys)),
                  child: Text(name),
                ),
            ],
          ),
        ),
        Padding(
          padding: const EdgeInsets.fromLTRB(8, 0, 8, 8),
          child: LayoutBuilder(
            builder: (context, room) {
              final field = TextField(
                controller: _text,
                autofocus: true,
                // Words for the PC, maybe a password.
                autocorrect: false,
                enableSuggestions: false,
                textInputAction: TextInputAction.send,
                // Keep the keyboard open for the next words.
                onEditingComplete: _type,
                decoration: InputDecoration(
                  isDense: true,
                  hintText: s.textOrCommand,
                ),
              );
              final type = FilledButton(
                onPressed: _type,
                child: Text(s.typeIt),
              );
              final run = OutlinedButton(
                onPressed: () {
                  if (_command(_text.text)) _text.clear();
                },
                child: Text(s.doIt),
              );
              // Upright, the text needs the whole width.
              return room.maxWidth < 560
                  ? Column(
                      children: [
                        field,
                        const SizedBox(height: Gap.s),
                        Row(
                          children: [
                            Expanded(child: type),
                            const SizedBox(width: Gap.s),
                            Expanded(child: run),
                          ],
                        ),
                      ],
                    )
                  : Row(
                      children: [
                        Expanded(child: field),
                        const SizedBox(width: Gap.s),
                        type,
                        const SizedBox(width: Gap.s),
                        run,
                      ],
                    );
            },
          ),
        ),
      ],
    ),
  );
}
