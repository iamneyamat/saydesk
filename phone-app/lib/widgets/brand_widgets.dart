/// Shared SayDesk brand components: mascot, flat cards, flat
/// buttons, plain navy backdrop.
///
/// Design rule (same as desktop): the mascot artwork is the one
/// gradient on any screen. Violet is the thing to press and what is
/// chosen; teal = listening, green = connected, red = stop, amber =
/// attention.
library;

import 'package:flutter/material.dart';

import '../theme/app_theme.dart';

/// The SayDesk mascot: transparent cutout, shown as-is.
/// No tile, no halo, wings fully inside the frame.
class Mascot extends StatelessWidget {
  const Mascot({super.key, this.size = 64, this.glow = false});

  final double size;

  /// Kept for call-site compatibility; halos are gone by design.
  final bool glow;

  @override
  Widget build(BuildContext context) {
    return Image.asset(
      'assets/logo.png',
      width: size * 1.16,
      height: size,
      fit: BoxFit.contain,
      semanticLabel: 'SayDesk mascot',
      errorBuilder: (context, error, stackTrace) => _MascotFallback(size: size),
    );
  }
}

class _MascotFallback extends StatelessWidget {
  const _MascotFallback({required this.size});

  final double size;

  @override
  Widget build(BuildContext context) {
    return Container(
      width: size,
      height: size,
      decoration: const BoxDecoration(
        shape: BoxShape.circle,
        color: SayDeskColors.violet,
      ),
      child: Icon(
        Icons.chat_bubble_outline,
        size: size * 0.52,
        color: Colors.white,
      ),
    );
  }
}

/// "SayDesk" wordmark: solid white, one size in the app bar.
class SayDeskWordmark extends StatelessWidget {
  const SayDeskWordmark({super.key, this.fontSize = 20});

  final double fontSize;

  @override
  Widget build(BuildContext context) {
    return Text(
      'SayDesk',
      style: TextStyle(
        color: SayDeskColors.textPrimary,
        fontSize: fontSize,
        fontWeight: FontWeight.w700,
        letterSpacing: -0.3,
        height: 1.1,
      ),
    );
  }
}

/// Flat navy backdrop. No ambient glows.
class AmbientBackground extends StatelessWidget {
  const AmbientBackground({super.key, required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    return ColoredBox(color: SayDeskColors.navy, child: child);
  }
}

/// Flat card: solid surface, hairline border, no blur, no shadow.
/// (Name kept from the glass era so call sites stay put.)
class GlassCard extends StatelessWidget {
  const GlassCard({
    super.key,
    required this.child,
    this.padding = const EdgeInsets.all(SayDeskSpacing.md),
    this.radius = SayDeskRadius.card,
    this.accentBorder = false,
  });

  final Widget child;
  final EdgeInsetsGeometry padding;
  final double radius;

  /// Kept for call-site compatibility; borders are hairlines now.
  final bool accentBorder;

  @override
  Widget build(BuildContext context) {
    // Material (not a decorated box) so ListTile ink splashes
    // inside the card stay visible.
    return Material(
      color: SayDeskColors.navySurface,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(radius),
        side: const BorderSide(color: SayDeskColors.border),
      ),
      clipBehavior: Clip.antiAlias,
      child: Padding(
        padding: padding,
        child: DefaultTextStyle.merge(
          style: const TextStyle(color: SayDeskColors.textPrimary),
          child: IconTheme.merge(
            data: const IconThemeData(color: SayDeskColors.textPrimary),
            child: child,
          ),
        ),
      ),
    );
  }
}

/// Primary action: flat violet with a white label. Passing
/// [SayDeskGradients.danger] makes it the flat red Stop; [quiet]
/// renders the idle Stop as a red outline instead of solid red.
/// (Name kept from the gradient era so call sites stay put.)
class GradientButton extends StatelessWidget {
  const GradientButton({
    super.key,
    required this.onPressed,
    required this.label,
    this.icon,
    this.gradient = SayDeskGradients.primary,
    this.glowColor = SayDeskColors.violet,
    this.busy = false,
    this.expand = true,
    this.quiet = false,
  });

  final VoidCallback? onPressed;
  final String label;
  final IconData? icon;
  final Gradient gradient;

  /// Kept for call-site compatibility; glow shadows are gone.
  final Color glowColor;
  final bool busy;
  final bool expand;

  /// Idle Stop: red outline, not solid red.
  final bool quiet;

  bool get _danger => gradient == SayDeskGradients.danger;

