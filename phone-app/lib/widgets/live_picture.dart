/// The PC's screen on the phone: tap, right click, double click, zoom,
/// scroll and drag. Used by the Live tab and by the full screen view.
///
/// Tap-এর জায়গাটা PC screen-এর 0..1 অংশে বদলে পাঠানো হয়, যাতে PC-র
/// screen যত বড়ই হোক click ঠিক জায়গায় পড়ে। ছবি zoom করা থাকলেও
/// tap-এর হিসাব zoom-এর উল্টো transform দিয়ে করা হয়, তাই click
/// ঠিক জায়গাতেই পড়ে।
///
/// Gesture-এর নিয়ম:
///   tap            = PC-তে click
///   চেপে ধরা       = right click
///   দুইবার tap     = double click; ছবি zoom করা থাকলে আগের মাপে ফেরা
///   দুই আঙুল       = zoom আর pan (zoom করা অবস্থায় এক আঙুলেও pan)
///   এক আঙুল টানা   = PC-তে scroll (zoom করা না থাকলে); [LivePicture.dragMode]
///                    চালু থাকলে PC-তে mouse চেপে টানা
library;

import 'dart:math' as math;

import 'package:flutter/material.dart';

import '../protocol.dart' show DrawMark;
import '../state/app_controller.dart';

/// Bright enough on every screen; the dark edge does the rest.
const _markColour = Color(0xFF35C2BA);

class LivePicture extends StatefulWidget {
  const LivePicture({
    super.key,
    required this.controller,
    required this.onSent,
    this.dragMode = false,
    this.showButtons = true,
  });

  final AppController controller;

  /// Told after every touch whether it went out to the PC.
  final ValueChanged<bool> onSent;

  /// One finger drags on the PC instead of scrolling.
  final bool dragMode;

  /// Scroll buttons on the picture.
  final bool showButtons;

  @override
  State<LivePicture> createState() => _LivePictureState();
}

class _LivePictureState extends State<LivePicture> {
  Offset? _dragFrom;
  Offset? _dragTo;

  /// শেষ tap-এর জায়গা (screen-এর হিসেবে), ছোট্ট একটা দাগ দেখানোর জন্য।
  Offset? _tapMark;

  /// ছবির zoom/pan অবস্থা। Identity মানে আগের মাপ।
  Matrix4 _matrix = Matrix4.identity();
  double _scale = 1;

  // চলমান scale gesture-এর আগের update-এর হিসাব। প্রতিটা update-এ
  // ছোট্ট বদলটুকু আগের matrix-এর উপর বসানো হয়, তাই আঙুলের সংখ্যা
  // বদলালেও ছবি লাফ দেয় না।
  Offset _prevFocal = Offset.zero;
  double _prevGestureScale = 1;
  int _prevPointers = 0;

  /// Scroll-এর জন্য জমানো আঙুলের নড়াচড়া (pixel)।
  double _scrollAccum = 0;
  Offset? _scrollOrigin;

  Offset? _doubleTapPos;

  bool get _zoomed => _scale > 1.01;

  /// Screen-এর একটা জায়গা PC screen-এর 0..1 অংশে বদলানো।
  /// Zoom করা থাকলে আগে উল্টো transform দিয়ে ছবির আসল জায়গা
  /// বের করা হয়। ছবির বাইরে (কালো অংশে) হলে null।
  Offset? _toScreenFraction(Offset local, Size box) {
    final controller = widget.controller;
    final rect = _imageRect(box, controller.frameWidth, controller.frameHeight);
    if (rect == null) return null;
    final scene = MatrixUtils.transformPoint(Matrix4.inverted(_matrix), local);
    if (!rect.contains(scene)) return null;
    return Offset(
      (scene.dx - rect.left) / rect.width,
      (scene.dy - rect.top) / rect.height,
    );
  }

