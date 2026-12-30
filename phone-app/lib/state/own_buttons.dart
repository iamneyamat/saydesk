/// Buttons the person makes: a name and a few commands. One tap runs
/// them one after the other on the PC, without AI.
library;

import 'dart:convert';

class OwnButton {
  const OwnButton({required this.id, required this.name, required this.lines});

  static const mostLines = 12;
  static const mostButtons = 24;

  final String id;
  final String name;
  final List<String> lines;

  Map<String, Object?> toJson() => {'id': id, 'name': name, 'lines': lines};

  static OwnButton? fromJson(Object? raw) {
    if (raw is! Map) return null;
    final (id, name, lines) = (raw['id'], raw['name'], raw['lines']);
    if (id is! String || name is! String || lines is! List) return null;
    final clean = linesOf(lines.whereType<String>().join('\n'));
    return id.isEmpty || name.trim().isEmpty || clean.isEmpty
        ? null
        : OwnButton(id: id, name: name.trim(), lines: clean);
  }

  /// The commands in a text with one per line.
  static List<String> linesOf(String text) => [
    for (final line in const LineSplitter().convert(text))
      if (line.trim().isNotEmpty) line.trim(),
  ].take(mostLines).toList();

  static List<OwnButton> listFrom(String? saved) {
    if (saved == null) return const [];
    try {
      final raw = jsonDecode(saved);
      return [
        if (raw is List)
          for (final one in raw.take(mostButtons)) ?fromJson(one),
      ];
    } on FormatException {
      return const [];
    }
  }
}

/// Runs one button at a time: the next line goes out when the PC says
/// the one before is done. The first line that fails ends it.
class ButtonRun {
  ButtonRun(this.button);

  final OwnButton button;
  int _next = 0;

  /// The line that waits for the PC's answer.
  String? commandId;

  String? get current => _next == 0 ? null : button.lines[_next - 1];

  /// The next line to send, or null when all are done.
  String? take() => _next < button.lines.length ? button.lines[_next++] : null;
}
