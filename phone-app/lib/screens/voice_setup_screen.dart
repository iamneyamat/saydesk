/// The floating button: show it, let it listen by itself, and what
/// Android must allow for that. Read again whenever the app comes back,
/// because Android opens its own Settings for one of them.
library;

import 'package:flutter/material.dart';

import '../state/app_controller.dart';
import '../theme/app_theme.dart';
import '../widgets/brand_widgets.dart';

class VoiceSetupScreen extends StatefulWidget {
  const VoiceSetupScreen({super.key, required this.controller});

  final AppController controller;

  @override
  State<VoiceSetupScreen> createState() => _VoiceSetupScreenState();
}

class _VoiceSetupScreenState extends State<VoiceSetupScreen>
    with WidgetsBindingObserver {
  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    widget.controller.refreshOverlay();
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    super.dispose();
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state == AppLifecycleState.resumed) widget.controller.refreshOverlay();
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.controller,
    builder: (context, _) {
      final controller = widget.controller;
      final s = controller.strings;
      final c = context.look;
      final type = Theme.of(context).textTheme;
      final state = controller.overlayState;
      final canListen = state.micPermission && state.canDrawOverlays;
      final error = state.errorText ?? '';
      return Scaffold(
        appBar: AppBar(title: Text(s.bubbleTitle)),
        body: !state.supported
            ? Padding(
                padding: const EdgeInsets.all(Gap.edge),
                child: Text(s.bubbleAndroidOnly),
              )
            : ListView(
                padding: const EdgeInsets.fromLTRB(
                  Gap.edge,
                  Gap.xs,
                  Gap.edge,
                  Gap.xxl,
                ),
                children: [
                  Text(
                    s.bubbleIntro,
                    style: type.bodyMedium!.copyWith(color: c.dim),
                  ),
                  const SizedBox(height: Gap.l),
                  // Off must always work, even when a permission was
                  // taken away meanwhile.
                  SwitchListTile(
                    title: Text(s.bubbleShow),
                    subtitle: state.canDrawOverlays
                        ? null
                        : Text(s.bubbleNeedsOverlay),
                    value: state.bubbleVisible,
                    onChanged: state.canDrawOverlays || state.bubbleVisible
                        ? (on) => on
                              ? controller.showBubble()
                              : controller.hideBubble()
                        : null,
                  ),
                  const Divider(),
                  SwitchListTile(
                    title: Text(s.alwaysTitle),
                    subtitle: Text(canListen ? s.alwaysDesc : s.alwaysNeeds),
                    value: state.alwaysListening,
                    onChanged: canListen || state.alwaysListening
                        ? controller.setAlwaysListening
                        : null,
                  ),
                  const Divider(),
                  SwitchListTile(
                    title: Text(s.notchTitle),
                    subtitle: Text(s.notchDesc),
                    value: state.notchAvoid,
                    onChanged: controller.setNotchAvoid,
                  ),
                  if (error.isNotEmpty)
                    Padding(
                      padding: const EdgeInsets.only(top: Gap.m),
                      child: Text(
                        error,
                        style: type.bodyMedium!.copyWith(color: c.dangerText),
                      ),
                    ),
                  SectionTitle(s.permissionsTitle),
                  _Permission(
                    title: s.overlayPermission,
                    why: s.overlayWhy,
                    allowed: state.canDrawOverlays,
                    onAllow: controller.openOverlaySettings,
                    controller: controller,
                  ),
                  const Divider(),
                  _Permission(
                    title: s.micPermission,
                    why: s.micWhy,
                    allowed: state.micPermission,
                    onAllow: controller.requestMicPermission,
                    hasPopup: true,
                    controller: controller,
                  ),
                  const Divider(),
                  _Permission(
                    title: s.notificationPermission,
                    why: s.notificationWhy,
                    allowed: state.notificationPermission,
                    onAllow: controller.requestNotificationPermission,
                    hasPopup: true,
                    controller: controller,
                  ),
                  SectionTitle(s.privacyTitle),
                  Text(
                    s.privacyBody,
                    style: type.bodyMedium!.copyWith(color: c.dim),
                  ),
                ],
              ),
      );
    },
  );
}

class _Permission extends StatelessWidget {
  const _Permission({
    required this.title,
    required this.why,
    required this.allowed,
    required this.onAllow,
    required this.controller,
    this.hasPopup = false,
  });

  final String title;
  final String why;
  final bool allowed;
  final Future<Object?> Function() onAllow;
  final AppController controller;

  /// Android stops showing its pop-up after two refusals; then only
  /// the phone's own settings help.
  final bool hasPopup;

  @override
  Widget build(BuildContext context) {
    final s = controller.strings;
    final c = context.look;
    final type = Theme.of(context).textTheme;
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: Gap.m),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Expanded(child: Text(title, style: type.bodyMedium)),
              if (allowed) ...[
                Icon(Icons.check, size: 18, color: c.success),
                const SizedBox(width: Gap.xs),
                Text(
                  s.allowed,
                  style: type.bodySmall!.copyWith(color: c.success),
                ),
              ],
            ],
          ),
          Text(why, style: type.bodySmall),
          if (!allowed) ...[
            const SizedBox(height: Gap.s),
            Wrap(
              spacing: Gap.s,
              children: [
                OutlinedButton(onPressed: onAllow, child: Text(s.allowIt)),
                if (hasPopup)
                  TextButton(
                    onPressed: controller.openAppSettings,
                    child: Text(s.openPhoneSettings),
                  ),
              ],
            ),
            if (hasPopup) ...[
              const SizedBox(height: Gap.s),
              Text(s.noPopup, style: type.bodySmall),
            ],
          ],
        ],
      ),
    );
  }
}