  /// BoxFit.contain-এ ছবিটা আসলে যতটুকু জায়গা নেয়।
  Rect? _imageRect(Size box, int frameWidth, int frameHeight) {
    if (frameWidth <= 0 || frameHeight <= 0) return null;
    final scale = math.min(box.width / frameWidth, box.height / frameHeight);
    final width = frameWidth * scale;
    final height = frameHeight * scale;
    return Rect.fromLTWH(
      (box.width - width) / 2,
      (box.height - height) / 2,
      width,
      height,
    );
  }

  void _markTap(Offset local) {
    setState(() => _tapMark = local);
    Future<void>.delayed(const Duration(milliseconds: 600), () {
      if (mounted) setState(() => _tapMark = null);
    });
  }

  void _handleTap(Offset local, Size box, {required bool rightButton}) {
    final fraction = _toScreenFraction(local, box);
    if (fraction == null) return;
    final sent = widget.controller.sendClick(
      fraction.dx,
      fraction.dy,
      rightButton: rightButton,
    );
    if (sent) _markTap(local);
    widget.onSent(sent);
  }

  void _handleDoubleTap(Size box) {
    final local = _doubleTapPos;
    if (local == null) return;
    if (_zoomed) {
      // Zoom করা থাকলে দুইবার tap মানে আগের মাপে ফেরা, click নয়।
      setState(() {
        _matrix = Matrix4.identity();
        _scale = 1;
      });
      return;
    }
    final fraction = _toScreenFraction(local, box);
    if (fraction == null) return;
    final sent = widget.controller.sendClick(
      fraction.dx,
      fraction.dy,
      doubleClick: true,
    );
    if (sent) _markTap(local);
    widget.onSent(sent);
  }

  // ---- zoom / pan / scroll gesture ----

  void _onScaleStart(ScaleStartDetails details) {
    _prevFocal = details.localFocalPoint;
    _prevGestureScale = 1;
    _prevPointers = details.pointerCount;
    _scrollAccum = 0;
    _scrollOrigin = details.localFocalPoint;
    _dragFrom = _dragTo = null;
    if (widget.dragMode && details.pointerCount == 1) {
      _dragFrom = details.localFocalPoint;
    }
  }

  void _onScaleEnd(ScaleEndDetails details, Size box) {
    final (from, to) = (_dragFrom, _dragTo);
    if (from == null && to == null) return;
    setState(() => _dragFrom = _dragTo = null);
    if (from == null || to == null) return;
    final start = _toScreenFraction(from, box);
    final end = _toScreenFraction(to, box);
    if (start == null || end == null) return;
    widget.onSent(widget.controller.sendDrag(start, end));
  }

