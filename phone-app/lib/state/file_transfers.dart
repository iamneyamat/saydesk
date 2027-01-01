/// Files on their way between the phone and the PC.
///
/// The side that receives says how far it is, so nothing piles up and
/// a dropped connection goes on where it stopped (the PC's half:
/// crates/agent-core/src/files.rs).
library;

import 'dart:async';
import 'dart:convert';
import 'dart:math';
import 'dart:typed_data';

import '../protocol.dart';
import '../services/phone_files.dart';

enum MoveState { offered, moving, done, failed }

/// A file that is through, for the list.
class PastFile {
  const PastFile({
    required this.name,
    required this.size,
    required this.toPc,
    required this.when,
    this.uri,
  });

  /// So many are kept.
  static const most = 60;

  final String name;
  final int size;
  final bool toPc;
  final DateTime when;

  /// Where it is on this phone; only for files of the PC.
  final String? uri;

  bool get canOpen => uri != null;

  Map<String, Object?> toJson() => {
    'name': name,
    'size': size,
    'toPc': toPc,
    'when': when.millisecondsSinceEpoch,
    'uri': ?uri,
  };

  static PastFile? fromJson(Object? raw) {
    if (raw is! Map) return null;
    final (name, size, at, uri) = (
      raw['name'],
      raw['size'],
      raw['when'],
      raw['uri'],
    );
    if (name is! String || size is! int || at is! int) return null;
    return PastFile(
      name: name,
      size: size,
      toPc: raw['toPc'] == true,
      when: DateTime.fromMillisecondsSinceEpoch(at),
      uri: uri is String ? uri : null,
    );
  }

  static List<PastFile> listFrom(String? saved) {
    if (saved == null) return const [];
    try {
      final raw = jsonDecode(saved);
      return [
        if (raw is List)
          for (final one in raw.take(most)) ?fromJson(one),
      ];
    } on FormatException {
      return const [];
    }
  }
}

class FileMove {
  FileMove._({
    required this.id,
    required this.name,
    required this.size,
    required this.toPc,
    this.uri,
    this.key = '',
    this.state = MoveState.moving,
  });

  int id;
  final String name;
  final int size;
  final bool toPc;

  /// The same for the whole file, also after a new connection.
  final String key;

  /// The file on this phone.
  String? uri;
  MoveState state;

  /// What the receiving side has for sure.
  int safe = 0;

  /// How far has been sent, or asked for.
  int ahead = 0;

  /// Why it failed, in the PC's words.
  String message = '';

  /// The other side knows of it.
  bool _begun = false;
  bool _busy = false;
  final Map<int, Uint8List> _early = {};

  double? get part => size <= 0 ? null : (safe / size).clamp(0.0, 1.0);
  bool get isOver => state == MoveState.done || state == MoveState.failed;
}

class FileTransfers {
  FileTransfers({
    required this.files,
    required this.send,
    required this.sendBinary,
    required this.onChange,
    required this.onOver,
    this.slowly = _never,
    this.takes = _asks,
  });

  static bool _never() => false;
  static bool _asks(FileMove _) => false;
  static const largest = 4 * 1024 * 1024 * 1024;

  /// Pieces under way at once.
  static const _window = 4;

  /// Files under way at once, each way; the others wait their turn.
  static const _atOnce = 3;

  final PhoneFiles files;
  final bool Function(Map<String, Object?> message) send;
  final bool Function(Uint8List frame) sendBinary;
  final void Function() onChange;
  final void Function(FileMove move) onOver;

  /// The relay counts messages; stay well below its limit.
  final bool Function() slowly;

  /// May this file of the PC come in without a question?
  final bool Function(FileMove move) takes;

  /// Files of the PC that are here already. The PC offers one again when
  /// it did not hear that it arrived.
  final Set<int> _got = {};

  final List<FileMove> _moves = [];
  final Random _random = Random.secure();

  List<FileMove> get moves => List.unmodifiable(_moves);
  bool get moving => _moves.any((m) => m.state == MoveState.moving);

  int _newId() {
    while (true) {
      final id = 1 + _random.nextInt(0x7ffffffe);
      if (_moves.every((m) => m.id != id)) return id;
    }
  }

  /// Begin to send a file of this phone. False when it is too large.
  bool sendFile(PhoneFile file) {
    if (file.size > largest) return false;
    final id = _newId();
    final move = FileMove._(
      id: id,
      name: file.name,
      size: file.size,
      toPc: true,
      uri: file.uri,
      key: '$id-${_random.nextInt(0x7fffffff)}',
    );
    _moves.add(move);
    _next();
    onChange();
    return true;
  }

  /// Begin those whose turn it is.
  void _next() {
    int busy({required bool toPc}) => _moves
        .where((m) => m.toPc == toPc && m._begun && !m.isOver)
        .length;
    for (final move in List.of(_moves)) {
      if (move._begun || move.isOver || busy(toPc: move.toPc) >= _atOnce) {
        continue;
      }
      if (move.toPc) {
        move._begun = true;
        _announce(move);
      } else if (takes(move)) {
        unawaited(accept(move));
      }
    }
  }

  void _announce(FileMove move) => send(
    PhoneMessages.file(
      'file_put',
      move.id,
      key: move.key,
      name: move.name,
      size: move.size,
    ),
  );

  /// Take the file the PC offers.
  Future<void> accept(FileMove move) async {
    if (move.state != MoveState.offered) return;
    move
      ..state = MoveState.moving
      .._begun = true;
    onChange();
    move.uri = await files.create(move.name);
    if (move.state != MoveState.moving) return;
    if (move.uri == null) {
      _fail(move, tellPc: true);
      return;
    }
    if (move.size == 0) {
      await _keep(move);
    } else {
      _ask(move);
    }
  }

