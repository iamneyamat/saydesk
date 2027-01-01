/// Files between the phone and the PC: both ways, whole and in order,
/// going on after a lost connection, and an end to every trouble.
library;

import 'dart:async';
import 'dart:convert';
import 'dart:math';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:remote_pc_agent/protocol.dart';
import 'package:remote_pc_agent/services/phone_files.dart';
import 'package:remote_pc_agent/state/file_transfers.dart';

/// The files of a phone, in memory.
class _Disk extends PhoneFiles {
  final Map<String, List<int>> stored = {};
  final Map<String, bool> ended = {};
  bool full = false;

  @override
  Future<Uint8List?> read(String uri, int offset, int length) async {
    final data = stored[uri];
    if (data == null) return null;
    return Uint8List.fromList(data.skip(offset).take(length).toList());
  }

  @override
  Future<void> letGo(String uri) async => ended[uri] = true;

  @override
  Future<String?> create(String name) async {
    stored['new:$name'] = [];
    return 'new:$name';
  }

  @override
  Future<bool> write(String uri, Uint8List data) async {
    if (full) return false;
    stored[uri]!.addAll(data);
    return true;
  }

  @override
  Future<bool> finish(String uri, {required bool keep}) async {
    ended[uri] = keep;
    return true;
  }
}

/// The PC's half (crates/agent-core/src/files.rs), as short as it gets.
class _Pc {
  late FileTransfers phone;
  bool online = true;
  int? dropAfter;
  int pieces = 0;
  int mostUnderWay = 0;

  // Phone to PC.
  final List<int> got = [];
  final Set<String> keys = {};
  int size = 0;

  // PC to phone.
  List<int> offered = [];
  final said = <String>[];

  bool hear(Map<String, Object?> m) {
    if (!online) return false;
    final kind = m['type']! as String;
    final id = m['id']! as int;
    said.add(kind);
    scheduleMicrotask(() {
      switch (kind) {
        case 'file_put':
          keys.add(m['key']! as String);
          size = m['size']! as int;
          _next(id);
        case 'file_get':
          final offset = m['offset']! as int;
          final end = min(offset + FilePiece.largest, offered.length);
          _piece();
          if (!online) return;
          phone.onPiece(
            FilePiece(
              id: id,
              offset: offset,
              data: Uint8List.fromList(offered.sublist(offset, end)),
            ),
          );
      }
    });
    return true;
  }

  void _piece() {
    if (++pieces == dropAfter) online = false;
  }

  void _next(int id) => phone.onNews(
    got.length >= size
        ? FileNews(kind: 'file_saved', id: id, name: 'a.bin')
        : FileNews(kind: 'file_next', id: id, offset: got.length),
  );

  bool take(Uint8List frame) {
    if (!online) return false;
    final piece = FilePiece.decode(frame)!;
    _piece();
    if (!online) return true; // on its way when the line broke
    scheduleMicrotask(() {
      if (piece.offset == got.length) got.addAll(piece.data);
      _next(piece.id);
    });
    return true;
  }
}