  void _onScaleUpdate(ScaleUpdateDetails details, Size box) {
    // আঙুলের সংখ্যা বদলালে (একটা থেকে দুইটা বা উল্টো) এই update-টা
    // শুধু হিসাবের ভিত্তি ঠিক করে, ছবি নড়ে না।
    if (details.pointerCount != _prevPointers) {
      // A pinch can finish before the next scale update.
      if (_dragFrom != null) setState(() => _dragFrom = _dragTo = null);
      _prevFocal = details.localFocalPoint;
      _prevGestureScale = details.scale;
      _prevPointers = details.pointerCount;
      _scrollAccum = 0;
      _scrollOrigin = null;
      return;
    }

    if (details.pointerCount >= 2) {
      // A second finger means zoom after all.
      _dragFrom = _dragTo = null;
      // দুই আঙুল: আঙুলের মাঝখানটা ধরে zoom, সঙ্গে pan।
      final ratio = _prevGestureScale == 0
          ? 1.0
          : details.scale / _prevGestureScale;
      final newScale = (_scale * ratio).clamp(1.0, 6.0);
      final effectiveRatio = newScale / _scale;
      final matrix = Matrix4.identity()
        ..translateByDouble(
          details.localFocalPoint.dx,
          details.localFocalPoint.dy,
          0,
          1,
        )
        ..scaleByDouble(effectiveRatio, effectiveRatio, 1, 1)
        ..translateByDouble(-_prevFocal.dx, -_prevFocal.dy, 0, 1)
        ..multiply(_matrix);
      setState(() {
        _scale = newScale;
        _matrix = _clampPan(matrix, box, newScale);
      });
    } else if (widget.dragMode) {
      if (_dragFrom != null) {
        setState(() => _dragTo = details.localFocalPoint);
      }
    } else if (_zoomed) {
      // Zoom করা অবস্থায় এক আঙুলে pan।
      final delta = details.localFocalPoint - _prevFocal;
      final matrix = Matrix4.translationValues(delta.dx, delta.dy, 0)
        ..multiply(_matrix);
      setState(() => _matrix = _clampPan(matrix, box, _scale));
    } else {
      // Zoom করা নেই: উপর-নিচে টানলে PC-তে scroll। আঙুল উপরে
      // টানলে page নিচে নামে (phone-এর মতোই)।
      _scrollAccum += details.focalPointDelta.dy;
      const pixelsPerNotch = 56.0;
      while (_scrollAccum.abs() >= pixelsPerNotch) {
        final direction = _scrollAccum > 0 ? 1 : -1;
        _scrollAccum -= direction * pixelsPerNotch;
        final origin = _scrollOrigin;
        if (origin == null) break;
        final fraction = _toScreenFraction(origin, box);
        if (fraction == null) continue;
        if (!widget.controller.sendScroll(
          direction * 2,
          x: fraction.dx,
          y: fraction.dy,
        )) {
          widget.onSent(false);
          break;
        }
      }
    }

    _prevFocal = details.localFocalPoint;
    _prevGestureScale = details.scale;
  }

  /// Zoom করা ছবি যেন screen থেকে পুরোপুরি সরে না যায়।
  Matrix4 _clampPan(Matrix4 matrix, Size box, double scale) {
    if (scale <= 1.01) return Matrix4.identity();
    const margin = 48.0;
    final storage = matrix.storage;
    storage[12] = storage[12].clamp(
      box.width - box.width * scale - margin,
      margin,
    );
    storage[13] = storage[13].clamp(
      box.height - box.height * scale - margin,
      margin,
    );
    return matrix;
  }

  void _resetZoom() {
    setState(() {
      _matrix = Matrix4.identity();
      _scale = 1;
    });
  }

  /// Everything SayDesk marked, over the picture. It follows the zoom
  /// the same way a tap does, so it stays on its place.
  List<Widget> _marks(Size box) {
    final controller = widget.controller;
    final rect = _imageRect(box, controller.frameWidth, controller.frameHeight);
    if (rect == null) return const [];
    final one = controller.annotation;
    final marks = [
      ...controller.drawing,
      if (one != null)
        DrawMark(
          shape: 'spot',
          box: Rect.fromLTWH(one.x, one.y, 0, 0),
          text: one.label,
        ),
    ];
    if (marks.isEmpty) return const [];
    final s = controller.strings;
    return [
      IgnorePointer(
        child: Semantics(
          label: [for (final m in marks) s.marked(m.text)].join(', '),
          child: CustomPaint(
            painter: _MarksPainter(
              marks,
              rect,
              _matrix,
              DefaultTextStyle.of(context).style,
            ),
          ),
        ),
      ),
    ];
  }

