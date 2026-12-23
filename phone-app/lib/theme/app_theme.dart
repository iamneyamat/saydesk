/// SayDesk design tokens and theme.
///
/// One source of truth for the whole phone app. Same rules as the
/// desktop: the mascot artwork is the one gradient on any screen,
/// chrome is flat ink, and the mascot's violet marks what to press
/// next and what is chosen. Every other colour means a state. Type
/// scale 13/14/16/20/28, spacing on the 4pt grid, radius by role
/// (14 buttons and fields, 20 cards).
/// Dark-only by design — the navy is the brand surface.
library;

import 'package:flutter/material.dart';

/// Brand colours, sampled from the mascot artwork.
abstract final class SayDeskColors {
  /// App background: deep navy.
  static const navy = Color(0xFF0A0D16);

  /// Raised surface on navy (cards, sheets, dialogs).
  static const navySurface = Color(0xFF141927);

  /// Higher raised surface (inputs, chips, pressed states).
  static const navyRaised = Color(0xFF20273A);

  /// The main button, the chosen answer, the microphone. White text
  /// on it has a contrast of 5.3.
  static const action = Color(0xFF6D4DF2);

  /// Behind a chosen row or tab.
  static const actionSoft = Color(0xFF272047);

  /// Mascot purple — deep end of the brand gradient.
  static const purple = Color(0xFF7C3AED);

  /// Mascot violet — primary brand colour.
  static const violet = Color(0xFF8B5CF6);

  /// Soft lilac for small accent text on navy.
  static const lilac = Color(0xFFC4B5FD);

  /// Mascot cyan — bright middle of the brand gradient.
  static const cyan = Color(0xFF22D3EE);

  /// Mascot teal — bright end of the brand gradient.
  static const teal = Color(0xFF2DD4BF);

  /// Primary text on navy.
  static const textPrimary = Color(0xFFF2F6FC);

  /// Secondary text on navy (captions, helper text).
  static const textSecondary = Color(0xFF9BA6BC);

  /// Hairline borders on glass surfaces.
  static const border = Color(0xFF262E44);

  /// Connected / allowed.
  static const success = Color(0xFF34D399);

  /// Connecting / locked / needs attention.
  static const warning = Color(0xFFFBBF24);

  /// Disconnected, errors, and the Stop action. Kept a true red so
  /// danger never reads as a friendly brand colour.
  static const danger = Color(0xFFEF4444);
  static const dangerDeep = Color(0xFFB91C1C);
}

/// Legacy gradient names, kept only so existing call sites compile.
/// Nothing renders these any more: buttons and tiles are flat, and
/// [danger] is used purely as a marker for the Stop button.
abstract final class SayDeskGradients {
  static const primary = LinearGradient(colors: [Colors.white, Colors.white]);
  static const mascot = LinearGradient(colors: [Colors.white, Colors.white]);
  static const accent = LinearGradient(colors: [Colors.white, Colors.white]);
  static const danger = LinearGradient(
    colors: [SayDeskColors.dangerDeep, SayDeskColors.dangerDeep],
  );
  static const glass = LinearGradient(
    colors: [SayDeskColors.navySurface, SayDeskColors.navySurface],
  );
}

/// 8pt spacing scale.
abstract final class SayDeskSpacing {
  static const xs = 4.0;
  static const sm = 8.0;
  static const md = 16.0;
  static const lg = 24.0;
  static const xl = 32.0;
  static const xxl = 48.0;

  /// Standard screen edge padding.
  static const screen = 16.0;
}

/// Radius by role: 14 buttons and fields, 20 cards.
abstract final class SayDeskRadius {
  static const control = 14.0;
  static const card = 20.0;
  static const pill = 999.0;
}

/// Confirm-dialog buttons. The safe answer (No / Cancel) is the
/// solid FilledButton; the destructive yes is this red outline —
/// never the primary. Same height/padding as FilledButton.
abstract final class SayDeskButtons {
  static final ButtonStyle dangerOutline = OutlinedButton.styleFrom(
    foregroundColor: const Color(0xFFFCA5A5),
    backgroundColor: Colors.transparent,
    minimumSize: const Size(0, 52),
    padding: const EdgeInsets.symmetric(
      horizontal: SayDeskSpacing.lg,
      vertical: SayDeskSpacing.md,
    ),
    // No textStyle: theme outlined label (14 w600) applies;
    // the safe filled button's 16px label stays the louder one.
    side: BorderSide(color: SayDeskColors.danger.withValues(alpha: 0.65)),
    shape: RoundedRectangleBorder(
      borderRadius: BorderRadius.circular(SayDeskRadius.control),
    ),
  );