  /// Not wanted, or not any more.
  void cancel(FileMove move) {
    if (!_moves.remove(move)) return;
    if (!move.isOver) send(PhoneMessages.file('file_cancel', move.id));
    move.state = MoveState.failed;
    _tidy(move, keep: false);
    _next();
    onChange();
  }

  /// Take a finished one off the screen.
  void dismiss(FileMove move) {
    if (move.isOver && _moves.remove(move)) onChange();
  }

  void onNews(FileNews news) {
    if (news.kind == 'file_offer') {
      if (_got.contains(news.id)) {
        send(PhoneMessages.file('file_got', news.id));
        return;
      }
      if (_moves.any((m) => !m.toPc && !m.isOver && m.id == news.id)) return;
      final move = FileMove._(
        id: news.id,
        name: news.name,
        size: news.size,
        toPc: false,
        state: MoveState.offered,
      );
      _moves
        ..removeWhere((m) => !m.toPc && m.id == news.id)
        ..add(move);
      onChange();
      _next();
      return;
    }
    final move = _find(news.id);
    if (move == null || move.isOver) return;
    switch (news.kind) {
      case 'file_next' when move.toPc:
        move.safe = news.offset;
        if (move.ahead < move.safe) move.ahead = move.safe;
        onChange();
        unawaited(_push(move));
      case 'file_saved' when move.toPc:
        move
          ..safe = move.size
          ..state = MoveState.done;
        _tidy(move, keep: true);
        onOver(move);
        _next();
        onChange();
      case 'file_failed':
        move.message = news.message;
        _fail(move);
    }
  }

  /// Send pieces until [_window] of them are not confirmed yet.
  Future<void> _push(FileMove move) async {
    if (move._busy) return;
    move._busy = true;
    try {
      while (move.state == MoveState.moving &&
          move.ahead < move.size &&
          move.ahead < move.safe + _window * FilePiece.largest) {
        final offset = move.ahead;
        final data = await files.read(move.uri!, offset, FilePiece.largest);
        // The connection was new in between.
        if (move.state != MoveState.moving || move.ahead != offset) continue;
        if (data == null || data.isEmpty) {
          _fail(move, tellPc: true);
          return;
        }
        final frame = FilePiece(id: move.id, offset: offset, data: data);
        if (!sendBinary(frame.encode())) return;
        move.ahead = offset + data.length;
        if (slowly()) {
          await Future<void>.delayed(const Duration(milliseconds: 120));
        }
      }
    } finally {
      move._busy = false;
    }
  }

  void _ask(FileMove move) {
    while (move.ahead < move.size &&
        move.ahead < move.safe + _window * FilePiece.largest) {
      if (!send(PhoneMessages.file('file_get', move.id, offset: move.ahead))) {
        return;
      }
      move.ahead += FilePiece.largest;
    }
  }

  void onPiece(FilePiece piece) {
    final move = _find(piece.id);
    if (move == null || move.toPc || move.state != MoveState.moving) return;
    if (piece.offset < move.safe || piece.data.isEmpty) return;
    move._early[piece.offset] = piece.data;
    unawaited(_write(move));
  }

  Future<void> _write(FileMove move) async {
    if (move._busy) return;
    move._busy = true;
    try {
      while (move.state == MoveState.moving) {
        final data = move._early.remove(move.safe);
        if (data == null) return;
        if (!await files.write(move.uri!, data)) {
          _fail(move, tellPc: true);
          return;
        }
        if (move.state != MoveState.moving) return;
        move.safe += data.length;
        onChange();
        if (move.safe >= move.size) {
          await _keep(move);
          return;
        }
        _ask(move);
        if (slowly()) {
          await Future<void>.delayed(const Duration(milliseconds: 120));
        }
      }
    } finally {
      move._busy = false;
    }
  }

  Future<void> _keep(FileMove move) async {
    if (!await files.finish(move.uri!, keep: true)) {
      _fail(move, tellPc: true);
      return;
    }
    move.state = MoveState.done;
    _got.add(move.id);
    send(PhoneMessages.file('file_got', move.id));
    onOver(move);
    _next();
    onChange();
  }

  void _fail(FileMove move, {bool tellPc = false}) {
    if (tellPc) send(PhoneMessages.file('file_cancel', move.id));
    move.state = MoveState.failed;
    _tidy(move, keep: false);
    onOver(move);
    _next();
    onChange();
  }

  void _tidy(FileMove move, {required bool keep}) {
    move._early.clear();
    final uri = move.uri;
    if (uri == null) return;
    unawaited(move.toPc ? files.letGo(uri) : files.finish(uri, keep: keep));
  }

  FileMove? _find(int id) {
    for (final move in _moves) {
      if (move.id == id) return move;
    }
    return null;
  }

  /// The PC is back: go on with everything that was under way.
  void connected() {
    for (final move in _moves) {
      if (move.state != MoveState.moving || !move._begun) continue;
      move._early.clear();
      move.ahead = move.safe;
      if (move.toPc) {
        _announce(move);
      } else if (move.uri != null) {
        _ask(move);
      }
    }
    _next();
  }

  /// Forget everything (this PC is removed).
  void clear() {
    // Those that wait go first, so none of them begins now.
    for (final move in List.of(_moves.reversed)) {
      cancel(move);
    }
    _moves.clear();
  }
}

/// "2.4 MB"
String sizeInWords(int bytes) {
  if (bytes < 1024) return '$bytes B';
  var value = bytes / 1024;
  for (final unit in const ['KB', 'MB']) {
    if (value < 1000) {
      return '${value.toStringAsFixed(value < 10 ? 1 : 0)} $unit';
    }
    value /= 1024;
  }
  return '${value.toStringAsFixed(1)} GB';
}
