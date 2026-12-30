/// The PC's screen: watch it, tap it, or take one picture of it. The
/// touches themselves are in [LivePicture]; the view on its side with
/// keyboard and drag is [LiveFullScreen].
library;

import 'package:flutter/material.dart';

import '../state/app_controller.dart';
import '../theme/app_theme.dart';
import '../widgets/brand_widgets.dart';
import '../widgets/live_picture.dart';
import 'live_full_screen.dart';

class LiveTab extends StatefulWidget {
  const LiveTab({super.key, required this.controller});

  final AppController controller;

  @override
  State<LiveTab> createState() => _LiveTabState();
}

class _LiveTabState extends State<LiveTab> {
  AppController get _c => widget.controller;

  void _say(String message) => ScaffoldMessenger.of(context)
    ..hideCurrentSnackBar()
    ..showSnackBar(SnackBar(content: Text(message)));

  /// A touch that went out shows on the picture; only trouble is said.
  void _touched(bool sent) {
    final s = _c.strings;
    if (!sent) _say(_c.isConnected ? s.oldPicture : s.connectFirst);
  }

  /// As wide as this phone can show, and a little more for zooming.
  int _width() {
    final media = MediaQuery.of(context);
    final physical = media.size.width * media.devicePixelRatio;
    return (physical * 1.5).round().clamp(640, 1920);
  }

  void _watch(bool on) => _c.setLive(enabled: on, width: _width());

  void _picture() {
    final s = _c.strings;
    if (!_c.sendAction('screenshot', s.screenshot)) _say(s.connectFirst);
  }

  Future<void> _talk() async {
    final trouble = await _c.toggleTalk();
    if (mounted && trouble != null) _say(trouble);
  }

  Future<void> _showMe() async {
    final s = _c.strings;
    final target = await showDialog<String>(
      context: context,
      builder: (_) => TextDialog(
        title: s.showMeTitle,
        body: s.showMeBody,
        hint: s.showMeHint,
        send: s.showMe,
        cancel: s.cancel,
      ),
    );
    if (!mounted || target == null) return;
    // The mark needs a fresh picture under it.
    if (!_c.liveEnabled) _watch(true);
    final result = _c.sendCommand(s.showMeCommand(target), canWait: false);
    if (result != SendResult.sent) _say(s.sendResult(result));
  }

