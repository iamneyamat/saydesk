/// Live tab gesture test: tap / double-tap / long-press / scroll drag /
/// pinch zoom, আর zoom করা অবস্থায় tap-এর জায়গা ঠিক থাকে কিনা।
library;

import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:remote_pc_agent/screens/live_tab.dart';
import 'package:remote_pc_agent/state/app_controller.dart';

class _RecordingController extends AppController {
  final List<({double x, double y, bool right, bool double})> clicks = [];
  final List<int> scrolls = [];

  @override
  bool sendClick(
    double x,
    double y, {
    bool rightButton = false,
    bool doubleClick = false,
  }) {
    clicks.add((x: x, y: y, right: rightButton, double: doubleClick));
    return true;
  }

  @override
  bool sendScroll(int amount, {double? x, double? y}) {
    scrolls.add(amount);
    return true;
  }
}

// 1x1 স্বচ্ছ PNG; আসল মাপ debugSetFrame-এ 1920x1080 ধরা হয়।
final _png = base64Decode(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8Xw8AAwMCAO+ip1sAAAAASUVORK5CYII=',
);

Future<_RecordingController> _pumpLive(WidgetTester tester) async {
  final controller = _RecordingController();
  controller.debugSetFrame(_png, 1920, 1080);
  controller.debugMarkConnected();
  await tester.pumpWidget(
    MaterialApp(
      home: Scaffold(body: LiveTab(controller: controller)),
    ),
  );
  await tester.pump();
  return controller;
}

Future<void> _drain(WidgetTester tester) =>
    tester.pump(const Duration(seconds: 2));

void main() {
  testWidgets('tap মাঝখানে click পাঠায়', (tester) async {
    final controller = await _pumpLive(tester);
    final center = tester.getCenter(find.byType(Image));
    await tester.tapAt(center);
    await tester.pump(const Duration(milliseconds: 400));
    expect(controller.clicks, hasLength(1));
    expect(controller.clicks.single.x, closeTo(0.5, 0.02));
    expect(controller.clicks.single.y, closeTo(0.5, 0.02));
    expect(controller.clicks.single.right, isFalse);
    expect(controller.clicks.single.double, isFalse);
    await _drain(tester);
  });

  testWidgets('দুইবার tap double click, single নয়', (tester) async {
    final controller = await _pumpLive(tester);
    final center = tester.getCenter(find.byType(Image));
    await tester.tapAt(center);
    await tester.pump(const Duration(milliseconds: 80));
    await tester.tapAt(center);
    await tester.pump(const Duration(milliseconds: 400));
    expect(controller.clicks, hasLength(1));
    expect(controller.clicks.single.double, isTrue);
    await _drain(tester);
  });

  testWidgets('চেপে ধরা right click', (tester) async {
    final controller = await _pumpLive(tester);
    final center = tester.getCenter(find.byType(Image));
    await tester.longPressAt(center);
    await tester.pump(const Duration(milliseconds: 400));
    expect(controller.clicks, hasLength(1));
    expect(controller.clicks.single.right, isTrue);
    await _drain(tester);
  });

  testWidgets('উপরে টানলে নিচে scroll যায়', (tester) async {
    final controller = await _pumpLive(tester);
    final center = tester.getCenter(find.byType(Image));
    await tester.dragFrom(center, const Offset(0, -220));
    await tester.pump(const Duration(milliseconds: 400));
    expect(controller.scrolls, isNotEmpty);
    expect(controller.scrolls.every((a) => a < 0), isTrue);
    expect(controller.clicks, isEmpty);
    await _drain(tester);
  });

  testWidgets('pinch zoom-এর পরেও tap ঠিক জায়গায় পড়ে', (tester) async {
    final controller = await _pumpLive(tester);
    final center = tester.getCenter(find.byType(Image));
    // মাঝখানের বাঁয়ে একটা জায়গা: আগে tap করে তার fraction জানা।
    final point = center + const Offset(-120, -40);
    await tester.tapAt(point);
    await tester.pump(const Duration(milliseconds: 400));
    expect(controller.clicks, hasLength(1));
    final before = controller.clicks.single;

    // ওই জায়গাটা ঘিরে pinch zoom।
    final g1 = await tester.startGesture(point + const Offset(-30, 0));
    final g2 = await tester.startGesture(point + const Offset(30, 0));
    // আসল pinch-এর মতো দুই আঙুল একসঙ্গে অল্প অল্প করে সরানো।
    for (var i = 0; i < 10; i++) {
      await g1.moveBy(const Offset(-9, 0));
      await g2.moveBy(const Offset(9, 0));
    }
    await tester.pump();
    await g1.up();
    await g2.up();
    await tester.pump(const Duration(milliseconds: 400));
    // Zoom করার সময় কোনো click যাবে না।
    expect(controller.clicks, hasLength(1));

    // Zoom অবস্থায় একই screen জায়গায় tap: PC-র একই জায়গায় পড়বে।
    await tester.tapAt(point);
    await tester.pump(const Duration(milliseconds: 400));
    expect(controller.clicks, hasLength(2));
    expect(controller.clicks.last.x, closeTo(before.x, 0.02));
    expect(controller.clicks.last.y, closeTo(before.y, 0.02));

    // Zoom অবস্থায় দুইবার tap = আগের মাপ, click নয়।
    await tester.tapAt(point);
    await tester.pump(const Duration(milliseconds: 80));
    await tester.tapAt(point);
    await tester.pump(const Duration(milliseconds: 400));
    expect(controller.clicks, hasLength(2));

    // মাপ ফিরে এলে একই জায়গার tap আবার আগের fraction-এই পড়ে।
    await tester.tapAt(point);
    await tester.pump(const Duration(milliseconds: 400));
    expect(controller.clicks, hasLength(3));
    expect(controller.clicks.last.x, closeTo(before.x, 0.02));
    expect(controller.clicks.last.y, closeTo(before.y, 0.02));
    await _drain(tester);
  });
}
