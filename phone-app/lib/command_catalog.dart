/// The PC command catalog, shown in the Command tab help list.
///
/// The list is meant to come from the PC itself: the phone asks for
/// `help` after connecting and renders whatever catalog the PC
/// sends (see `ResultReceived.commands` in protocol.dart), so the
/// phone can never drift from what the PC can really do.
///
/// [fallbackCatalog] is only for PCs that do not send the catalog
/// back to the phone yet. It mirrors the PC catalog wording
/// exactly (name, description, example, params) so the help list
/// still says the same thing the PC window says.
library;

/// One command the PC can run.
class CatalogEntry {
  const CatalogEntry({
    required this.name,
    required this.description,
    this.example = '',
    this.params = '',
  });

  final String name;
  final String description;
  final String example;
  final String params;

  /// The first spoken example, usable as a command to try or edit.
  /// Examples look like "next tab / পরের tab"; some have none ("—").
  String? get firstExample {
    final first = example.split('/').first.trim();
    if (first.isEmpty || first == '—' || first == '-') return null;
    return first;
  }

  static CatalogEntry? fromJson(Object? raw) {
    if (raw is String) {
      final name = raw.trim();
      return name.isEmpty ? null : CatalogEntry(name: name, description: '');
    }
    if (raw is! Map) return null;
    String text(Object? v) => v is String ? v.trim() : '';
    final name = text(raw['name'] ?? raw['command']);
    if (name.isEmpty) return null;
    return CatalogEntry(
      name: name,
      description: text(raw['description'] ?? raw['desc']),
      example: text(raw['example']),
      params: text(raw['params']),
    );
  }
}

/// Parse a catalog list sent by the PC. Unknown shapes give an
/// empty list, never a crash; duplicates keep the first entry.
List<CatalogEntry> parseCatalog(Object? raw) {
  if (raw is! List) return const [];
  final seen = <String>{};
  final entries = <CatalogEntry>[];
  for (final item in raw) {
    final entry = CatalogEntry.fromJson(item);
    if (entry != null && seen.add(entry.name)) entries.add(entry);
  }
  return entries;
}

