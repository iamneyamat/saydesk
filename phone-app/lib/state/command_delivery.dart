/// Commands on their way to the PC. Each one is kept until the PC
/// confirms it, and until its result arrives, so nothing is lost in
/// silence when the connection drops. The PC never runs the same id
/// twice, which makes sending again safe.
library;

import 'dart:async';

/// What happened to a command the user gave.
enum SendResult {
  sent,

  /// No connection right now; it goes out as soon as there is one.
  waiting,

  /// The PC is off or asleep; the relay keeps the command.
  kept,
  notConnected,
}

class _Item {
  _Item(this.message, this.label);

  final Map<String, Object?> message;
  final String label;

  /// The PC said it has this command.
  bool confirmed = false;
  int tries = 0;
  Timer? ackTimer;
  Timer? giveUpTimer;

  void cancel() {
    ackTimer?.cancel();
    giveUpTimer?.cancel();
  }
}

class CommandDelivery {
  CommandDelivery({
    required this.send,
    required this.onDead,
    required this.onNotDelivered,
    this.ackLimit = const Duration(seconds: 5),
    this.waitLimit = const Duration(minutes: 2),
  });

  final bool Function(Map<String, Object?> message) send;

  /// Two sends without any confirmation: the connection is dead even
  /// though the socket still looks open.
  final void Function() onDead;

  /// Never confirmed within [waitLimit]; the user must hear about it.
  final void Function(String label) onNotDelivered;
  final Duration ackLimit;
  final Duration waitLimit;

  final Map<String, _Item> _items = {};
  static const maxPending = 100;
  bool _online = false;
  bool _pcConfirms = false;

  bool get online => _online;
  int get waiting => _items.values.where((i) => !i.confirmed).length;

  /// Send now, or keep it for the next connection when [canWait].
  /// False = it was not sent and will not be.
  bool add(
    Map<String, Object?> message, {
    required String label,
    bool canWait = true,
  }) {
    if (_online && !_pcConfirms) return send(message);
    if (!_online && !canWait) return false;
    final id = message['id']! as String;
    if (_items.containsKey(id) || _items.length >= maxPending) return false;
    final item = _Item({...message, 'needAck': true}, label);
    _items[id] = item;
    item.giveUpTimer = Timer(waitLimit, () {
      if (_items.remove(id) == null) return;
      item.cancel();
      onNotDelivered(label);
    });
    if (_online) _transmit(id, item);
    return true;
  }

  void _transmit(String id, _Item item) {
    item.tries++;
    send(item.confirmed ? {...item.message, 'seen': true} : item.message);
    item.ackTimer?.cancel();
    item.ackTimer = Timer(ackLimit, () {
      if (!_online || !_items.containsKey(id)) return;
      if (item.tries < 2) {
        _transmit(id, item);
      } else {
        onDead();
      }
    });
  }

  /// The PC accepted this phone. Everything unfinished goes again:
  /// the PC answers finished ones from memory.
  void connected({required bool pcConfirms}) {
    _online = true;
    _pcConfirms = pcConfirms;
    for (final entry in _items.entries.toList()) {
      final item = entry.value;
      if (pcConfirms) {
        item.tries = 0;
        _transmit(entry.key, item);
        continue;
      }
      // An older PC app cannot tell repeats apart: only what never
      // left the phone is safe to send.
      if (item.tries == 0) send(entry.value.message);
      item.cancel();
      _items.remove(entry.key);
    }
  }

  void disconnected() {
    _online = false;
    for (final item in _items.values) {
      item.ackTimer?.cancel();
    }
  }

  void onAck(String id) {
    final item = _items[id];
    if (item == null) return;
    item.ackTimer?.cancel();
    if (item.confirmed) return;
    item.confirmed = true;
    item.giveUpTimer?.cancel();
    // Keep the result lookup for the PC ledger's retention window.
    // Expiry after acknowledgement cannot imply the action failed.
    item.giveUpTimer = Timer(const Duration(minutes: 20), () {
      _items.remove(id)?.cancel();
    });
  }

  void onResult(String? id) {
    _items.remove(id)?.cancel();
  }

  /// Stop: nothing still waiting may start afterwards.
  void clear() {
    for (final item in _items.values) {
      item.cancel();
    }
    _items.clear();
  }
}