  @override
  Widget build(BuildContext context) {
    final enabled = onPressed != null && !busy;
    final radius = BorderRadius.circular(SayDeskRadius.control);
    final Color background;
    final Color foreground;
    Border? border;
    if (!enabled) {
      background = SayDeskColors.navyRaised;
      foreground = SayDeskColors.textSecondary;
    } else if (_danger && quiet) {
      background = Colors.transparent;
      foreground = const Color(0xFFFCA5A5);
      border = Border.all(color: SayDeskColors.danger.withValues(alpha: 0.55));
    } else if (_danger) {
      background = SayDeskColors.dangerDeep;
      foreground = Colors.white;
    } else {
      background = SayDeskColors.action;
      foreground = Colors.white;
    }
    final button = Material(
      color: Colors.transparent,
      child: Ink(
        decoration: BoxDecoration(
          color: background,
          borderRadius: radius,
          border: border,
        ),
        child: InkWell(
          onTap: enabled ? onPressed : null,
          borderRadius: radius,
          child: AnimatedContainer(
            duration: const Duration(milliseconds: 180),
            curve: Curves.easeOut,
            constraints: const BoxConstraints(minHeight: 52),
            padding: const EdgeInsets.symmetric(
              horizontal: SayDeskSpacing.lg,
              vertical: SayDeskSpacing.md,
            ),
            alignment: Alignment.center,
            child: Row(
              mainAxisSize: expand ? MainAxisSize.max : MainAxisSize.min,
              mainAxisAlignment: MainAxisAlignment.center,
              children: [
                if (busy) ...[
                  SizedBox(
                    width: 20,
                    height: 20,
                    child: CircularProgressIndicator(
                      strokeWidth: 2.4,
                      color: foreground,
                    ),
                  ),
                  const SizedBox(width: 12),
                ] else if (icon != null) ...[
                  Icon(icon, size: 20, color: foreground),
                  const SizedBox(width: 8),
                ],
                Flexible(
                  child: Text(
                    label,
                    textAlign: TextAlign.center,
                    style: TextStyle(
                      color: foreground,
                      fontSize: 16,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
    return Semantics(
      button: true,
      enabled: enabled,
      label: label,
      child: expand ? SizedBox(width: double.infinity, child: button) : button,
    );
  }
}

/// Plain icon in a flat ghost tile. No gradient, no glow, and the
/// colour carries no meaning — quick actions all look the same.
class IconChip extends StatelessWidget {
  const IconChip({
    super.key,
    required this.icon,
    this.gradient = SayDeskGradients.primary,
    this.size = 44,
    this.iconSize = 22,
    this.color,
  });

  final IconData icon;
  final Color? color;

  /// Kept for call-site compatibility; tiles are flat now.
  final Gradient gradient;
  final double size;
  final double iconSize;

  @override
  Widget build(BuildContext context) {
    return Container(
      width: size,
      height: size,
      decoration: BoxDecoration(
        color: SayDeskColors.navyRaised,
        borderRadius: BorderRadius.circular(SayDeskRadius.control),
      ),
      child: Icon(
        icon,
        size: iconSize,
        color: color ?? SayDeskColors.textPrimary,
      ),
    );
  }
}

/// Section heading: type does the work, no decorative tick.
class SectionTitle extends StatelessWidget {
  const SectionTitle(this.text, {super.key, this.trailing});

  final String text;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) {
    return Row(
      children: [
        Expanded(
          child: Text(
            text,
            style: const TextStyle(
              color: SayDeskColors.textPrimary,
              fontSize: 16,
              fontWeight: FontWeight.w600,
            ),
          ),
        ),
        ?trailing,
      ],
    );
  }
}

/// Empty state: small mascot, one specific line, one action.
class EmptyState extends StatelessWidget {
  const EmptyState({
    super.key,
    required this.title,
    this.body,
    this.action,
    this.mascotSize = 48,
  });

  final String title;
  final String? body;
  final Widget? action;
  final double mascotSize;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.symmetric(
        horizontal: SayDeskSpacing.md,
        vertical: SayDeskSpacing.md,
      ),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          Mascot(size: mascotSize),
          const SizedBox(height: SayDeskSpacing.md),
          Text(
            title,
            textAlign: TextAlign.center,
            style: const TextStyle(
              color: SayDeskColors.textPrimary,
              fontSize: 16,
              fontWeight: FontWeight.w600,
              height: 1.35,
            ),
          ),
          if (body != null) ...[
            const SizedBox(height: SayDeskSpacing.sm),
            Text(
              body!,
              textAlign: TextAlign.center,
              style: const TextStyle(
                color: SayDeskColors.textSecondary,
                fontSize: 14,
                height: 1.45,
              ),
            ),
          ],
          if (action != null) ...[
            const SizedBox(height: SayDeskSpacing.md),
            action!,
          ],
        ],
      ),
    );
  }
}

/// Status dot, plain. The word next to it carries the meaning.
class StatusDot extends StatelessWidget {
  const StatusDot({super.key, required this.color, this.size = 10});

  final Color color;
  final double size;

  @override
  Widget build(BuildContext context) {
    return Container(
      width: size,
      height: size,
      decoration: BoxDecoration(shape: BoxShape.circle, color: color),
    );
  }
}