  @override
  Widget build(BuildContext context) {
    final controller = widget.controller;
    return LayoutBuilder(
      builder: (context, constraints) {
        final box = Size(constraints.maxWidth, constraints.maxHeight);
        return Stack(
          fit: StackFit.expand,
          children: [
            GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTapUp: (details) =>
                  _handleTap(details.localPosition, box, rightButton: false),
              onLongPressStart: (details) =>
                  _handleTap(details.localPosition, box, rightButton: true),
              onDoubleTapDown: (details) =>
                  _doubleTapPos = details.localPosition,
              onDoubleTap: () => _handleDoubleTap(box),
              onScaleStart: _onScaleStart,
              onScaleUpdate: (details) => _onScaleUpdate(details, box),
              onScaleEnd: (details) => _onScaleEnd(details, box),
              child: Transform(transform: _matrix, child: _screen(controller)),
            ),
            if (_tapMark != null)
              Positioned(
                left: _tapMark!.dx - 18,
                top: _tapMark!.dy - 18,
                child: IgnorePointer(
                  child: Container(
                    width: 36,
                    height: 36,
                    decoration: BoxDecoration(
                      shape: BoxShape.circle,
                      border: Border.all(color: _markColour, width: 3),
                    ),
                  ),
                ),
              ),
            if (_dragFrom != null && _dragTo != null)
              IgnorePointer(
                child: CustomPaint(painter: _DragLine(_dragFrom!, _dragTo!)),
              ),
            ..._marks(box),
            if (widget.showButtons || _zoomed)
              Positioned(
                right: 8,
                top: 0,
                bottom: 0,
                child: Center(
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      if (widget.showButtons) ...[
                        _overlayButton(
                          icon: Icons.keyboard_arrow_up,
                          tooltip: controller.strings.scrollUp,
                          onPressed: () {
                            if (!controller.sendScroll(3)) {
                              widget.onSent(false);
                            }
                          },
                        ),
                        const SizedBox(height: 8),
                        _overlayButton(
                          icon: Icons.keyboard_arrow_down,
                          tooltip: controller.strings.scrollDown,
                          onPressed: () {
                            if (!controller.sendScroll(-3)) {
                              widget.onSent(false);
                            }
                          },
                        ),
                      ],
                      if (_zoomed) ...[
                        const SizedBox(height: 8),
                        _overlayButton(
                          icon: Icons.fit_screen_outlined,
                          tooltip: controller.strings.resetZoom,
                          onPressed: _resetZoom,
                        ),
                      ],
                    ],
                  ),
                ),
              ),
          ],
        );
      },
    );
  }

  Widget _screen(AppController controller) {
    final texture = controller.videoTexture;
    if (texture != null) {
      return FittedBox(
        child: SizedBox(
          width: controller.frameWidth.toDouble(),
          height: controller.frameHeight.toDouble(),
          child: Texture(
            textureId: texture,
            filterQuality: FilterQuality.medium,
          ),
        ),
      );
    }
    final picture = controller.frameBytes;
    if (picture != null) {
      return Image.memory(picture, fit: BoxFit.contain, gaplessPlayback: true);
    }
    return Center(
      child: Padding(
        padding: const EdgeInsets.all(24),
        child: Text(
          controller.strings.screenHidden,
          textAlign: TextAlign.center,
          style: const TextStyle(color: Colors.white, fontSize: 16),
        ),
      ),
    );
  }

  Widget _overlayButton({
    required IconData icon,
    required String tooltip,
    required VoidCallback onPressed,
  }) {
    // Over the PC's picture, so it does not follow the phone's theme.
    return IconButton(
      style: IconButton.styleFrom(
        backgroundColor: const Color(0xCC131415),
        foregroundColor: Colors.white,
        minimumSize: const Size(48, 48),
      ),
      icon: Icon(icon),
      tooltip: tooltip,
      onPressed: onPressed,
    );
  }
}

/// Where the mouse will be pressed and let go.
class _DragLine extends CustomPainter {
  const _DragLine(this.from, this.to);

  final Offset from;
  final Offset to;

  @override
  void paint(Canvas canvas, Size size) {
    final paint = Paint()
      ..color = _markColour
      ..strokeWidth = 3;
    canvas
      ..drawLine(from, to, paint)
      ..drawCircle(from, 6, paint)
      ..drawCircle(to, 10, paint);
  }

  @override
  bool shouldRepaint(_DragLine old) => old.from != from || old.to != to;
}

/// Boxes, circles, arrows and words, as SayDesk draws them on the PC.
class _MarksPainter extends CustomPainter {
  _MarksPainter(this.marks, this.picture, Matrix4 zoom, this.letters)
    : zoom = zoom.clone();

