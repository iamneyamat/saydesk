/// The few parts every screen is made of.
library;

import 'package:flutter/material.dart';

import '../theme/app_theme.dart';

/// The SayDesk sign: a speech bubble with a cursor cut out of it.
/// Drawn, so it is sharp at every size (same shape as mark.svg on the PC).
class Mark extends StatelessWidget {
  const Mark({super.key, this.size = 24, this.color, this.flush = false});

  final double size;
  final Color? color;

  /// Without the air on its left side.
  final bool flush;

  @override
  Widget build(BuildContext context) => Transform.translate(
    offset: Offset(flush ? -size / 12 : 0, 0),
    child: CustomPaint(
      size: Size.square(size),
      painter: _MarkPainter(color ?? context.look.accentText),
    ),
  );
}

class _MarkPainter extends CustomPainter {
  const _MarkPainter(this.color);

  final Color color;

  static final Path _shape = _draw();

  static Path _draw() {
    final bubble = Path()
      ..addRRect(RRect.fromLTRBR(2, 2.5, 22, 17.5, const Radius.circular(4)));
    final tail = Path()
      ..moveTo(7.1, 17)
      ..lineTo(7.1, 20.6)
      ..quadraticBezierTo(7.2, 21.9, 8.6, 21.3)
      ..lineTo(13.4, 17)
      ..close();
    final cursor = Path()
      ..moveTo(9.1, 5.95)
      ..lineTo(16.0, 8.7)
      ..quadraticBezierTo(16.8, 9.3, 16.0, 9.85)
      ..lineTo(13.45, 10.7)
      ..lineTo(12.6, 13.2)
      ..quadraticBezierTo(12.0, 14.2, 11.4, 13.3)
      ..lineTo(8.35, 6.7)
      ..quadraticBezierTo(8.3, 5.9, 9.1, 5.95)
      ..close();
    return Path.combine(
      PathOperation.difference,
      Path.combine(PathOperation.union, bubble, tail),
      cursor,
    );
  }

  @override
  void paint(Canvas canvas, Size size) {
    canvas
      ..scale(size.width / 24)
      ..drawPath(_shape, Paint()..color = color);
  }

  @override
  bool shouldRepaint(_MarkPainter old) => old.color != color;
}

/// Heading over a group of rows.
class SectionTitle extends StatelessWidget {
  const SectionTitle(this.text, {super.key, this.note, this.trailing});

  final String text;
  final String? note;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) {
    final type = Theme.of(context).textTheme;
    return Padding(
      padding: const EdgeInsets.only(top: Gap.xxl, bottom: Gap.s),
      child: Row(
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Semantics(
                  header: true,
                  child: Text(text, style: type.titleMedium),
                ),
                if (note != null) Text(note!, style: type.bodySmall),
              ],
            ),
          ),
          ?trailing,
        ],
      ),
    );
  }
}

/// A dot in a state's colour. The words beside it say the state.
class StatusDot extends StatelessWidget {
  const StatusDot({super.key, required this.color, this.size = 8});

  final Color color;
  final double size;

  @override
  Widget build(BuildContext context) => Container(
    width: size,
    height: size,
    decoration: BoxDecoration(shape: BoxShape.circle, color: color),
  );
}

/// Something that needs a look now: a plain strip with words and
/// buttons. [colour] marks its edge.
class Strip extends StatelessWidget {
  const Strip({
    super.key,
    required this.child,
    this.actions = const [],
    this.colour,
    this.onClose,
    this.closeTooltip,
  });

  final Widget child;
  final List<Widget> actions;
  final Color? colour;
  final VoidCallback? onClose;
  final String? closeTooltip;

  @override
  Widget build(BuildContext context) {
    final c = context.look;
    return Container(
      width: double.infinity,
      decoration: BoxDecoration(
        color: c.surface,
        border: Border(
          bottom: BorderSide(
            color: colour ?? c.line,
            width: colour == null ? 1 : 2,
          ),
        ),
      ),
      padding: EdgeInsets.fromLTRB(
        Gap.edge,
        Gap.m,
        onClose == null ? Gap.edge : Gap.xs,
        Gap.m,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Expanded(child: child),
              if (onClose != null)
                IconButton(
                  icon: const Icon(Icons.close, size: 20),
                  tooltip: closeTooltip,
                  onPressed: onClose,
                ),
            ],
          ),
          if (actions.isNotEmpty) ...[
            const SizedBox(height: Gap.s),
            Wrap(spacing: Gap.s, runSpacing: Gap.s, children: actions),
          ],
        ],
      ),
    );
  }
}