/// Built-in copy of the PC catalog (79 commands), used only until
/// the PC sends its own list. Wording matches the PC exactly.
const List<CatalogEntry> fallbackCatalog = [
  CatalogEntry(
    name: 'open_app',
    description: 'Open an app by name',
    example: 'chrome খোলো / open notepad',
    params: 'name',
  ),
  CatalogEntry(
    name: 'open_folder',
    description: 'Open a folder',
    example: 'downloads ফোল্ডার খোলো',
    params: 'path (name or full path)',
  ),
  CatalogEntry(
    name: 'search_file',
    description: 'Search files by name',
    example: 'report.pdf খোঁজো',
    params: 'query, maxResults?',
  ),
  CatalogEntry(
    name: 'screenshot',
    description: 'Take a picture of the screen',
    example: 'স্ক্রিনশট নাও',
    params: 'format? jpeg|png, quality?, maxWidth?, monitor? all|primary',
  ),
  CatalogEntry(
    name: 'volume',
    description: 'Volume up/down/mute',
    example: 'শব্দ বাড়াও / volume 50',
    params: 'action up|down|set|mute|unmute|get, level?, amount?',
  ),
  CatalogEntry(
    name: 'sleep',
    description: 'Put the PC to sleep',
    example: 'sleep দাও',
    params: '—',
  ),
  CatalogEntry(
    name: 'lock',
    description: 'Lock the screen',
    example: 'PC lock করো',
    params: '—',
  ),
  CatalogEntry(
    name: 'unlock_info',
    description: 'Explain why unlock needs the PC',
    example: 'PC unlock করো',
    params: '—',
  ),
  CatalogEntry(
    name: 'close_app',
    description: 'Close an app by name',
    example: 'chrome বন্ধ করো',
    params: 'name',
  ),
  CatalogEntry(
    name: 'clipboard_set',
    description: 'Set clipboard text',
    example: 'clipboard-এ বসাও: Hello',
    params: 'text',
  ),
  CatalogEntry(
    name: 'clipboard_get',
    description: 'Read clipboard text',
    example: 'clipboard দেখাও',
    params: '—',
  ),
  CatalogEntry(
    name: 'open_url',
    description: 'Open a URL in the browser',
    example: 'youtube খোলো',
    params: 'url',
  ),
  CatalogEntry(
    name: 'system_info',
    description: 'Battery, disk, uptime, memory',
    example: 'ব্যাটারি কত',
    params: '—',
  ),
  CatalogEntry(
    name: 'mouse_move',
    description: 'Move the mouse',
    example: '—',
    params: 'x, y',
  ),
  CatalogEntry(
    name: 'mouse_click',
    description: 'Click the mouse',
    example: 'click 500 300',
    params: 'button? left|right|middle, x?, y?, double?',
  ),
  CatalogEntry(
    name: 'mouse_scroll',
    description: 'Scroll',
    example: 'scroll down / বামে scroll করো / মাঝখানে scroll করো',
    params:
        'amount (positive = up/right), axis? vertical|horizontal, at? center',
  ),
  CatalogEntry(
    name: 'vision_click',
    description: 'Find something on screen and click it (asks yes/no first)',
    example: 'Save button-এ click করো',
    params: 'target, button? left|right|middle, double?; then yes/no',
  ),
  CatalogEntry(
    name: 'click_path',
    description: 'Go through menus or nested options one after the other and press the last one',
    example: 'File > Save as > PNG picture',
    params: 'path (names in order), button? left|right for the last one',
  ),
  CatalogEntry(
    name: 'list_screen',
    description: 'List what can be pressed or written in now, with numbers and exact names',
    example: 'স্ক্রিনে কী কী আছে বলো',
    params: 'about? (words to look for)',
  ),
  CatalogEntry(
    name: 'draw_picture',
    description: 'Draw a picture made of lines, in Paint, in the open drawing app, or over the screen',
    example: 'একটা বিড়াল আঁকো / draw a cat in Paint',
    params:
        'what, where? screen|paint|app, svg? (only lines, on a 0-1000 grid)',
  ),
  CatalogEntry(
    name: 'saydesk_off',
    description: 'Switch SayDesk itself off: it stops everything, closes its windows and waits only to be called',
    example: 'SayDesk বন্ধ হও / SayDesk stop',
    params: '—',
  ),
  CatalogEntry(
    name: 'saydesk_on',
    description: 'Switch SayDesk on again',
    example: 'SayDesk চালু হও / open SayDesk',
    params: '—',
  ),
  CatalogEntry(
    name: 'type_text',
    description: 'Type text (Bangla included)',
    example: 'লেখো: আসসালামু আলাইকুম',
    params: 'text',
  ),
  CatalogEntry(
    name: 'key_press',
    description: 'Press a key or combo',
    example: '—',
    params: 'keys like ctrl+c, alt+tab, win',
  ),
  CatalogEntry(
    name: 'routine_list',
    description: 'List automatic routines',
    example: 'রুটিন তালিকা',
    params: '—',
  ),
  CatalogEntry(
    name: 'routine_disable',
    description: 'Turn a routine off',
    example: 'routine বন্ধ করো',
    params: 'target? (app name)',
  ),
  CatalogEntry(
    name: 'routine_enable',
    description: 'Turn a routine back on',
    example: 'routine চালু করো',
    params: 'target? (app name)',
  ),
  CatalogEntry(
    name: 'stop',
    description: 'Stop the running task',
    example: 'থামো / stop',
    params: '—',
  ),
  CatalogEntry(
    name: 'ping',
    description: 'Check the agent is alive',
    example: 'আছো কি',
    params: '—',
  ),
  CatalogEntry(
    name: 'help',
    description: 'List commands',
    example: 'help',
    params: '—',
  ),
  CatalogEntry(
    name: 'empty_recycle_bin',
    description: 'Empty the Recycle Bin (permanent)',
    example: 'Recycle Bin clear করো',
    params: '—',
  ),
  CatalogEntry(
    name: 'disk_space',
    description: 'Free space on each drive',
    example: 'disk-এ কত জায়গা খালি',
    params: '—',
  ),
  CatalogEntry(
    name: 'battery_status',
    description: 'Battery percent and charging state',
    example: 'battery কত',
    params: '—',
  ),
  CatalogEntry(
    name: 'restart_pc',
    description: 'Restart the PC',
    example: 'PC restart করো',
    params: '—',
  ),
  CatalogEntry(
    name: 'shutdown_pc',
    description: 'Shut down the PC',
    example: 'PC shutdown করো',
    params: '—',
  ),
  CatalogEntry(
    name: 'show_desktop',
    description: 'Minimize all windows / show desktop',
    example: 'সব minimize করো',
    params: '—',
  ),
  CatalogEntry(
    name: 'open_task_manager',
    description: 'Open Task Manager',
    example: 'task manager খোলো',
    params: '—',
  ),
  CatalogEntry(
    name: 'open_settings',
    description: 'Open Windows Settings',
    example: 'settings খোলো',
    params: '—',
  ),
  CatalogEntry(
    name: 'brightness',
    description: 'Screen brightness up/down/set',
    example: 'brightness বাড়াও',
    params: 'action up|down|set|get, level?, amount?',
  ),
  CatalogEntry(
    name: 'media_control',
    description: 'Media play/pause, next, previous',
    example: 'গান চালাও / পরের গান',
    params: 'action play_pause|next|previous',
  ),
  CatalogEntry(
    name: 'create_folder',
    description: 'Create a folder (in home, or at a path)',
    example: 'folder বানাও: Reports',
    params: 'name, parent?',
  ),
  CatalogEntry(
    name: 'empty_temp_files',
    description: 'Delete your own temp files, report size freed',
    example: 'temp files clear করো',
    params: '—',
  ),
  CatalogEntry(
    name: 'wifi_status',
    description: 'Wi-Fi connection status',
    example: 'wifi status',
    params: '—',
  ),
  CatalogEntry(
    name: 'wifi_control',
    description: 'Turn Wi-Fi on/off',
    example: 'wifi বন্ধ করো',
    params: 'action on|off',
  ),
  CatalogEntry(
    name: 'dark_mode',
    description: 'Windows dark mode on/off/toggle',
    example: 'dark mode চালু করো',
    params: 'action on|off|toggle',
  ),
  CatalogEntry(
    name: 'zip_path',
    description: 'Zip a file/folder at an explicit path',
    example: 'zip করো report.pdf',
    params: 'path',
  ),
  CatalogEntry(
    name: 'rename_path',
    description: 'Rename a file/folder at an explicit path',
    example: 'rename report.pdf to final.pdf',
    params: 'path, newName',
  ),
  CatalogEntry(
    name: 'timer_set',
    description: 'Set a timer or reminder that notifies when it finishes',
    example: 'set a timer for 10 minutes / ১০ মিনিটের timer দাও / remind me in 5 minutes to drink water',
    params: 'seconds, text? (reminder label)',
  ),
  CatalogEntry(
    name: 'timer_list',
    description: 'List running timers and reminders',
    example: 'timer list / কী কী timer আছে',
    params: '—',
  ),
  CatalogEntry(
    name: 'timer_cancel',
    description: 'Cancel a timer (all of them, or one by id)',
    example: 'cancel timer / timer বন্ধ করো',
    params: 'id?',
  ),
  CatalogEntry(
    name: 'next_tab',
    description: 'Switch to the next tab',
    example: 'next tab / পরের tab',
    params: '—',
  ),
  CatalogEntry(
    name: 'previous_tab',
    description: 'Switch to the previous tab',
    example: 'previous tab / আগের tab',
    params: '—',
  ),
  CatalogEntry(
    name: 'new_tab',
    description: 'Open a new tab',
    example: 'new tab / নতুন tab খোলো',
    params: '—',
  ),
  CatalogEntry(
    name: 'close_tab',
    description: 'Close the current tab',
    example: 'close tab / tab বন্ধ করো',
    params: '—',
  ),
  CatalogEntry(
    name: 'zoom_in',
    description: 'Zoom in',
    example: 'zoom in / zoom বাড়াও',
    params: '—',
  ),
  CatalogEntry(
    name: 'zoom_out',
    description: 'Zoom out',
    example: 'zoom out / zoom কমাও',
    params: '—',
  ),
  CatalogEntry(
    name: 'zoom_reset',
    description: 'Reset zoom to 100%',
    example: 'zoom reset',
    params: '—',
  ),
  CatalogEntry(
    name: 'bold_selection',
    description: 'Bold the selected text',
    example: 'bold করো / make it bold',
    params: '—',
  ),
  CatalogEntry(
    name: 'italic_selection',
    description: 'Italicize the selected text',
    example: 'italic করো',
    params: '—',
  ),
  CatalogEntry(
    name: 'underline_selection',
    description: 'Underline the selected text',
    example: 'underline করো',
    params: '—',
  ),
  CatalogEntry(
    name: 'select_all',
    description: 'Select all',
    example: 'select all / সব select করো',
    params: '—',
  ),
  CatalogEntry(
    name: 'copy',
    description: 'Copy the selection',
    example: 'copy করো',
    params: '—',
  ),
  CatalogEntry(
    name: 'paste',
    description: 'Paste',
    example: 'paste করো',
    params: '—',
  ),
  CatalogEntry(
    name: 'cut',
    description: 'Cut the selection',
    example: 'cut করো',
    params: '—',
  ),
  CatalogEntry(
    name: 'redo',
    description: 'Redo (Ctrl+Y)',
    example: 'redo করো',
    params: '—',
  ),
  CatalogEntry(
    name: 'find_in_page',
    description: 'Find in the current page/app',
    example: 'find in page / page-এ খোঁজো',
    params: 'query?',
  ),
  CatalogEntry(
    name: 'refresh_page',
    description: 'Refresh the current page',
    example: 'refresh করো / reload',
    params: '—',
  ),
  CatalogEntry(
    name: 'browser_back',
    description: 'Go back',
    example: 'go back / আগের page-এ যাও',
    params: '—',
  ),
  CatalogEntry(
    name: 'browser_forward',
    description: 'Go forward',
    example: 'go forward / পরের page-এ যাও',
    params: '—',
  ),
  CatalogEntry(
    name: 'minimize_window',
    description: 'Minimize the current window',
    example: 'minimize করো',
    params: '—',
  ),
  CatalogEntry(
    name: 'maximize_window',
    description: 'Maximize the current window',
    example: 'maximize করো',
    params: '—',
  ),
  CatalogEntry(
    name: 'task_view',
    description: 'Show Task View (all open windows)',
    example: 'task view / সব window দেখাও',
    params: '—',
  ),
  CatalogEntry(
    name: 'screenshot_to_clipboard',
    description: 'Copy a screenshot of the screen to the clipboard',
    example: 'screenshot clipboard-এ নাও / copy screenshot',
    params: '—',
  ),
  CatalogEntry(
    name: 'undo_last',
    description: 'Undo the last reversible SayDesk file action (rename, zip, created folder/file, move); otherwise presses Ctrl+Z in the current app',
    example: 'undo / আগের কাজটা ফেরত নাও',
    params: '—',
  ),
  CatalogEntry(
    name: 'usage_status',
    description: 'Commands and live sessions used today',
    example: 'usage / আজ কতবার ব্যবহার হলো',
    params: '—',
  ),
  CatalogEntry(
    name: 'screen_record',
    description: 'Record the screen to a video file on this PC (needs ffmpeg; max 60 seconds)',
    example: 'record 5 / ৫ সেকেন্ড record করো / stop recording',
    params: 'seconds?, action? start|stop',
  ),
  CatalogEntry(
    name: 'repeat_last',
    description: 'Do the last scroll, volume or zoom again (or the other way)',
    example: 'আরেকটু / a little more / আবার / less',
    params: 'direction? more|less',
  ),
  CatalogEntry(
    name: 'demo',
    description:
        'Try a demo: a sample plan is shown, nothing is done and no AI is used',
    example: 'demo / try demo / demo দেখাও',
    params: '—',
  ),
  CatalogEntry(
    name: 'send_file',
    description: 'Send a file from the PC to your phone',
    example: 'send the latest pdf to my phone / শেষ ছবিটা ফোনে পাঠাও',
    params: 'query (name, kind or "latest"), path?',
  ),
];

