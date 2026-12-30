/// The encrypted link, checked against the PC's own known bytes
/// (windows-agent-rust/crates/agent-core/src/secure.rs).
library;

import 'dart:convert';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:remote_pc_agent/connection/digest.dart';
import 'package:remote_pc_agent/connection/secure_link.dart';

const code = 'ABCDEFGHJKLMNPQRSTUV';
const phone = '000102030405060708090a0b0c0d0e0f';
const pc = 'f0e0d0c0b0a090807060504030201000';

LinkOffer offer(String nonce, int fill) =>
    LinkOffer.fixed(nonce, Uint8List(32)..fillRange(0, 32, fill));
final phoneOffer = offer(phone, 0x11);
final pcOffer = offer(pc, 0x22);

SecureLink link([String withCode = code]) =>
    SecureLink.fromReady(withCode, phoneOffer, {'n': pc})!;

void main() {
  test('the same bytes as the PC', () {
    expect(
      bytesToHex(link().sealText('hi')),
      '5344583101000000000000003e1a792489a72d803f2231804c83feb23ffae6',
    );
  });

  test('the same bytes as the PC after the key exchange', () {
    final fresh = SecureLink.fromReady(code, phoneOffer, {
      'n': pc,
      'k': pcOffer.publicKey,
    })!;
    expect(fresh.lasting, isFalse);
    expect(
      phoneOffer.publicKey,
      '7b4e909bbe7ffe44c465a220037d608ee35897d31ef972f07f74892cb0f73f13',
    );
    final sealed = fresh.sealText('hi');
    expect(
      bytesToHex(sealed),
      '534458310100000000000000f37a2b5d1b7486c14b0dd7db70112e2bc2a93c',
    );
    final there = SecureLink.pcSide(
      code,
      phone,
      pcOffer,
      phoneKey: phoneOffer.publicKey,
    );
    expect(there.open(sealed), 'hi');
    // Knowing only the code is not enough.
    expect(SecureLink.pcSide(code, phone, pcOffer).open(sealed), isNull);
    expect(
      SecureLink.fromReady(code, phoneOffer, {'n': pc, 'k': '0' * 64}),
      isNull,
      reason: 'a key that gives everyone the same secret',
    );
  });

  test('text and voice arrive, and are not readable on the way', () {
    final here = link();
    final there = SecureLink.pcSide(code, phone, pcOffer);
    final sealed = here.sealText('chrome খোলো');
    expect(
      utf8.decode(sealed, allowMalformed: true),
      isNot(contains('chrome')),
    );
    expect(there.open(sealed), 'chrome খোলো');
    final voice = Uint8List.fromList(List.generate(5000, (i) => i % 251));
    expect(here.open(there.sealBinary(voice)), voice);
  });

  test('a repeat, a changed byte and another code are refused', () {
    final here = link();
    final there = SecureLink.pcSide(code, phone, pcOffer);
    final sealed = here.sealText('lock');
    final changed = Uint8List.fromList(sealed)..last ^= 1;
    expect(there.open(changed), isNull);
    expect(there.open(sealed), 'lock');
    expect(there.open(sealed), isNull);
    expect(there.open(link('WRONGCODE1234567890A').sealText('lock')), isNull);
    expect(there.open(Uint8List.fromList([0x53, 0x44, 0x58, 0x31, 1])), isNull);
  });

  test('a saved command hides its words from the relay', () {
    final saved = sealSavedCommand(code: code, id: 'c9', text: 'lock');
    expect(saved['type'], 'command');
    expect(saved['id'], 'c9');
    expect(jsonEncode(saved), isNot(contains('lock')));
  });

  test('a live picture opens fast enough', () {
    final here = link();
    final there = SecureLink.pcSide(code, phone, pcOffer);
    final picture = there.sealText('x' * 300000);
    final watch = Stopwatch()..start();
    expect(here.open(picture), hasLength(300000));
    expect(watch.elapsedMilliseconds, lessThan(500));
    printOnFailure('${watch.elapsedMilliseconds} ms');
  });
}