/// One fixed time for the pictures of the screens, or they would differ
/// every minute.
@visibleForTesting
DateTime? debugClock;

/// "6:08 PM", or 18:08 when the phone is set that way. Always with the
/// digits the rest of the app has, in Bangla too.
String clockText(BuildContext context, DateTime time) =>
    const DefaultMaterialLocalizations().formatTimeOfDay(
      TimeOfDay.fromDateTime(debugClock ?? time),
      alwaysUse24HourFormat: MediaQuery.alwaysUse24HourFormatOf(context),
    );

/// A button that ends or destroys something. Solid only for Stop.
class DangerButton extends StatelessWidget {
  const DangerButton({
    super.key,
    required this.label,
    required this.onPressed,
    this.icon,
    this.solid = false,
  });

  final String label;
  final VoidCallback? onPressed;
  final IconData? icon;
  final bool solid;

  @override
  Widget build(BuildContext context) {
    final c = context.look;
    final style = OutlinedButton.styleFrom(
      foregroundColor: solid ? Colors.white : c.dangerText,
      backgroundColor: solid ? c.danger : Colors.transparent,
      side: solid ? BorderSide.none : BorderSide(color: c.dangerText),
    );
    return icon == null
        ? OutlinedButton(style: style, onPressed: onPressed, child: Text(label))
        : OutlinedButton.icon(
            style: style,
            onPressed: onPressed,
            icon: Icon(icon, size: 20),
            label: Text(label),
          );
  }
}

/// Ask before something that cannot be taken back. True only when the
/// person pressed the button that names the action.
Future<bool> askFirst(
  BuildContext context, {
  required String title,
  String? body,
  required String yes,
  required String no,
  bool risky = true,
}) async =>
    await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(title),
        content: body == null ? null : Text(body),
        actions: [
          if (risky)
            DangerButton(
              label: yes,
              onPressed: () => Navigator.of(context).pop(true),
            )
          else
            OutlinedButton(
              onPressed: () => Navigator.of(context).pop(true),
              child: Text(yes),
            ),
          FilledButton(
            onPressed: () => Navigator.of(context).pop(false),
            child: Text(no),
          ),
        ],
      ),
    ) ??
    false;

/// Ask for a line or two of text. Null = closed without an answer.
class TextDialog extends StatefulWidget {
  const TextDialog({
    super.key,
    required this.title,
    this.body,
    required this.hint,
    required this.send,
    required this.cancel,
    this.initial = '',
  });

  final String title;
  final String? body;
  final String hint;
  final String send;
  final String cancel;
  final String initial;

  @override
  State<TextDialog> createState() => _TextDialogState();
}

class _TextDialogState extends State<TextDialog> {
  late final _text = TextEditingController(text: widget.initial);

  @override
  void dispose() {
    _text.dispose();
    super.dispose();
  }

  void _send() {
    final text = _text.text.trim();
    if (text.isNotEmpty) Navigator.of(context).pop(text);
  }

  @override
  Widget build(BuildContext context) => AlertDialog(
    title: Text(widget.title),
    content: Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (widget.body != null) ...[
          Text(widget.body!),
          const SizedBox(height: Gap.l),
        ],
        TextField(
          controller: _text,
          autofocus: true,
          minLines: 1,
          maxLines: 3,
          textInputAction: TextInputAction.send,
          onSubmitted: (_) => _send(),
          onChanged: (_) => setState(() {}),
          decoration: InputDecoration(hintText: widget.hint),
        ),
      ],
    ),
    actions: [
      TextButton(
        onPressed: () => Navigator.of(context).pop(),
        child: Text(widget.cancel),
      ),
      FilledButton(
        onPressed: _text.text.trim().isEmpty ? null : _send,
        child: Text(widget.send),
      ),
    ],
  );
}
