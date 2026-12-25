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
import 'dart:typed_data';

import 'package:flutter/material.dart';

import '../state/app_controller.dart';
import '../theme/app_theme.dart';

class LivePicture extends StatefulWidget {
  const LivePicture({
    super.key,
    required this.controller,
    required this.frame,
    required this.onSent,
    this.dragMode = false,
    this.showButtons = true,
  });

  final AppController controller;
  final Uint8List frame;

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

  /// The "show me where" marker on the picture: a ring at the
  /// exact spot plus its label. Position follows the same
  /// contain-rect + zoom transform the tap handling uses, so it
  /// stays on the right place while zooming or panning.
  Widget _annotationMarker(Size box) {
    final controller = widget.controller;
    final annotation = controller.annotation!;
    final rect = _imageRect(box, controller.frameWidth, controller.frameHeight);
    if (rect == null) return const SizedBox.shrink();
    final scene = Offset(
      rect.left + annotation.x * rect.width,
      rect.top + annotation.y * rect.height,
    );
    final point = MatrixUtils.transformPoint(_matrix, scene);
    const ring = 54.0;
    final label = annotation.label;
    final labelAbove = point.dy > 90;
    return Positioned(
      left: (point.dx - ring / 2).clamp(0.0, box.width - ring),
      top: (point.dy - ring / 2).clamp(0.0, box.height - ring),
      child: IgnorePointer(
        child: Semantics(
          label: label.isEmpty ? 'Marked place' : 'Marked: $label',
          child: SizedBox(
            width: ring,
            height: ring,
            child: Stack(
              clipBehavior: Clip.none,
              children: [
                Container(
                  width: ring,
                  height: ring,
                  decoration: BoxDecoration(
                    shape: BoxShape.circle,
                    border: Border.all(color: SayDeskColors.cyan, width: 3),
                    boxShadow: [
                      BoxShadow(
                        color: SayDeskColors.cyan.withValues(alpha: 0.55),
                        blurRadius: 14,
                      ),
                    ],
                  ),
                ),
                Center(
                  child: Container(
                    width: 10,
                    height: 10,
                    decoration: const BoxDecoration(
                      shape: BoxShape.circle,
                      color: SayDeskColors.cyan,
                    ),
                  ),
                ),
                if (label.isNotEmpty)
                  Positioned(
                    left: -70,
                    right: -70,
                    top: labelAbove ? null : ring + 6,
                    bottom: labelAbove ? ring + 6 : null,
                    child: Center(
                      child: Container(
                        padding: const EdgeInsets.symmetric(
                          horizontal: 10,
                          vertical: 5,
                        ),
                        decoration: BoxDecoration(
                          color: SayDeskColors.navySurface.withValues(
                            alpha: 0.92,
                          ),
                          borderRadius: BorderRadius.circular(
                            SayDeskRadius.pill,
                          ),
                          border: Border.all(color: SayDeskColors.cyan),
                        ),
                        child: Text(
                          label,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(
                            color: Colors.white,
                            fontSize: 13,
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                      ),
                    ),
                  ),
              ],
            ),
          ),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final controller = widget.controller;
    final frame = widget.frame;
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
              child: Transform(
                transform: _matrix,
                child: Image.memory(
                  frame,
                  fit: BoxFit.contain,
                  gaplessPlayback: true,
                ),
              ),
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
                      border: Border.all(color: SayDeskColors.cyan, width: 3),
                      boxShadow: [
                        BoxShadow(
                          color: SayDeskColors.cyan.withValues(alpha: 0.5),
                          blurRadius: 12,
                        ),
                      ],
                    ),
                  ),
                ),
              ),
            if (_dragFrom != null && _dragTo != null)
              IgnorePointer(
                child: CustomPaint(painter: _DragLine(_dragFrom!, _dragTo!)),
              ),
            if (controller.annotation != null) _annotationMarker(box),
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
                          tooltip: 'Scroll up',
                          onPressed: () {
                            if (!controller.sendScroll(3)) {
                              widget.onSent(false);
                            }
                          },
                        ),
                        const SizedBox(height: 8),
                        _overlayButton(
                          icon: Icons.keyboard_arrow_down,
                          tooltip: 'Scroll down',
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
                          tooltip: 'Reset zoom',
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

  Widget _overlayButton({
    required IconData icon,
    required String tooltip,
    required VoidCallback onPressed,
  }) {
    return Container(
      decoration: BoxDecoration(
        shape: BoxShape.circle,
        color: SayDeskColors.navySurface.withValues(alpha: 0.85),
        border: Border.all(color: SayDeskColors.border),
        boxShadow: [
          BoxShadow(
            color: Colors.black.withValues(alpha: 0.35),
            blurRadius: 10,
            offset: const Offset(0, 4),
          ),
        ],
      ),
      child: IconButton(
        icon: Icon(icon, color: SayDeskColors.cyan),
        tooltip: tooltip,
        onPressed: onPressed,
      ),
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
      ..color = SayDeskColors.cyan
      ..strokeWidth = 3;
    canvas
      ..drawLine(from, to, paint)
      ..drawCircle(from, 6, paint)
      ..drawCircle(to, 10, paint);
  }

  @override
  bool shouldRepaint(_DragLine old) => old.from != from || old.to != to;
}
