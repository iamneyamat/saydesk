# SayDesk — Phone App

Phone থেকে Bangla বা English command দিয়ে দূরের Windows PC-তে কাজ করার app।
PC-র live screen phone-এ দেখা যায়, ছবিতে tap করে PC-তে click পাঠানো যায়,
আর বড় লাল Stop button সবসময় screen-এ থাকে।

এটা v1.1.0। UI English-only (সহজ English); voice command বাংলা /
Banglish / English — তিনটাই চলবে।

**Floating button + voice (v2):** Settings → "Floating button & voice"
থেকে setup। ছোট button অন্য app-এর উপর ভাসবে, tap করে PC-র সঙ্গে
কথা বলা যাবে (Gemini Live session PC-তে চলে, key phone-এ আসে না)।
Always listening চালু করলে কথা শুনলেই session নিজে শুরু হবে —
wake word এখনো নেই, সেটা app-এর ভেতরে সৎভাবে লেখা আছে।
Protocol আর সীমা: [OVERLAY-VOICE.md](OVERLAY-VOICE.md)।

## এখন যা যা চলে

- PC-র সঙ্গে pairing: QR code scan করে, অথবা নিজে IP address আর pairing code বসিয়ে
- লিখে command পাঠানো
- কথা বলে command দেওয়া (mic button; কথা লেখা হয়ে আসে, দেখে তারপর পাঠান চাপতে হয়)
- Quick button: Screenshot, Volume কমান/বাড়ান, Mute, PC Lock, PC Sleep
- Live screen: PC থেকে ছবি আসে, প্রতি সেকেন্ডে 1, 2 বা 5টা ছবি বেছে নেওয়া যায়
- Live screen-এ tap করলে PC-তে click যায়, চেপে ধরে রাখলে right click যায়
- বড় Stop button সব tab-এ সবসময় দেখা যায়
- PC-র অবস্থা উপরে দেখায়: connected আছে / নেই / PC Sleep-এ আছে / Lock করা আছে
- Connection কেটে গেলে নিজে নিজে আবার connect করার চেষ্টা করে
- পুরো UI সহজ English-এ; mic-এর ভাষা (Bangla/English) Command tab থেকে বদলানো যায়

## এখন যা চলে না (সৎ কথা)

- **Relay এখনো তৈরি হয়নি।** তাই আপাতত phone আর PC একই Wi-Fi-তে থাকলেই
  সরাসরি connect হবে। বাইরে থেকে (অন্য network থেকে) এখন চলবে না।
  Relay তৈরি হলে app-এর ভেতরে তার জায়গা আগে থেকেই রাখা আছে।
- PC Sleep-এ গেলে phone থেকে জাগানো যায় না এখনো। PC জাগলে app নিজে
  নিজে আবার connect হয়ে যাবে।
- Command বুঝে কাজ করাটা PC agent-এর দায়িত্ব। Phone শুধু command পাঠায়
  আর PC-র জবাব দেখায়।

## APK build করা (GitHub Actions দিয়ে)

Laptop-এ Android setup না থাকলেও সমস্যা নেই, build GitHub-এই হবে।
খরচ শূন্য, GitHub-এর free Actions-এই চলে।

1. এই project-টা GitHub-এ push করুন।
2. GitHub-এ repository খুলে **Actions** tab-এ যান।
3. **Phone app APK** নামের workflow-টা চলবে নিজে নিজেই (phone-app folder-এ
   বদল push করলেই)। নিজে চালাতে চাইলে workflow-তে ঢুকে **Run workflow** চাপুন।
4. Build শেষ হলে (সবুজ টিক এলে) ওই run-এর নিচে **Artifacts** অংশে
   `remote-pc-agent-apk` পাবেন। ওটা download করুন, ভেতরে APK file আছে।

Build-এর আগে Actions নিজেই code যাচাই (analyze) আর test চালায়।
কিছু ভাঙা থাকলে build থেমে যাবে, ভাঙা APK আসবে না।

## Phone-এ install করা

1. APK file-টা phone-এ নিন (download করেই, বা cable দিয়ে)।
2. File-টাতে tap করুন। Android জিজ্ঞেস করতে পারে অজানা জায়গা থেকে
   install করার permission — এই app-এর জন্য allow করুন।
3. Install হয়ে গেলে **SayDesk** নামে app দেখা যাবে।

একটা কথা: এই APK debug key দিয়ে sign করা, নিজের phone-এ test করার জন্য
ঠিক আছে। Play Store-এ দেওয়ার সময় নিজের signing key লাগবে, সেটা পরের ধাপ।

## Permission যা যা লাগতে পারে

- **Camera** — শুধু pairing QR code scan করার সময় চাইবে। Permission না দিলেও
  নিজে IP আর code বসিয়ে connect করা যাবে।
- **Mic (microphone)** — কথা বলে command দেওয়ার সময় চাইবে। না দিলে লিখে
  command পাঠানো যাবে।
