/// The PC's screen on the whole phone, on its side, with everything
/// needed to work there: click, drag, scroll, type, keys, spoken and
/// written commands, and Stop.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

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
  static const _keys = [
    ('Enter', 'enter'),
    ('Backspace', 'backspace'),
    ('Esc', 'esc'),
    ('Tab', 'tab'),
    ('Copy', 'ctrl+c'),
    ('Paste', 'ctrl+v'),
    ('Undo', 'ctrl+z'),
    ('Select all', 'ctrl+a'),
    ('Save', 'ctrl+s'),
    ('Windows', 'win'),
    ('Switch app', 'alt+tab'),
    ('←', 'left'),
    ('↑', 'up'),
    ('↓', 'down'),
    ('→', 'right'),
    ('Delete', 'delete'),
  ];

  final _text = TextEditingController();
  late final bool _liveBefore;
  late final int _fpsBefore;
  bool _sideways = true;
  bool _typing = false;
  bool _dragging = false;
  bool _listening = false;
  bool _spoken = false;
  String? _message;
  Timer? _messageTimer;

  @override
  void initState() {
    super.initState();
    _liveBefore = widget.controller.liveEnabled;
    _fpsBefore = widget.controller.liveFps;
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
    if (_listening) unawaited(widget.controller.phoneSpeech.stop());
    _text.dispose();
    super.dispose();
  }

  /// Smoother and sharper than in the small view.
  void _watch() {
    final media = MediaQuery.of(context);
    final longest = media.size.longestSide * media.devicePixelRatio;
    widget.controller.setLive(
      enabled: true,
      fps: math.max(5, _fpsBefore),
      width: longest.round().clamp(1280, 1920),
    );
  }

  void _leave() {
    widget.controller.setLive(enabled: _liveBefore, fps: _fpsBefore);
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
            ? c.strings.refreshScreen
            : c.strings.notConnectedAction,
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
    // Stop ends the work, not the view.
    if (sent) _watch();
    _say(
      sent
          ? controller.strings.stopSent
          : controller.strings.notConnectedAction,
    );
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

  Future<void> _speak() async {
    final controller = widget.controller;
    final voice = controller.phoneSpeech;
    if (_listening) {
      _spoken = false;
      await voice.stop();
      if (mounted) setState(() => _listening = false);
      return;
    }
    if (!await voice.init()) {
      _say(controller.strings.voiceUnavailable);
      return;
    }
    if (!mounted) return;
    _spoken = true;
    setState(() => _listening = true);
    await voice.start(
      localeId: controller.voiceLocaleId,
      onWords: (words, isFinal) {
        if (!mounted || words.isEmpty) return;
        if (isFinal && _spoken) {
          _spoken = false;
          _command(words);
        } else if (_spoken) {
          _say(words);
        }
      },
      onDone: () {
        if (mounted) setState(() => _listening = false);
      },
    );
    if (mounted && !voice.isListening) setState(() => _listening = false);
  }

  /// What to show over the picture: trouble first.
  String? _status() {
    final controller = widget.controller;
    final s = controller.strings;
    if (_message != null) return _message;
    if (_listening) return s.voiceListening;
    switch (controller.linkState) {
      case LinkState.connected:
        break;
      case LinkState.connecting:
        return s.statusConnecting;
      case LinkState.reconnecting:
        return s.statusReconnecting;
      case LinkState.pcOffline:
        return s.statusPcOffline;
      case LinkState.disconnected:
        return s.statusDisconnected;
    }
    final log = controller.log;
    if (log.isNotEmpty &&
        log.first.kind == LogKind.fail &&
        DateTime.now().difference(log.first.time) <
            const Duration(seconds: 6)) {
      return log.first.text;
    }
    return controller.brainProgress;
  }

  @override
  Widget build(BuildContext context) {
    final controller = widget.controller;
    return PopScope(
      canPop: false,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop) _leave();
      },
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
                    if (_typing) _keyboard(),
                  ],
                ),
              );
              final buttons = _buttons(wide ? Axis.vertical : Axis.horizontal);
              return wide
                  ? Row(children: [buttons, picture])
                  : Column(children: [picture, buttons]);
            },
          ),
        ),
      ),
    );
  }

  Widget _picture(AppController controller) => ListenableBuilder(
    listenable: controller,
    builder: (context, _) {
      final frame = controller.frameBytes;
      final status = _status();
      return Stack(
        fit: StackFit.expand,
        children: [
          if (frame == null)
            const Center(
              child: Text(
                'Waiting for the PC screen',
                style: TextStyle(color: SayDeskColors.textSecondary),
              ),
            )
          else
            LivePicture(
              controller: controller,
              frame: frame,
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
                child: Center(
                  child: Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 14,
                      vertical: 8,
                    ),
                    decoration: BoxDecoration(
                      color: SayDeskColors.navySurface.withValues(alpha: 0.94),
                      borderRadius: BorderRadius.circular(SayDeskRadius.pill),
                      border: Border.all(color: SayDeskColors.border),
                    ),
                    child: Text(
                      status,
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(color: Colors.white, fontSize: 14),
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
    final buttons = [
      _button(Icons.fullscreen_exit, 'Leave full screen', _leave),
      _button(Icons.screen_rotation_outlined, 'Turn the screen', _turn),
      _button(
        Icons.keyboard_outlined,
        'Type and keys',
        () => setState(() => _typing = !_typing),
        on: _typing,
      ),
      _button(
        _listening ? Icons.stop_rounded : Icons.mic_none_outlined,
        'Speak a command',
        _speak,
        on: _listening,
      ),
      _button(Icons.pan_tool_alt_outlined, 'Drag with one finger', () {
        setState(() => _dragging = !_dragging);
        _say(
          _dragging
              ? 'Drag is on: move a window or mark text with one finger.'
              : 'Drag is off: one finger scrolls.',
        );
      }, on: _dragging),
      _button(
        Icons.keyboard_arrow_up,
        'Scroll up',
        () => _sent(widget.controller.sendScroll(3)),
      ),
      _button(
        Icons.keyboard_arrow_down,
        'Scroll down',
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
        // Outside the scrolling part, so it is always in sight.
        _button(
          Icons.stop_circle_outlined,
          'Stop everything',
          _stop,
          color: SayDeskColors.danger,
        ),
      ],
    );
  }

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
      backgroundColor: on ? SayDeskColors.teal : Colors.transparent,
    ),
    icon: Icon(icon, color: on ? SayDeskColors.navy : color),
  );

  Widget _keyboard() => Material(
    color: SayDeskColors.navySurface,
    child: Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        SizedBox(
          height: 48,
          child: ListView(
            scrollDirection: Axis.horizontal,
            padding: const EdgeInsets.symmetric(horizontal: 4),
            children: [
              for (final (name, keys) in _keys)
                TextButton(
                  onPressed: () => _sent(widget.controller.sendKey(keys)),
                  child: Text(name),
                ),
            ],
          ),
        ),
        Padding(
          padding: const EdgeInsets.fromLTRB(8, 0, 8, 8),
          child: Row(
            children: [
              Expanded(
                child: TextField(
                  controller: _text,
                  autofocus: true,
                  // Words for the PC, maybe a password.
                  autocorrect: false,
                  enableSuggestions: false,
                  textInputAction: TextInputAction.send,
                  // Keep the keyboard open for the next words.
                  onEditingComplete: _type,
                  decoration: const InputDecoration(
                    isDense: true,
                    hintText: 'Text or a command',
                  ),
                ),
              ),
              const SizedBox(width: 8),
              FilledButton(
                style: FilledButton.styleFrom(minimumSize: const Size(72, 48)),
                onPressed: _type,
                child: const Text('Type it'),
              ),
              const SizedBox(width: 8),
              OutlinedButton(
                style: OutlinedButton.styleFrom(
                  minimumSize: const Size(72, 48),
                ),
                onPressed: () {
                  if (_command(_text.text)) _text.clear();
                },
                child: const Text('Do it'),
              ),
            ],
          ),
        ),
      ],
    ),
  );
}