void main() {
  late _Disk disk;
  late _Pc pc;
  late FileTransfers phone;
  late List<FileMove> over;

  setUp(() {
    disk = _Disk();
    pc = _Pc();
    over = [];
    phone = pc.phone = FileTransfers(
      files: disk,
      send: pc.hear,
      sendBinary: pc.take,
      onChange: () {},
      onOver: over.add,
    );
  });

  final random = Random(7);
  List<int> bytes(int n) => List.generate(n, (_) => random.nextInt(256));
  Future<void> settle() => pumpEventQueue(times: 400);

  bool put(List<int> data) {
    disk.stored['in'] = data;
    return phone.sendFile(
      PhoneFile(uri: 'in', name: 'a.bin', size: data.length),
    );
  }

  test('a file goes to the PC whole', () async {
    final data = bytes(FilePiece.largest * 6 + 123);
    expect(put(data), isTrue);
    expect(phone.moving, isTrue);
    await settle();
    expect(pc.got, data);
    expect(over.single.state, MoveState.done);
    expect(over.single.part, 1);
    expect(disk.ended['in'], isTrue, reason: 'the phone lets go of it');
  });

  test('an empty file is a file too', () async {
    put([]);
    await settle();
    expect(over.single.state, MoveState.done);
  });

  test('after a lost connection it goes on, not from the start', () async {
    final data = bytes(FilePiece.largest * 9);
    pc.dropAfter = 5;
    put(data);
    await settle();
    expect(over, isEmpty);
    final before = pc.got.length;
    expect(before, inExclusiveRange(0, data.length));

    pc
      ..online = true
      ..dropAfter = null
      ..pieces = 0;
    phone.connected();
    await settle();
    expect(pc.got, data);
    expect(over.single.state, MoveState.done);
    expect(pc.keys, hasLength(1), reason: 'the PC knows it is the same file');
    expect(pc.pieces, (data.length - before) ~/ FilePiece.largest);
  });

  test('a file that needs a yes waits for it, and comes whole', () async {
    pc.offered = bytes(FilePiece.largest * 5 + 9);
    phone.onNews(
      FileNews(
        kind: 'file_offer',
        id: 4,
        name: 'b.pdf',
        size: pc.offered.length,
      ),
    );
    await settle();
    expect(phone.moves.single.state, MoveState.offered);
    expect(pc.said, isEmpty);

    await phone.accept(phone.moves.single);
    await settle();
    expect(disk.stored['new:b.pdf'], pc.offered);
    expect(disk.ended['new:b.pdf'], isTrue);
    expect(pc.said.last, 'file_got');
    expect(over.single.state, MoveState.done);
  });

  test('and goes on after a lost connection as well', () async {
    pc
      ..offered = bytes(FilePiece.largest * 8)
      ..dropAfter = 4;
    phone.onNews(
      FileNews(
        kind: 'file_offer',
        id: 4,
        name: 'b.pdf',
        size: pc.offered.length,
      ),
    );
    await phone.accept(phone.moves.single);
    await settle();
    expect(over, isEmpty);
    pc
      ..online = true
      ..dropAfter = null;
    phone.connected();
    await settle();
    expect(disk.stored['new:b.pdf'], pc.offered);
    expect(over.single.state, MoveState.done);
  });

  test('a full phone says so, and leaves no half file', () async {
    pc.offered = bytes(1000);
    disk.full = true;
    phone.onNews(
      const FileNews(kind: 'file_offer', id: 4, name: 'b.pdf', size: 1000),
    );
    await phone.accept(phone.moves.single);
    await settle();
    expect(over.single.state, MoveState.failed);
    expect(disk.ended['new:b.pdf'], isFalse);
    expect(pc.said.last, 'file_cancel');
  });

  FileNews offer(int id, {int size = 1000}) =>
      FileNews(kind: 'file_offer', id: id, name: '$id.pdf', size: size);

  test('a file of the own PC comes by itself; a big one asks', () async {
    final easy = FileTransfers(
      files: disk,
      send: pc.hear,
      sendBinary: pc.take,
      onChange: () {},
      onOver: over.add,
      takes: (move) => move.size < 5000,
    );
    pc
      ..phone = easy
      ..offered = bytes(1000);
    easy
      ..onNews(offer(4))
      ..onNews(offer(5, size: 9000));
    await settle();
    expect(disk.stored['new:4.pdf'], pc.offered);
    expect(easy.moves.map((m) => m.state), [MoveState.done, MoveState.offered]);

    // The PC did not hear that it is here: say so, take it no second time.
    pc.said.clear();
    easy
      ..dismiss(easy.moves.first)
      ..onNews(offer(4));
    await settle();
    expect(pc.said, ['file_got']);
    expect(easy.moves, hasLength(1));
  });

  test('of many files only a few are under way, and all arrive', () async {
    var most = 0;
    late FileTransfers easy;
    easy = FileTransfers(
      files: disk,
      send: pc.hear,
      sendBinary: pc.take,
      onChange: () => most = max(
        most,
        easy.moves.where((m) => m.state == MoveState.moving).length,
      ),
      onOver: over.add,
      takes: (_) => true,
    );
    pc
      ..phone = easy
      ..offered = bytes(FilePiece.largest + 5);
    for (var id = 1; id <= 20; id++) {
      easy.onNews(offer(id, size: pc.offered.length));
    }
    await settle();
    await settle();
    expect(over, hasLength(20));
    expect(over.every((m) => m.state == MoveState.done), isTrue);
    expect(most, lessThanOrEqualTo(3));
  });

  test('files that waited without a PC go out in turn', () async {
    pc.online = false;
    for (var n = 0; n < 7; n++) {
      disk.stored['in$n'] = [n];
      phone.sendFile(PhoneFile(uri: 'in$n', name: '$n.txt', size: 1));
    }
    expect(pc.said, isEmpty);
    pc.online = true;
    phone.connected();
    expect(pc.said, ['file_put', 'file_put', 'file_put']);
  });

  test('the list of files survives, and nonsense in it does not', () {
    final one = PastFile(
      name: 'a.pdf',
      size: 5,
      toPc: false,
      when: DateTime(2027, 1, 2, 3, 4),
      uri: 'content://a',
    );
    final back = PastFile.listFrom(
      jsonEncode([one.toJson(), 3, {'name': 'x'}]),
    );
    expect(back.single.toJson(), one.toJson());
    expect(back.single.canOpen, isTrue);
    expect(PastFile.listFrom('{"no'), isEmpty);
    expect(PastFile.listFrom(null), isEmpty);
  });

  test('a file that went away while sending ends it', () async {
    final data = bytes(FilePiece.largest * 2);
    put(data);
    disk.stored.remove('in');
    await settle();
    expect(over.single.state, MoveState.failed);
    expect(pc.said.last, 'file_cancel');
  });

  test('the PC says why it did not work', () async {
    pc.online = false;
    put(bytes(10));
    final move = phone.moves.single;
    phone.onNews(
      FileNews(kind: 'file_failed', id: move.id, message: 'The disk is full.'),
    );
    expect(move.state, MoveState.failed);
    expect(move.message, 'The disk is full.');
    phone.dismiss(move);
    expect(phone.moves, isEmpty);
  });

  test('cancel stops it on both sides; too large never starts', () async {
    put(bytes(FilePiece.largest * 3));
    phone.cancel(phone.moves.single);
    await settle();
    expect(phone.moves, isEmpty);
    expect(pc.said.last, 'file_cancel');
    expect(over, isEmpty);
    expect(
      phone.sendFile(
        const PhoneFile(uri: 'x', name: 'x', size: FileTransfers.largest + 1),
      ),
      isFalse,
    );
  });

  test('sizes read the way people say them', () {
    expect(sizeInWords(512), '512 B');
    expect(sizeInWords(2516582), '2.4 MB');
    expect(sizeInWords(48 * 1024 * 1024), '48 MB');
    expect(sizeInWords(3 * 1024 * 1024 * 1024), '3.0 GB');
  });
}