- Internet permission app-এর ভেতরেই দেওয়া আছে, আলাদা করে চাইবে না।

## Test করার ধাপ

1. PC-তে SayDesk (PC side) চালু করুন। সেখানে QR code আর pairing
   code দেখাবে, সঙ্গে PC-র IP address।
2. Phone আর PC একই Wi-Fi-তে আছে কিনা দেখুন।
3. Phone app খুলুন। QR code scan করুন, না হলে IP address আর pairing code
   নিজে বসিয়ে **Connect করুন** চাপুন।
4. উপরে সবুজ **Connected আছে** দেখালে বুঝবেন হয়ে গেছে।
5. **Screenshot** button চাপুন, তারপর **Live screen** tab-এ গিয়ে PC-র ছবি দেখুন।
6. Live চালু করে ছবিতে tap করে দেখুন PC-তে click যায় কিনা।
7. Command লিখে বা mic button চেপে কথা বলে পাঠিয়ে দেখুন।
8. **Stop** button চেপে দেখুন PC কাজ বন্ধ করে কিনা।
9. Wi-Fi বন্ধ করে আবার চালু করে দেখুন, app নিজে নিজে আবার connect হয় কিনা।

কিছু না চললে app কী বলছে সেটা পড়ুন, বেশির ভাগ সময় কারণটা ওখানেই লেখা থাকে:
PC চালু আছে কিনা, একই Wi-Fi কিনা, IP ঠিক কিনা, code মিলেছে কিনা।

## PC agent-এর সঙ্গে কথা বলার নিয়ম (protocol)

সব message JSON, WebSocket দিয়ে যায়। PC agent default port **8765**-এ শুনবে।
Phone connect করে `ws://<PC-র IP>:8765` ঠিকানায়।

Pairing QR code-এর ভেতরে থাকবে:

```json
{"app":"remote-pc-agent","host":"192.168.0.130","port":8765,"code":"123456","pcName":"Bashar PC"}
```

Phone থেকে PC-তে:

| Message | মানে |
|---|---|
| `{"type":"hello","app":"remote-pc-agent","role":"phone","version":"1.0.0","pairingCode":"123456"}` | Connect হওয়ার পর প্রথম message, pairing code সহ |
| `{"type":"command","id":"p1","text":"Chrome খুলে YouTube চালাও"}` | লেখা বা কথা থেকে আসা command |
| `{"type":"action","id":"p2","action":"screenshot"}` | Quick button-এর কাজ: `screenshot`, `sleep`, `lock`, `volume_up`, `volume_down`, `volume_mute`, `stop` |
| `{"type":"action","id":"p3","action":"click","x":0.5,"y":0.5,"button":"left"}` | Live screen-এ tap; x, y হলো screen-এর 0 থেকে 1 অংশ, button `left` বা `right` |
| `{"type":"stream","enabled":true,"fps":2}` | Live ছবি চালু/বন্ধ, প্রতি সেকেন্ডে কয়টা ছবি |
| `{"type":"ping","id":"p4"}` | Connection বেঁচে আছে কিনা দেখা |

PC থেকে phone-এ:

| Message | মানে |
|---|---|
| `{"type":"hello_ack","pcName":"Bashar PC","state":"awake"}` | Pairing ঠিক আছে, connected |
| `{"type":"auth_error","message":"..."}` | Pairing code মেলেনি |
| `{"type":"status","state":"sleeping"}` | PC-র অবস্থা: `awake`, `sleeping`, `locked` |
| `{"type":"frame","format":"jpeg","width":1920,"height":1080,"data":"base64 ছবি"}` | PC screen-এর একটা ছবি |
| `{"type":"result","id":"p1","ok":true,"message":"হয়ে গেছে"}` | Command বা action-এর জবাব |
| `{"type":"pong","id":"p4"}` | Ping-এর জবাব |

## Code কোথায় কী আছে

- `lib/protocol.dart` — message-এর নিয়ম, pairing তথ্য, QR পড়া
- `lib/connection/` — PC পর্যন্ত পৌঁছানোর পথ। `direct_ws_connection.dart`
  আসলেই চলে (একই Wi-Fi); `relay_connection.dart` relay-র জায়গা, এখনো তৈরি নয়
- `lib/services/voice_service.dart` — কথা শোনা (phone-এর speech recognition)
- `lib/state/app_controller.dart` — connection, অবস্থা, log, সব এক জায়গায়
- `lib/screens/` — pairing, QR scan, command, live screen, setting
- `lib/l10n/strings.dart` — Bangla আর English সব লেখা এক জায়গায়
- `test/` — protocol, ভাষা আর আসল WebSocket connection-এর test

Package মাত্র চারটা, version pin করা: `web_socket_channel` (connection),
`mobile_scanner` (QR scan), `speech_to_text` (কথা শোনা),
`shared_preferences` (ভাষা আর pairing মনে রাখা)।
