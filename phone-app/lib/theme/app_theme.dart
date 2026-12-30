/// Colours, type and spacing for the whole phone app.
///
/// The same look as SayDesk on the PC (crates/agent-app/src/look.rs):
/// neutral ground, one petrol accent for what to press and what is
/// chosen, and colour otherwise only for a state. Follows the phone's
/// light or dark setting.
library;

import 'package:flutter/material.dart';

@immutable
class Look extends ThemeExtension<Look> {
  const Look({
    required this.bg,
    required this.surface,
    required this.raised,
    required this.line,
    required this.text,
    required this.dim,
    required this.accent,
    required this.accentText,
    required this.accentSoft,
    required this.danger,
    required this.dangerText,
    required this.warning,
    required this.success,
  });

  final Color bg;

  /// Cards, bars, sheets.
  final Color surface;

  /// Fields, quiet buttons, chips.
  final Color raised;
  final Color line;
  final Color text;
  final Color dim;

  /// Behind the main button; white text on it.
  final Color accent;

  /// The accent as words or icons on [bg].
  final Color accentText;

  /// Behind what is chosen.
  final Color accentSoft;
  final Color danger;
  final Color dangerText;
  final Color warning;
  final Color success;

  static const dark = Look(
    bg: Color(0xFF131415),
    surface: Color(0xFF1C1E20),
    raised: Color(0xFF282B2E),
    line: Color(0xFF34383B),
    text: Color(0xFFF1F2F3),
    dim: Color(0xFFA6ACB1),
    accent: Color(0xFF0F7C79),
    accentText: Color(0xFF6CC9C4),
    accentSoft: Color(0xFF17393A),
    danger: Color(0xFFC93A34),
    dangerText: Color(0xFFF2948E),
    warning: Color(0xFFE9B949),
    success: Color(0xFF7DCB92),
  );

  static const light = Look(
    bg: Color(0xFFFAFAFA),
    surface: Color(0xFFFFFFFF),
    raised: Color(0xFFEAEBEC),
    line: Color(0xFFDADDDF),
    text: Color(0xFF17191B),
    dim: Color(0xFF565D62),
    accent: Color(0xFF0F7C79),
    accentText: Color(0xFF0B6967),
    accentSoft: Color(0xFFD6EAE9),
    danger: Color(0xFFC93A34),
    dangerText: Color(0xFFB02A25),
    warning: Color(0xFF8A5A00),
    success: Color(0xFF1C7A3A),
  );

  @override
  Look copyWith() => this;

  @override
  Look lerp(Look? other, double t) => other == null || t < 0.5 ? this : other;
}

extension LookOf on BuildContext {
  /// Falls back to the dark set where no theme was given (tests).
  Look get look => Theme.of(this).extension<Look>() ?? Look.dark;
}

/// Spacing in steps of four.
abstract final class Gap {
  static const xs = 4.0;
  static const s = 8.0;
  static const m = 12.0;
  static const l = 16.0;
  static const xl = 24.0;
  static const xxl = 32.0;

  /// From the edge of the screen.
  static const edge = 20.0;
}

abstract final class Corner {
  static const control = 12.0;
  static const card = 16.0;
}

abstract final class AppTheme {
  static final ThemeData dark = _build(Look.dark, Brightness.dark);
  static final ThemeData light = _build(Look.light, Brightness.light);

  /// With letters of its own, for pictures of the screens in tests.
  @visibleForTesting
  static ThemeData withFont(
    Brightness brightness,
    String family,
    List<String> fallback,
  ) => _build(
    brightness == Brightness.dark ? Look.dark : Look.light,
    brightness,
    family: family,
    fallback: fallback,
  );

