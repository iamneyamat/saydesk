/// Files, the clipboard and the home-screen widget of this phone
/// (android/.../PhoneFiles.kt). Elsewhere every call quietly does
/// nothing.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

/// A file the person picked or shared to SayDesk.
class PhoneFile {
  const PhoneFile({required this.uri, required this.name, required this.size});

  final String uri;
  final String name;
  final int size;

  static PhoneFile? from(Object? raw) {
    if (raw is! Map) return null;
    final (uri, name, size) = (raw['uri'], raw['name'], raw['size']);
    if (uri is! String || uri.isEmpty || size is! int || size < 0) return null;
    return PhoneFile(
      uri: uri,
      name: name is String && name.trim().isNotEmpty ? name : 'File',
      size: size,
    );
  }

  static List<PhoneFile> listFrom(Object? raw) => [
    if (raw is List)
      for (final one in raw) ?from(one),
  ];
}

/// How the app was opened: with something shared to it, or by a button
/// of the home-screen widget.
class Opened {
  const Opened({this.files = const [], this.text, this.open, this.button});

  final List<PhoneFile> files;
  final String? text;

  /// "talk" or "screen".
  final String? open;

  /// Id of an own button.
  final String? button;

  static Opened? from(Object? raw) {
    if (raw is! Map) return null;
    String? word(String key) => raw[key] is String ? raw[key] as String : null;
    final opened = Opened(
      files: PhoneFile.listFrom(raw['files']),
      text: word('text'),
      open: word('open'),
      button: word('button'),
    );
    return opened.files.isEmpty &&
            opened.text == null &&
            opened.open == null &&
            opened.button == null
        ? null
        : opened;
  }
}

class PhoneFiles {
  static const _channel = MethodChannel('remote_pc_agent/files');

  /// Called when something is shared to the app while it runs.
  void Function(Opened opened)? onOpened;

  bool get supported =>
      !kIsWeb && defaultTargetPlatform == TargetPlatform.android;

  /// Start listening, and tell what the app was opened with.
  Future<void> init() async {
    if (!supported) return;
    _channel.setMethodCallHandler((call) async {
      if (call.method == 'opened') await _takeOpened();
    });
    await _takeOpened();
  }

  Future<void> _takeOpened() async {
    final opened = Opened.from(await _call<Object>('takeOpened'));
    if (opened != null) onOpened?.call(opened);
  }

  Future<List<PhoneFile>> pick() async =>
      PhoneFile.listFrom(await _call<Object>('pick'));

  /// Null when the file cannot be read any more.
  Future<Uint8List?> read(String uri, int offset, int length) =>
      _call<Uint8List>('read', {
        'uri': uri,
        'offset': offset,
        'length': length,
      });

  Future<void> letGo(String uri) => _call<Object>('letGo', {'uri': uri});

  /// A new file in Downloads. The answer is its address.
  Future<String?> create(String name) =>
      _call<String>('create', {'name': name});

  Future<bool> write(String uri, Uint8List data) async =>
      await _call<bool>('write', {'uri': uri, 'data': data}) ?? false;

  /// The file is whole ([keep]) or thrown away.
  Future<bool> finish(String uri, {required bool keep}) async =>
      await _call<bool>('finish', {'uri': uri, 'keep': keep}) ?? false;

  Future<bool> open(String uri) async =>
      await _call<bool>('open', {'uri': uri}) ?? false;

  /// The copied text. Null when it is empty or marked as a secret, as
  /// password managers do.
  Future<String?> copiedText() => _call<String>('copiedText');

  Future<void> copyText(String text) =>
      _call<Object>('copyText', {'text': text});

  /// The first own buttons, for the home-screen widget.
  Future<void> showButtons(List<({String id, String name})> buttons) =>
      _call<Object>('showButtons', {
        'ids': [for (final one in buttons) one.id],
        'names': [for (final one in buttons) one.name],
      });

  Future<T?> _call<T>(String method, [Object? arguments]) async {
    if (!supported) return null;
    try {
      return await _channel.invokeMethod<T>(method, arguments);
    } on MissingPluginException {
      return null;
    } on PlatformException {
      return null;
    }
  }
}