  /// Non-destructive secondary (routine Allow): neutral outline,
  /// still quieter than the safe white button beside it.
  static final ButtonStyle neutralOutline = OutlinedButton.styleFrom(
    foregroundColor: SayDeskColors.textPrimary,
    backgroundColor: Colors.transparent,
    minimumSize: const Size(0, 52),
    padding: const EdgeInsets.symmetric(
      horizontal: SayDeskSpacing.lg,
      vertical: SayDeskSpacing.md,
    ),
    side: const BorderSide(color: SayDeskColors.border),
    shape: RoundedRectangleBorder(
      borderRadius: BorderRadius.circular(SayDeskRadius.control),
    ),
  );
}

/// The SayDesk theme. Dark navy, mascot accents.
abstract final class SayDeskTheme {
  static ThemeData get dark {
    const scheme = ColorScheme(
      brightness: Brightness.dark,
      primary: SayDeskColors.cyan,
      onPrimary: Color(0xFF06222B),
      primaryContainer: Color(0xFF0E3A44),
      onPrimaryContainer: Color(0xFFB9F2FB),
      secondary: SayDeskColors.violet,
      onSecondary: Color(0xFF2E1065),
      secondaryContainer: Color(0xFF2E1065),
      onSecondaryContainer: Color(0xFFDDD6FE),
      tertiary: SayDeskColors.teal,
      onTertiary: Color(0xFF04211C),
      tertiaryContainer: Color(0xFF0B3B34),
      onTertiaryContainer: Color(0xFF99F6E4),
      error: Color(0xFFF87171),
      onError: Color(0xFF450A0A),
      errorContainer: Color(0xFF4C1414),
      onErrorContainer: Color(0xFFFECACA),
      surface: SayDeskColors.navy,
      onSurface: SayDeskColors.textPrimary,
      onSurfaceVariant: SayDeskColors.textSecondary,
      surfaceContainerLowest: Color(0xFF070D18),
      surfaceContainerLow: Color(0xFF0E1729),
      surfaceContainer: SayDeskColors.navySurface,
      surfaceContainerHigh: Color(0xFF182642),
      surfaceContainerHighest: SayDeskColors.navyRaised,
      outline: SayDeskColors.border,
      outlineVariant: Color(0xFF1E2C47),
      shadow: Colors.black,
      scrim: Color(0xB3000000),
      inverseSurface: SayDeskColors.textPrimary,
      onInverseSurface: SayDeskColors.navy,
      inversePrimary: SayDeskColors.purple,
    );

    final textTheme = _textTheme();

    return ThemeData(
      useMaterial3: true,
      brightness: Brightness.dark,
      colorScheme: scheme,
      scaffoldBackgroundColor: SayDeskColors.navy,
      textTheme: textTheme,
      iconTheme: const IconThemeData(color: SayDeskColors.textPrimary),
      appBarTheme: const AppBarThemeData(
        backgroundColor: Colors.transparent,
        foregroundColor: SayDeskColors.textPrimary,
        surfaceTintColor: Colors.transparent,
        elevation: 0,
        scrolledUnderElevation: 0,
        centerTitle: false,
        titleTextStyle: TextStyle(
          color: SayDeskColors.textPrimary,
          fontSize: 20,
          fontWeight: FontWeight.w600,
          letterSpacing: -0.3,
        ),
      ),
      cardTheme: CardThemeData(
        color: SayDeskColors.navySurface,
        surfaceTintColor: Colors.transparent,
        elevation: 0,
        margin: EdgeInsets.zero,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(SayDeskRadius.card),
          side: const BorderSide(color: SayDeskColors.border),
        ),
      ),
      dialogTheme: DialogThemeData(
        backgroundColor: SayDeskColors.navySurface,
        surfaceTintColor: Colors.transparent,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(SayDeskRadius.card),
          side: const BorderSide(color: SayDeskColors.border),
        ),
        titleTextStyle: textTheme.titleLarge,
        contentTextStyle: textTheme.bodyMedium,
      ),
      bottomSheetTheme: const BottomSheetThemeData(
        backgroundColor: SayDeskColors.navySurface,
        surfaceTintColor: Colors.transparent,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.vertical(
            top: Radius.circular(SayDeskRadius.card),
          ),
        ),
      ),
      inputDecorationTheme: InputDecorationThemeData(
        filled: true,
        fillColor: SayDeskColors.navySurface,
        contentPadding: const EdgeInsets.symmetric(
          horizontal: SayDeskSpacing.md,
          vertical: SayDeskSpacing.md,
        ),
        labelStyle: const TextStyle(color: SayDeskColors.textSecondary),
        hintStyle: TextStyle(color: SayDeskColors.textSecondary),
        helperStyle: const TextStyle(
          color: SayDeskColors.textSecondary,
          fontSize: 13,
        ),
        errorStyle: const TextStyle(color: Color(0xFFFCA5A5), fontSize: 13),
        border: OutlineInputBorder(
          borderRadius: BorderRadius.circular(SayDeskRadius.control),
          borderSide: const BorderSide(color: SayDeskColors.border),
        ),
        enabledBorder: OutlineInputBorder(
          borderRadius: BorderRadius.circular(SayDeskRadius.control),
          borderSide: const BorderSide(color: SayDeskColors.border),
        ),
        focusedBorder: OutlineInputBorder(
          borderRadius: BorderRadius.circular(SayDeskRadius.control),
          borderSide: const BorderSide(color: SayDeskColors.violet, width: 1.6),
        ),
        errorBorder: OutlineInputBorder(
          borderRadius: BorderRadius.circular(SayDeskRadius.control),
          borderSide: const BorderSide(color: Color(0xFFF87171)),
        ),
        focusedErrorBorder: OutlineInputBorder(
          borderRadius: BorderRadius.circular(SayDeskRadius.control),
          borderSide: const BorderSide(color: Color(0xFFF87171), width: 1.6),
        ),
      ),
      filledButtonTheme: FilledButtonThemeData(
        style: FilledButton.styleFrom(
          backgroundColor: SayDeskColors.action,
          foregroundColor: Colors.white,
          disabledBackgroundColor: SayDeskColors.navyRaised,
          disabledForegroundColor: SayDeskColors.textSecondary,
          minimumSize: const Size(0, 52),
          padding: const EdgeInsets.symmetric(
            horizontal: SayDeskSpacing.lg,
            vertical: SayDeskSpacing.md,
          ),
          textStyle: const TextStyle(fontSize: 16, fontWeight: FontWeight.w600),
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(SayDeskRadius.control),
          ),
        ),
      ),
      outlinedButtonTheme: OutlinedButtonThemeData(
        style: OutlinedButton.styleFrom(
          foregroundColor: SayDeskColors.textPrimary,
          backgroundColor: SayDeskColors.navySurface,
          disabledForegroundColor: SayDeskColors.textSecondary,
          minimumSize: const Size(0, 48),
          padding: const EdgeInsets.symmetric(
            horizontal: SayDeskSpacing.md,
            vertical: SayDeskSpacing.sm + 4,
          ),
          textStyle: const TextStyle(fontSize: 14, fontWeight: FontWeight.w600),
          side: const BorderSide(color: SayDeskColors.border),
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(SayDeskRadius.control),
          ),
        ),
      ),
      textButtonTheme: TextButtonThemeData(
        style: TextButton.styleFrom(
          foregroundColor: SayDeskColors.lilac,
          textStyle: const TextStyle(fontSize: 14, fontWeight: FontWeight.w600),
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(SayDeskRadius.control),
          ),
        ),
      ),
      chipTheme: ChipThemeData(
        iconTheme: const IconThemeData(color: SayDeskColors.lilac, size: 18),
        backgroundColor: SayDeskColors.navyRaised,
        selectedColor: Colors.white,
        labelStyle: const TextStyle(
          color: SayDeskColors.textPrimary,
          fontSize: 13,
          fontWeight: FontWeight.w600,
        ),
        side: const BorderSide(color: SayDeskColors.border),
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(SayDeskRadius.pill),
        ),
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
      ),
      segmentedButtonTheme: SegmentedButtonThemeData(
        style: SegmentedButton.styleFrom(
          backgroundColor: SayDeskColors.navySurface,
          foregroundColor: SayDeskColors.textSecondary,
          selectedBackgroundColor: SayDeskColors.actionSoft,
          selectedForegroundColor: Colors.white,
          side: const BorderSide(color: SayDeskColors.border),
          textStyle: const TextStyle(fontSize: 14, fontWeight: FontWeight.w600),
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(SayDeskRadius.control),
          ),
        ),
      ),
      switchTheme: SwitchThemeData(
        thumbColor: WidgetStateProperty.resolveWith(
          (states) => states.contains(WidgetState.selected)
              ? Colors.white
              : SayDeskColors.textSecondary,
        ),
        trackColor: WidgetStateProperty.resolveWith(
          (states) => states.contains(WidgetState.selected)
              ? SayDeskColors.action
              : SayDeskColors.navyRaised,
        ),
        trackOutlineColor: WidgetStateProperty.resolveWith(
          (states) => states.contains(WidgetState.selected)
              ? SayDeskColors.action
              : SayDeskColors.border,
        ),
      ),
      navigationBarTheme: NavigationBarThemeData(
        backgroundColor: SayDeskColors.navySurface,
        surfaceTintColor: Colors.transparent,
        indicatorColor: SayDeskColors.actionSoft,
        indicatorShape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(SayDeskRadius.pill),
        ),
        height: 68,
        labelTextStyle: WidgetStateProperty.resolveWith(
          (states) => TextStyle(
            fontSize: 13,
            fontWeight: states.contains(WidgetState.selected)
                ? FontWeight.w600
                : FontWeight.w400,
            color: states.contains(WidgetState.selected)
                ? SayDeskColors.textPrimary
                : SayDeskColors.textSecondary,
          ),
        ),
        iconTheme: WidgetStateProperty.resolveWith(
          (states) => IconThemeData(
            size: 24,
            color: states.contains(WidgetState.selected)
                ? SayDeskColors.lilac
                : SayDeskColors.textSecondary,
          ),
        ),
      ),
      snackBarTheme: SnackBarThemeData(
        behavior: SnackBarBehavior.floating,
        backgroundColor: SayDeskColors.navyRaised,
        contentTextStyle: const TextStyle(
          color: SayDeskColors.textPrimary,
          fontSize: 14,
          fontWeight: FontWeight.w500,
        ),
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(SayDeskRadius.control),
          side: const BorderSide(color: SayDeskColors.border),
        ),
        elevation: 6,
      ),
      dividerTheme: const DividerThemeData(
        color: SayDeskColors.border,
        thickness: 1,
        space: 1,
      ),
      listTileTheme: const ListTileThemeData(
        iconColor: SayDeskColors.textSecondary,
        textColor: SayDeskColors.textPrimary,
        subtitleTextStyle: TextStyle(
          color: SayDeskColors.textSecondary,
          fontSize: 13,
          height: 1.4,
        ),
      ),
      progressIndicatorTheme: const ProgressIndicatorThemeData(
        color: SayDeskColors.teal,
        linearTrackColor: SayDeskColors.navyRaised,
        circularTrackColor: SayDeskColors.navyRaised,
      ),
      textSelectionTheme: TextSelectionThemeData(
        cursorColor: SayDeskColors.textPrimary,
        selectionColor: SayDeskColors.violet.withValues(alpha: 0.4),
        selectionHandleColor: SayDeskColors.violet,
      ),
    );
  }

  /// Type scale: tight, heavy display sizes; calm body text.
  /// System font only — no webfont download, nothing to fail offline.
  static TextTheme _textTheme() {
    const primary = SayDeskColors.textPrimary;
    const secondary = SayDeskColors.textSecondary;
    // Five sizes only: 13 / 14 / 16 / 20 / 28. Weights 400/500/600
    // (w800 is reserved for the wordmark alone).
    return const TextTheme(
      displaySmall: TextStyle(
        color: primary,
        fontSize: 28,
        fontWeight: FontWeight.w600,
        height: 1.15,
      ),
      headlineMedium: TextStyle(
        color: primary,
        fontSize: 28,
        fontWeight: FontWeight.w600,
        height: 1.15,
      ),
      headlineSmall: TextStyle(
        color: primary,
        fontSize: 20,
        fontWeight: FontWeight.w600,
        height: 1.2,
      ),
      titleLarge: TextStyle(
        color: primary,
        fontSize: 20,
        fontWeight: FontWeight.w600,
        height: 1.25,
      ),
      titleMedium: TextStyle(
        color: primary,
        fontSize: 16,
        fontWeight: FontWeight.w600,
        height: 1.3,
      ),
      titleSmall: TextStyle(
        color: primary,
        fontSize: 14,
        fontWeight: FontWeight.w600,
        height: 1.3,
      ),
      bodyLarge: TextStyle(color: primary, fontSize: 16, height: 1.45),
      bodyMedium: TextStyle(color: primary, fontSize: 14, height: 1.45),
      bodySmall: TextStyle(color: secondary, fontSize: 13, height: 1.4),
      labelLarge: TextStyle(
        color: primary,
        fontSize: 14,
        fontWeight: FontWeight.w600,
      ),
      labelMedium: TextStyle(
        color: secondary,
        fontSize: 13,
        fontWeight: FontWeight.w600,
      ),
    );
  }
}
