/// Live screen tab: PC থেকে আসা ছবি দেখা, ছবিতে tap করে PC-তে click পাঠানো।
///
/// PC প্রতি সেকেন্ডে কয়েকটা ছবি (frame) পাঠায়, সেগুলো পরপর দেখানো হয়।
/// আঙুলের কাজগুলো [LivePicture]-এ; পুরো screen-এর view [LiveFullScreen]।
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
  void _showResult(bool sent) {
    final s = widget.controller.strings;
    final messenger = ScaffoldMessenger.of(context);
    messenger.hideCurrentSnackBar();
    messenger.showSnackBar(
      SnackBar(
        content: Text(
          sent
              ? s.clickSent
              : widget.controller.isConnected && !widget.controller.canPoint
              ? s.refreshScreen
              : s.notConnectedAction,
        ),
        duration: const Duration(seconds: 1),
      ),
    );
  }

  /// Phone-এর screen অনুযায়ী PC-কে কত চওড়া ছবি পাঠাতে বলা হবে।
  /// Zoom করে দেখার জন্য একটু বাড়তি রাখা হয়।
  int _requestedWidth(BuildContext context) {
    final media = MediaQuery.of(context);
    final physical = media.size.width * media.devicePixelRatio;
    return (physical * 1.5).round().clamp(640, 1920);
  }

  /// "Show me where": ask what to point at, send it as a command,
  /// and turn live on so the marker lands on a fresh picture.
  /// The PC marks the place; it does not click.
  Future<void> _showMeWhere() async {
    final controller = widget.controller;
    final s = controller.strings;
    final target = await showDialog<String>(
      context: context,
      builder: (context) => _ShowMeWhereDialog(
        title: s.showMeWhereTitle,
        body: s.showMeWhereBody,
        hint: s.showMeWhereFieldHint,
        sendLabel: s.chipShowMeWhere,
        cancelLabel: s.cancel,
      ),
    );
    if (!mounted || target == null || target.trim().isEmpty) return;
    if (!controller.liveEnabled) {
      controller.setLive(enabled: true, width: _requestedWidth(context));
    }
    if (controller.sendCommand(s.showMeWhere(target.trim()), canWait: false) !=
        SendResult.sent) {
      ScaffoldMessenger.of(context)
          .showSnackBar(SnackBar(content: Text(s.notConnectedAction)));
    }
  }

  Future<void> _openFullScreen() => Navigator.of(context).push(
    MaterialPageRoute<void>(
      builder: (_) => LiveFullScreen(controller: widget.controller),
    ),
  );

  @override
  Widget build(BuildContext context) {
    final controller = widget.controller;
    return ListenableBuilder(
      listenable: controller,
      builder: (context, _) {
        final s = controller.strings;
        final frame = controller.frameBytes;
        final mark = controller.annotation;
        return Column(
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(12, 8, 12, 0),
              child: Row(
                children: [
                  Switch(
                    value: controller.liveEnabled,
                    onChanged: (value) => controller.setLive(
                      enabled: value,
                      width: _requestedWidth(context),
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: Text(
                      controller.liveEnabled ? s.liveOn : s.liveOff,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(
                        fontSize: 16,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                  ),
                  PopupMenuButton<int>(
                    tooltip: s.liveFps,
                    icon: const Icon(Icons.speed_outlined),
                    initialValue: controller.liveFps,
                    onSelected: (fps) => controller.setLive(
                      enabled: controller.liveEnabled,
                      fps: fps,
                      width: _requestedWidth(context),
                    ),
                    itemBuilder: (_) => [
                      for (final fps in const [1, 2, 5, 10])
                        PopupMenuItem(
                          value: fps,
                          child: Text(
                            fps == 1
                                ? '1 picture a second'
                                : '$fps pictures a second',
                          ),
                        ),
                    ],
                  ),
                  IconButton(
                    tooltip: s.screenshot,
                    icon: const Icon(Icons.photo_camera_outlined),
                    onPressed: () {
                      if (!controller.sendAction('screenshot', s.screenshot)) {
                        _showResult(false);
                      }
                    },
                  ),
                  IconButton(
                    tooltip: s.chipShowMeWhere,
                    icon: const Icon(Icons.my_location_outlined),
                    onPressed: _showMeWhere,
                  ),
                ],
              ),
            ),
            if (mark != null)
              Padding(
                padding: const EdgeInsets.fromLTRB(20, 0, 8, 0),
                child: Row(
                  children: [
                    Expanded(
                      child: Text(
                        s.marked(mark.label),
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(
                          color: SayDeskColors.cyan,
                          fontWeight: FontWeight.w600,
                          fontSize: 13,
                        ),
                      ),
                    ),
                    IconButton(
                      icon: const Icon(Icons.close, size: 20),
                      tooltip: s.clearMarkButton,
                      onPressed: controller.dismissAnnotation,
                    ),
                  ],
                ),
              ),
            Expanded(
              child: Container(
                margin: const EdgeInsets.fromLTRB(16, 4, 16, 12),
                decoration: BoxDecoration(
                  color: const Color(0xFF05090F),
                  borderRadius: BorderRadius.circular(SayDeskRadius.card),
                  border: Border.all(color: SayDeskColors.border),
                ),
                clipBehavior: Clip.antiAlias,
                child: frame == null
                    ? Center(
                        child: SingleChildScrollView(
                          child: EmptyState(title: s.liveEmpty, mascotSize: 64),
                        ),
                      )
                    : LivePicture(
                        controller: controller,
                        frame: frame,
                        onSent: _showResult,
                      ),
              ),
            ),
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 0, 16, 12),
              child: SizedBox(
                width: double.infinity,
                child: FilledButton.icon(
                  onPressed: _openFullScreen,
                  icon: const Icon(Icons.fullscreen),
                  label: const Text('Full screen'),
                ),
              ),
            ),
          ],
        );
      },
    );
  }
}

class _ShowMeWhereDialog extends StatefulWidget {
  const _ShowMeWhereDialog({
    required this.title,
    required this.body,
    required this.hint,
    required this.sendLabel,
    required this.cancelLabel,
  });

  final String title;
  final String body;
  final String hint;
  final String sendLabel;
  final String cancelLabel;

  @override
  State<_ShowMeWhereDialog> createState() => _ShowMeWhereDialogState();
}

class _ShowMeWhereDialogState extends State<_ShowMeWhereDialog> {
  final TextEditingController _target = TextEditingController();

  @override
  void dispose() {
    _target.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return AlertDialog(
      title: Text(widget.title),
      content: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(widget.body),
          const SizedBox(height: 16),
          TextField(
            controller: _target,
            autofocus: true,
            textInputAction: TextInputAction.send,
            onSubmitted: (value) {
              if (value.trim().isNotEmpty) Navigator.of(context).pop(value);
            },
            onChanged: (_) => setState(() {}),
            decoration: InputDecoration(hintText: widget.hint),
          ),
        ],
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: Text(widget.cancelLabel),
        ),
        FilledButton(
          onPressed: _target.text.trim().isEmpty
              ? null
              : () => Navigator.of(context).pop(_target.text),
          child: Text(widget.sendLabel),
        ),
      ],
    );
  }
}