/// The same descriptions in Bangla, for every PC app version.
const Map<String, String> catalogInBangla = {
  'open_app': 'নাম বলে app খোলা',
  'open_folder': 'Folder খোলা',
  'search_file': 'নাম দিয়ে file খোঁজা',
  'screenshot': 'Screen-এর ছবি তোলা',
  'volume': 'Volume বাড়ানো, কমানো, mute',
  'sleep': 'PC ঘুম পাড়ানো',
  'lock': 'PC lock করা',
  'unlock_info': 'Phone থেকে কেন unlock হয় না',
  'close_app': 'নাম বলে app বন্ধ করা',
  'clipboard_set': 'কোনো লেখা copy করে রাখা',
  'clipboard_get': 'কী copy করা আছে দেখা',
  'open_url': 'Browser-এ website খোলা',
  'system_info': 'Battery, disk, memory, PC কতক্ষণ চালু',
  'mouse_move': 'Mouse সরানো',
  'mouse_click': 'Click করা',
  'mouse_scroll': 'Scroll করা',
  'vision_click': 'Screen-এ খুঁজে click করা (মোছা, পাঠানো বা টাকার ব্যাপার হলে আগে জিজ্ঞেস করে)',
  'click_path': 'Menu-র ভেতরে ধাপে ধাপে গিয়ে শেষটায় click করা',
  'list_screen': 'Screen-এ এখন কী কী চাপা যায়, নাম আর number-সহ বলা',
  'draw_picture': 'Paint-এ বা screen-এর উপরে ছবি আঁকা',
  'saydesk_off': 'SayDesk পুরো বন্ধ করা',
  'saydesk_on': 'SayDesk আবার চালু করা',
  'type_text': 'লিখে দেওয়া, বাংলাও',
  'key_press': 'Key চাপা, যেমন Ctrl+C',
  'routine_list': 'নিজে নিজে চলা কাজের list',
  'routine_disable': 'নিজে নিজে চলা কাজ বন্ধ করা',
  'routine_enable': 'নিজে নিজে চলা কাজ আবার চালু করা',
  'stop': 'চলতে থাকা কাজ থামানো',
  'ping': 'PC সাড়া দিচ্ছে কিনা দেখা',
  'help': 'সব command দেখা',
  'empty_recycle_bin': 'Recycle Bin খালি করা (আর ফেরানো যায় না)',
  'disk_space': 'কোন drive-এ কত জায়গা খালি',
  'battery_status': 'Battery কত, charge হচ্ছে কিনা',
  'restart_pc': 'PC restart দেওয়া',
  'shutdown_pc': 'PC shut down করা',
  'show_desktop': 'সব window নামিয়ে desktop দেখা',
  'open_task_manager': 'Task Manager খোলা',
  'open_settings': 'Windows Settings খোলা',
  'brightness': 'Brightness বাড়ানো, কমানো',
  'media_control': 'গান চালানো, থামানো, পরেরটা, আগেরটা',
  'create_folder': 'নতুন folder বানানো',
  'empty_temp_files': 'Temporary file মুছে জায়গা খালি করা',
  'wifi_status': 'Wi-Fi connect আছে কিনা দেখা',
  'wifi_control': 'Wi-Fi চালু বা বন্ধ করা',
  'dark_mode': 'Dark mode চালু বা বন্ধ করা',
  'zip_path': 'File বা folder zip করা',
  'rename_path': 'File বা folder-এর নাম বদলানো',
  'timer_set': 'Timer দেওয়া, কিছু মনে করিয়ে দেওয়া',
  'timer_list': 'কী কী timer চলছে দেখা',
  'timer_cancel': 'Timer বাদ দেওয়া',
  'next_tab': 'পরের tab-এ যাওয়া',
  'previous_tab': 'আগের tab-এ যাওয়া',
  'new_tab': 'নতুন tab খোলা',
  'close_tab': 'এই tab বন্ধ করা',
  'zoom_in': 'Zoom বাড়ানো',
  'zoom_out': 'Zoom কমানো',
  'zoom_reset': 'Zoom আবার 100% করা',
  'bold_selection': 'Select করা লেখা bold করা',
  'italic_selection': 'Select করা লেখা italic করা',
  'underline_selection': 'Select করা লেখার নিচে দাগ দেওয়া',
  'select_all': 'সব select করা',
  'copy': 'Copy করা',
  'paste': 'Paste করা',
  'cut': 'Cut করা',
  'redo': 'আবার করা (Ctrl+Y)',
  'find_in_page': 'এই page-এ কিছু খোঁজা',
  'refresh_page': 'Page refresh করা',
  'browser_back': 'আগের page-এ যাওয়া',
  'browser_forward': 'পরের page-এ যাওয়া',
  'minimize_window': 'Window minimize করা',
  'maximize_window': 'Window বড় করা',
  'task_view': 'সব খোলা window একসাথে দেখা',
  'screenshot_to_clipboard': 'Screen-এর ছবি copy করা',
  'undo_last': 'SayDesk শেষ যা করেছে ফেরত নেওয়া',
  'usage_status': 'আজকে কতবার ব্যবহার হলো',
  'screen_record': 'Screen-এর video করা',
  'repeat_last': 'আগেরটা আরেকটু করা',
  'demo': 'নমুনা কাজ দেখা',
  'send_file': 'PC থেকে file phone-এ আনা',
};