  Future<void> _quality() async {
    final s = _c.strings;
    final fps = await showModalBottomSheet<int>(
      context: context,
      builder: (context) => SafeArea(
        child: RadioGroup<int>(
          groupValue: _c.liveFps,
          onChanged: (fps) => Navigator.of(context).pop(fps),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              for (final (fps, name) in [
                (5, s.qualitySaver),
                (15, s.qualityNormal),
                (30, s.qualitySmooth),
              ])
                RadioListTile(value: fps, title: Text(name)),
              const SizedBox(height: Gap.s),
            ],
          ),
        ),
      ),
    );
    if (fps == null || !mounted) return;
    _c.setLive(enabled: _c.liveEnabled, fps: fps, width: _width());
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: _c,
    builder: (context, _) {
      final s = _c.strings;
      final on = _c.isConnected;
      final at = _c.frameAt;
      final still = _c.hasPicture && !_c.liveEnabled && at != null;
      return Column(
        children: [
          Expanded(
            child: _c.hasPicture || _c.liveEnabled ? _screen() : _empty(),
          ),
          if (_c.talkLine case final line?)
            Padding(
              padding: const EdgeInsets.fromLTRB(Gap.edge, Gap.m, Gap.edge, 0),
              child: Semantics(
                liveRegion: true,
                child: Text(
                  line,
                  maxLines: 3,
                  overflow: TextOverflow.ellipsis,
                  textAlign: TextAlign.center,
                  style: Theme.of(context).textTheme.bodyMedium!
                      .copyWith(color: context.look.accentText),
                ),
              ),
            )
          else if (still)
            Padding(
              padding: const EdgeInsets.only(top: Gap.s),
              child: Text(
                s.pictureFrom(clockText(context, at)),
                style: Theme.of(context).textTheme.bodySmall,
              ),
            ),
          Padding(
            padding: const EdgeInsets.fromLTRB(Gap.s, Gap.s, Gap.s, Gap.xs),
            child: Row(
              children: [
                _Tool(
                  icon: Icons.photo_camera_outlined,
                  label: s.onePicture,
                  onTap: on ? _picture : null,
                ),
                _Tool(
                  icon: Icons.ads_click,
                  label: s.showMe,
                  onTap: on ? _showMe : null,
                ),
                _Tool(icon: Icons.tune, label: s.quality, onTap: _quality),
                _Tool(
                  icon: Icons.fullscreen,
                  label: s.fullScreen,
                  onTap: on
                      ? () => Navigator.of(context).push(
                          MaterialPageRoute<void>(
                            builder: (_) => LiveFullScreen(controller: _c),
                          ),
                        )
                      : null,
                ),
              ],
            ),
          ),
          Padding(
            padding: const EdgeInsets.fromLTRB(
              Gap.edge,
              Gap.xs,
              Gap.edge,
              Gap.m,
            ),
            child: Row(
              children: [
                Expanded(
                  child: _c.liveEnabled
                      ? OutlinedButton(
                          onPressed: () => _watch(false),
                          child: Text(s.stopWatching),
                        )
                      : FilledButton(
                          onPressed: on ? () => _watch(true) : null,
                          child: Text(s.watchLive),
                        ),
                ),
                const SizedBox(width: Gap.s),
                // Watching, the next thing is to say what to do there.
                Expanded(
                  child: _c.liveEnabled && !_c.talking
                      ? FilledButton.icon(
                          onPressed: on ? _talk : null,
                          icon: const Icon(Icons.mic),
                          label: Text(s.talk),
                        )
                      : OutlinedButton.icon(
                          onPressed: on || _c.talking ? _talk : null,
                          icon: Icon(_c.talking ? Icons.check : Icons.mic),
                          label: Text(_c.talking ? s.stopTalking : s.talk),
                        ),
                ),
              ],
            ),
          ),
        ],
      );
    },
  );

  Widget _screen() => ColoredBox(
    // The PC's own edges, in the light theme too.
    color: Colors.black,
    child: _c.hasPicture
        ? LivePicture(controller: _c, onSent: _touched)
        : Center(
            child: Text(
              _c.strings.waitingForScreen,
              style: const TextStyle(color: Colors.white),
            ),
          ),
  );

  Widget _empty() {
    final type = Theme.of(context).textTheme;
    return Center(
      child: SingleChildScrollView(
        padding: const EdgeInsets.symmetric(horizontal: 40, vertical: Gap.xl),
        child: Text(
          _c.strings.screenIntro,
          textAlign: TextAlign.center,
          style: type.bodyLarge!.copyWith(color: context.look.dim),
        ),
      ),
    );
  }
}

class _Tool extends StatelessWidget {
  const _Tool({required this.icon, required this.label, required this.onTap});

  final IconData icon;
  final String label;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final c = context.look;
    final colour = onTap == null ? c.dim : c.text;
    return Expanded(
      child: Semantics(
        button: true,
        enabled: onTap != null,
        child: InkWell(
          onTap: onTap,
          borderRadius: BorderRadius.circular(Corner.control),
          child: ConstrainedBox(
            constraints: const BoxConstraints(minHeight: 60),
            child: Column(
              mainAxisAlignment: MainAxisAlignment.center,
              children: [
                Icon(icon, color: colour),
                const SizedBox(height: Gap.xs),
                Text(
                  label,
                  maxLines: 2,
                  textAlign: TextAlign.center,
                  overflow: TextOverflow.ellipsis,
                  style: Theme.of(context).textTheme.labelMedium!
                      .copyWith(color: colour),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