  final List<DrawMark> marks;
  final Rect picture;
  final Matrix4 zoom;
  final TextStyle letters;

  Offset _at(Offset part) => MatrixUtils.transformPoint(
    zoom,
    Offset(
      picture.left + part.dx * picture.width,
      picture.top + part.dy * picture.height,
    ),
  );

  static Paint _pen(Color color, double width) => Paint()
    ..color = color
    ..strokeWidth = width
    ..style = PaintingStyle.stroke
    ..strokeCap = StrokeCap.round
    ..strokeJoin = StrokeJoin.round;

  @override
  void paint(Canvas canvas, Size size) {
    for (final mark in marks) {
      if (mark.lines.isNotEmpty) {
        for (final line in mark.lines) {
          if (line.points.length < 2) continue;
          final path = Path()
            ..addPolygon([for (final p in line.points) _at(p)], false);
          canvas
            ..drawPath(path, _pen(const Color(0x99FFFFFF), 4))
            ..drawPath(path, _pen(line.color ?? _markColour, 2));
        }
        continue;
      }
      final box = Rect.fromPoints(
        _at(mark.box.topLeft),
        _at(mark.box.bottomRight),
      );
      final path = Path();
      var words = box;
      switch (mark.shape) {
        case 'spot':
          words = Rect.fromCircle(center: box.topLeft, radius: 22);
          path
            ..addOval(words)
            ..addOval(Rect.fromCircle(center: box.topLeft, radius: 2));
        case 'circle':
          path.addOval(box);
        case 'underline':
          path
            ..moveTo(box.left, box.bottom)
            ..lineTo(box.right, box.bottom);
        case 'arrow':
          final from = _at(mark.from ?? mark.box.topLeft);
          final to = _at(mark.to ?? mark.box.bottomRight);
          final back = (from - to).direction;
          path
            ..moveTo(from.dx, from.dy)
            ..lineTo(to.dx, to.dy)
            ..moveTo(to.dx, to.dy)
            ..relativeLineTo(
              14 * math.cos(back + 0.5),
              14 * math.sin(back + 0.5),
            )
            ..moveTo(to.dx, to.dy)
            ..relativeLineTo(
              14 * math.cos(back - 0.5),
              14 * math.sin(back - 0.5),
            );
          words = Rect.fromCenter(center: from, width: 8, height: 8);
        case 'text':
          break;
        default:
          path.addRRect(RRect.fromRectAndRadius(box, const Radius.circular(4)));
      }
      canvas
        ..drawPath(path, _pen(const Color(0x99000000), 6))
        ..drawPath(path, _pen(_markColour, 3));
      if (mark.text.isNotEmpty) _write(canvas, size, mark.text, words);
    }
  }

  void _write(Canvas canvas, Size size, String text, Rect near) {
    final words = TextPainter(
      text: TextSpan(
        text: text,
        style: letters.copyWith(
          color: Colors.white,
          fontSize: 13,
          fontWeight: FontWeight.w600,
        ),
      ),
      maxLines: 2,
      ellipsis: '…',
      textDirection: TextDirection.ltr,
    )..layout(maxWidth: math.max(40, math.min(220, size.width - 24)));
    final back = Size(words.width + 16, words.height + 8);
    // Above the mark; under it when there is no room.
    final top = near.top - back.height - 6 >= 0
        ? near.top - back.height - 6
        : near.bottom + 6;
    final left = (near.center.dx - back.width / 2)
        .clamp(4.0, math.max(4.0, size.width - back.width - 4))
        .toDouble();
    final place = Offset(left, top);
    canvas.drawRRect(
      RRect.fromRectAndRadius(place & back, const Radius.circular(6)),
      Paint()..color = const Color(0xE6131415),
    );
    words
      ..paint(canvas, place + const Offset(8, 4))
      ..dispose();
  }

  @override
  bool shouldRepaint(_MarksPainter old) =>
      old.marks != marks || old.picture != picture || old.zoom != zoom;
}