  static ThemeData _build(
    Look c,
    Brightness brightness, {
    String? family,
    List<String>? fallback,
  }) {
    final scheme =
        ColorScheme.fromSeed(
          seedColor: c.accent,
          brightness: brightness,
        ).copyWith(
          primary: c.accentText,
          onPrimary: c.bg,
          primaryContainer: c.accentSoft,
          onPrimaryContainer: c.text,
          secondary: c.accentText,
          secondaryContainer: c.accentSoft,
          onSecondaryContainer: c.text,
          error: c.dangerText,
          surface: c.bg,
          onSurface: c.text,
          onSurfaceVariant: c.dim,
          surfaceContainerLowest: c.bg,
          surfaceContainerLow: c.surface,
          surfaceContainer: c.surface,
          surfaceContainerHigh: c.surface,
          surfaceContainerHighest: c.raised,
          outline: c.line,
          outlineVariant: c.line,
        );
    final shape = RoundedRectangleBorder(
      borderRadius: BorderRadius.circular(Corner.control),
    );
    OutlineInputBorder field(Color color, [double width = 1]) =>
        OutlineInputBorder(
          borderRadius: BorderRadius.circular(Corner.control),
          borderSide: BorderSide(color: color, width: width),
        );
    TextStyle type(double size, FontWeight weight, Color color, double line) =>
        TextStyle(
          fontFamily: family,
          fontFamilyFallback: fallback,
          fontSize: size,
          fontWeight: weight,
          color: color,
          height: line,
        );
    // Four sizes: 13, 15, 17 and 24. Bangla letters need the height.
    final text = TextTheme(
      headlineSmall: type(24, FontWeight.w600, c.text, 1.3),
      titleLarge: type(17, FontWeight.w600, c.text, 1.35),
      titleMedium: type(17, FontWeight.w600, c.text, 1.35),
      titleSmall: type(15, FontWeight.w600, c.text, 1.4),
      bodyLarge: type(17, FontWeight.w400, c.text, 1.45),
      bodyMedium: type(15, FontWeight.w400, c.text, 1.45),
      bodySmall: type(13, FontWeight.w400, c.dim, 1.45),
      labelLarge: type(15, FontWeight.w600, c.text, 1.3),
      labelMedium: type(13, FontWeight.w500, c.dim, 1.3),
      labelSmall: type(13, FontWeight.w500, c.dim, 1.3),
    );
    return ThemeData(
      useMaterial3: true,
      brightness: brightness,
      colorScheme: scheme,
      extensions: [c],
      scaffoldBackgroundColor: c.bg,
      textTheme: text,
      splashFactory: InkRipple.splashFactory,
      iconTheme: IconThemeData(color: c.text, size: 24),
      appBarTheme: AppBarThemeData(
        backgroundColor: c.bg,
        foregroundColor: c.text,
        surfaceTintColor: Colors.transparent,
        elevation: 0,
        scrolledUnderElevation: 0,
        centerTitle: false,
        titleTextStyle: text.titleMedium,
      ),
      dialogTheme: DialogThemeData(
        backgroundColor: c.surface,
        surfaceTintColor: Colors.transparent,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(Corner.card),
        ),
        titleTextStyle: text.titleLarge,
        contentTextStyle: text.bodyMedium,
      ),
      bottomSheetTheme: BottomSheetThemeData(
        backgroundColor: c.surface,
        surfaceTintColor: Colors.transparent,
        showDragHandle: true,
        dragHandleColor: c.line,
        shape: const RoundedRectangleBorder(
          borderRadius: BorderRadius.vertical(
            top: Radius.circular(Corner.card),
          ),
        ),
      ),
      inputDecorationTheme: InputDecorationThemeData(
        filled: true,
        fillColor: c.surface,
        contentPadding: const EdgeInsets.symmetric(
          horizontal: Gap.l,
          vertical: 14,
        ),
        labelStyle: TextStyle(color: c.dim),
        hintStyle: TextStyle(color: c.dim),
        helperStyle: text.bodySmall,
        helperMaxLines: 3,
        errorMaxLines: 3,
        errorStyle: text.bodySmall!.copyWith(color: c.dangerText),
        border: field(c.line),
        enabledBorder: field(c.line),
        focusedBorder: field(c.accentText, 2),
        errorBorder: field(c.dangerText),
        focusedErrorBorder: field(c.dangerText, 2),
      ),
      filledButtonTheme: FilledButtonThemeData(
        style: FilledButton.styleFrom(
          backgroundColor: c.accent,
          foregroundColor: Colors.white,
          disabledBackgroundColor: c.raised,
          disabledForegroundColor: c.dim,
          minimumSize: const Size(64, 48),
          padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 12),
          textStyle: text.labelLarge,
          shape: shape,
        ),
      ),
      outlinedButtonTheme: OutlinedButtonThemeData(
        style: OutlinedButton.styleFrom(
          foregroundColor: c.text,
          backgroundColor: c.raised,
          disabledForegroundColor: c.dim,
          minimumSize: const Size(64, 48),
          padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 12),
          textStyle: text.labelLarge,
          side: BorderSide.none,
          shape: shape,
        ),
      ),
      textButtonTheme: TextButtonThemeData(
        style: TextButton.styleFrom(
          foregroundColor: c.accentText,
          minimumSize: const Size(48, 48),
          textStyle: text.labelLarge,
          shape: shape,
        ),
      ),
      chipTheme: ChipThemeData(
        backgroundColor: c.raised,
        side: BorderSide.none,
        disabledColor: c.surface,
        labelStyle: text.labelLarge!.copyWith(fontWeight: FontWeight.w500),
        iconTheme: IconThemeData(color: c.dim, size: 20),
        shape: shape,
        padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 10),
      ),
      segmentedButtonTheme: SegmentedButtonThemeData(
        style: SegmentedButton.styleFrom(
          backgroundColor: c.bg,
          foregroundColor: c.dim,
          selectedBackgroundColor: c.accentSoft,
          selectedForegroundColor: c.text,
          minimumSize: const Size(0, 48),
          side: BorderSide(color: c.line),
          textStyle: text.labelLarge,
          shape: shape,
        ),
      ),
      switchTheme: SwitchThemeData(
        thumbColor: WidgetStateProperty.resolveWith(
          (s) => s.contains(WidgetState.selected) ? Colors.white : c.dim,
        ),
        trackColor: WidgetStateProperty.resolveWith(
          (s) => s.contains(WidgetState.selected) ? c.accent : c.raised,
        ),
        trackOutlineColor: WidgetStateProperty.resolveWith(
          (s) => s.contains(WidgetState.selected) ? c.accent : c.line,
        ),
      ),
      radioTheme: RadioThemeData(
        fillColor: WidgetStateProperty.resolveWith(
          (s) => s.contains(WidgetState.selected) ? c.accentText : c.dim,
        ),
      ),
      navigationBarTheme: NavigationBarThemeData(
        backgroundColor: c.surface,
        surfaceTintColor: Colors.transparent,
        indicatorColor: c.accentSoft,
        elevation: 0,
        height: 64,
        labelTextStyle: WidgetStateProperty.resolveWith(
          (s) => text.labelMedium!.copyWith(
            color: s.contains(WidgetState.selected) ? c.text : c.dim,
          ),
        ),
        iconTheme: WidgetStateProperty.resolveWith(
          (s) => IconThemeData(
            size: 24,
            color: s.contains(WidgetState.selected) ? c.text : c.dim,
          ),
        ),
      ),
      snackBarTheme: SnackBarThemeData(
        behavior: SnackBarBehavior.floating,
        backgroundColor: c.text,
        contentTextStyle: text.bodyMedium!.copyWith(color: c.bg),
        actionTextColor: c.bg,
        shape: shape,
        elevation: 2,
      ),
      dividerTheme: DividerThemeData(color: c.line, thickness: 1, space: 1),
      listTileTheme: ListTileThemeData(
        contentPadding: EdgeInsets.zero,
        iconColor: c.dim,
        titleTextStyle: text.bodyMedium,
        subtitleTextStyle: text.bodySmall,
      ),
      progressIndicatorTheme: ProgressIndicatorThemeData(
        color: c.accentText,
        linearTrackColor: c.raised,
      ),
    );
  }
}
