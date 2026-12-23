# Feature parity — Skydive vs Mikuda vs Opensky vs SayDesk

লেখা: ২০ ডিসেম্বর ২০২৬, ওই দিনই শেষবার হালনাগাদ। বাইরের তথ্য ওই তারিখে
primary source পড়ে নেওয়া: OpenAI-র নিজের Skydive announcement, Mikuda আর
Opensky-র আসল GitHub README। SayDesk-এর দিকটা code পড়ে যাচাই করা
(`windows-agent-rust/crates/`, `phone-app/`, `docs/BRAIN.md`)।

**সৎ সীমা আগে:** SayDesk কলামে "আছে" মানে code-এ আছে আর unit test পাস
করেছে — আসল PC/phone-এ হাতে পরীক্ষা করে verified, সেটা এই doc দাবি করে
না। সেই পরীক্ষাটা এখনো বাকি, আর সেটাই আসল gate। Skydive closed product,
তাই ওর কলামে "—" মানে "official doc-এ পাইনি", "নেই বলে প্রমাণিত" না।
Mikuda নিজেই beta বলছে, অনেক অংশ "built but not tried enough" [2]।
Opensky তখন 0.9.6 [3]।

চিহ্ন: ✓ আছে · ◐ আংশিক/early · — নেই বা doc-এ পাইনি

## মূল টেবিল

| Feature | Skydive | Mikuda | Opensky | SayDesk | অবস্থা / কেন |
|---|---|---|---|---|---|
| Voice + text, একই session-এ বদলানো | ✓ [1] | ✓ [2] | ✓ [3] | ✓ desk mic/type + phone mic/type, একই brain | আছে |
| Screen দেখে click/type/scroll, app-এর পর app | ✓ [1] | ✓ [2] | ✓ [3] | ✓ live voice: নাম ধরে Windows-এর নিজের তালিকা (UI Automation) থেকে সঙ্গে সঙ্গে click/scroll/type/drag; লম্বা কাজে brain loop: screenshot → এক action → verify, সর্বোচ্চ 60 step | আছে |
| Live video stream model-এর কাছে (screenshot loop না) | ✓ পুরো desktop live video + voice audio-token stream [1] | ◐ শুধু Gemini Live-এ task চলার সময় video; বাকি সময় ছবি+text [2] | ◐ Gemini Live/OpenAI Realtime-এ stream, screen change ~1s পরপর check [3] | ◐ কথা বলার সময় Gemini Live screen দেখে, বদল হলে সেকেন্ডে সর্বোচ্চ ১টা ছবি (desk + phone voice)। ধাপে ধাপে কাজ (brain loop) এখনো screenshot-ভিত্তিক | আংশিক। পুরো live-video brain provider-এর model-এর ওপর নির্ভর; Skydive-মানের গতি (17–26× দাবি [1]) নিজেদের হাতে নেই |
| মাঝপথে direction বদল / pause | ✓ [1] | — doc-এ পাইনি | ◐ live conversation-এ screen বদল ধরতে পারে [3] | ✓ brain loop pause/resume, মাঝপথে নতুন goal দিলে redirect; live voice-এ barge-in | আছে। চলমান click-এর ঠিক মাঝখানে বদলানো যায় না, step শেষে বদলায় |
| On-screen annotation: circle/label, "কোথায় click করব দেখাও" | ✓ overlay text/drawing [1] | — doc-এ পাইনি | ✓ point to button, `label Hello`, `show numbers` + `click 2` [3] | ✓ vision_click-এর show mode: mark এঁকে দেখায়, click করে না | আছে |
| Built-in command, AI ছাড়া, offline | — doc-এ পাইনি | ✓ English+Bangla ("open calculator", "zip these", timer) [2] | ✓ `open downloads`, `scroll down`, `next tab`, `zoom in`, `bold the selection`, `record 3`, `screenshot`→clipboard [3] | ✓ 73-command catalog (catalog.rs, test-এ count বাঁধা), Bangla/Banglish parser; next tab, zoom, bold, screenshot, screen record সবই আছে | আছে |
| Screen record built-in | — doc-এ পাইনি | — doc-এ পাইনি | ✓ `record 3` (WebM) [3] | ✓ `record 5` / "৫ সেকেন্ড record করো", সর্বোচ্চ 60 সেকেন্ড, Videos/Desktop-এ timestamp নামে MP4, "stop recording" বললে থামে | আছে, শর্তসহ: PC-তে ffmpeg লাগবে, না থাকলে error-এ নাম ধরে বলে দেয় কী install করতে হবে (`winget install Gyan.FFmpeg`)। Sound record হয় না। শুরুতে private screen থাকলে record শুরুই হয় না |
| Follow-up: "a little more / আরেকটু / আবার / less" | — doc-এ পাইনি | — doc-এ পাইনি | ✓ "a little more" জাতীয় follow-up [3] | ✓ শেষ scroll/volume/zoom আবার হয়, "less/একটু কম" বললে উল্টো দিকে; 2 মিনিটের window | আছে। Window পেরিয়ে গেলে বা repeat করার মতো কিছু না থাকলে সৎভাবে বলে দেয়, আন্দাজে কিছু করে না |
| Local speech-to-text (voice PC ছাড়ে না) | — voice সরাসরি model-এ [1] | ✓ Whisper on-PC; Bangla-র জন্য Sarvam বেছে নিলে voice বাইরে যায় [2] | ✓ Mac/Windows-এ default on-PC; Linux-এ নিজে Whisper যোগ করতে হয় [3] | ◐ Gemini Live না থাকলে phone নিজের speech recognition আর PC Windows dictation ব্যবহার করে; নিজস্ব Whisper নেই | **নেই, কারণসহ।** Whisper ভারী (Mikuda-র voice pack 564 MB [2]), Bangla মান পরীক্ষা হয়নি। Privacy/offline-এর জন্য মূল্য আছে, কিন্তু ছোট কাজ না — পরে |
| Wake word ("Hey …") | — shortcut/icon দিয়ে শুরু [1] | ✓ "Hey Mikuda" [2] | ◐ demo-তে শোনা যায়, README-তে feature হিসেবে দাবি নেই [3] | — নেই। Phone overlay always-listening, desk-এ hotkey | **নেই, কারণসহ।** Ready wake-word model-এর licence আটকায়, custom model train করা বাকি; desk-এ always-listening mic privacy প্রশ্নও। আগের dead `wake_phrase` setting সরিয়ে দেওয়া হয়েছে — এখন শুধু পুরনো config-এ থাকলে সেটা পড়ে রেখে দেওয়া হয়, কোনো listener নেই |
| Push-to-talk / global hotkey, নিজে বদলানো যায় | ✓ shortcut আছে [1] | ✓ Ctrl+Space tap বা hold [2] | ✓ Ctrl+Space, Settings-এ rebind [3] | ✓ configurable hotkey: tap করলে শুরু/বন্ধ, চেপে ধরে বললে ছাড়ার পর উত্তর দিয়ে নিজে থামে | আছে (২২ ডিসেম্বর)। Keyboard hook লাগেনি, শুধু ওই key ছাড়া হলো কিনা দেখা হয় |
| Floating bar / ছোট overlay UI, tray | ✓ dock/taskbar icon + overlay [1] | ◐ app window (WebView2) [2] | ✓ draggable bar, tray/menu-bar, Esc দিয়ে hide [3] | ✓ FloatingBar always-on-top, position মনে রাখে, tray; phone-এ floating bubble | আছে |
| নিজের আলাদা pointer (user mouse নাড়ালেও কাজ চলে) | ◐ user input priority পায়, mouse নাড়ালে takeover [1] | ✗ উল্টোটা: mouse ছুঁলেই pause [2] | ✓ নিজের blue pointer; typing agent থামায় [3] | ◐ একটাই আসল mouse, কিন্তু user mouse/typing শুরু করলে brain pause হয় (input guard) | আংশিক। সত্যিকারের background pointer (Opensky পথ) নেই; pause-on-user-input আছে, যাতে ভুল জায়গায় click না পড়ে |
| Risky কাজের আগে confirmation (delete/send/pay) | ✓ pause করে review [1] | ✓ delete/pay/send user-এর নিজের click/key পর্যন্ত অপেক্ষা [2] | ✓ Allow চায়; pay/delete-এ click/key বাধ্যতামূলক [3] | ✓ gated catalog + risky-click শব্দ ধরে code-এ gate, desk+phone দুই জায়গায় | আছে |
| মুখে "allow / yes / হ্যাঁ" বলে confirmation দেওয়া | — doc-এ পাইনি | — doc-এ পাইনি | — doc-এ পাইনি (click/key বাধ্যতামূলক [3]) | ✓ live voice চলার সময় ছোট করে "allow", "yes", "হ্যাঁ", "না", "cancel" বললেই হয়; click/tap-ও চলে | আছে, সীমাসহ: শুধু পুরো ছোট উত্তরটাই গণনা হয়, লম্বা বাক্যের ভেতরের "yes" না। Live session না চললে মুখে বলা যায় না। চুপ থাকলে আগের মতোই timeout-এ "না" |
| কতটা স্বাধীনতা দেবে, সেই permission level বাছাই | — doc-এ পাইনি | ✓ chat-এর নিচে "how much Mikuda may do" বাছাই [2] | ✓ ask-before level: শুধু দরকারে / প্রতিটা click / কখনো না [3] | ✓ autonomy level Settings-এ বাছাই করা যায়, প্রতিটা action-এ জিজ্ঞেস করার level-ও আছে | আছে |
| Stop: Esc দুবার / stop button / মুখে "stop" | ✓ stop button, Esc×2, shortcut [1] | ✓ Esc×2 [2] | ✓ Stop button/বলা, Esc, Esc×2-এ bar hide [3] | ✓ stop command (Bangla "থামো"সহ), Esc×2, stop button; recording চললেও stop-এ থামে | আছে। Esc অন্য app থেকে ছিনিয়ে নেওয়া হয় না |
| "Undo" বললেই আগের কাজ ফেরত | — doc-এ পাইনি | ✓ "say undo" [2] | — doc-এ পাইনি | ✓ নিজের করা reversible file কাজ (rename, zip, তৈরি folder/file, move) ফেরত আনে; বাকি ক্ষেত্রে Ctrl+Z | আছে, সীমাসহ: click/type/send জাতীয় কাজের undo সাধারণভাবে সম্ভব না, সেটা message-এ পরিষ্কার বলা হয় |
| Timer / reminder built-in | — doc-এ পাইনি | ✓ "set a timer for 10 minutes" AI ছাড়া [2] | — local command তালিকায় পাইনি [3] | ✓ timer set/list/cancel, Bangla-তেও ("১০ মিনিটের timer দাও") | আছে |
| Repeat কাজ save করে আবার চালানো (workflow/recipe) | — doc-এ পাইনি | — doc-এ পাইনি | ✓ workflow save, parameter বদলে ("what to find each time") [3] | ✓ recipe: সফল 2+ step নিজে save, পরে API ছাড়া replay, প্রথমবার জিজ্ঞেস করে; parameter (নাম/শব্দ) বদলে replay-ও হয় | আছে |
| Recipe শেষে নিজে যাচাই (expect assertion) | — doc-এ পাইনি | — doc-এ পাইনি | — doc-এ পাইনি | ✓ recipe-তে expect থাকলে replay শেষে window title/clipboard-এর সঙ্গে মিলিয়ে দেখে; না মিললে recipe বন্ধ করে সৎভাবে জানায় | আছে, সীমাসহ: OCR নেই, তাই screen-এর লেখা পড়ে যাচাই হয় না — শুধু window title আর clipboard। যাচাই করাই না গেলে "could not verify" বলে, সফল বলে চালায় না |
| Routine শেখা (অভ্যাস দেখে নিজে প্রস্তাব) | — | — | — | ✓ ≥3 দিনের অভ্যাস, 90-min window, প্রস্তাব + scheduler | **আমাদের এগিয়ে থাকা জায়গা** — তিনজনের কারো doc-এই নেই |
| Custom instructions (স্থায়ী নিয়ম) | ✓ Settings-এ custom instructions + memory reset (secondary source [4]) | — doc-এ পাইনি | — README-তে পাইনি | ✓ Settings-এ text box, brain prompt-এ যোগ হয় | আছে |
| Mouse/cursor speed বাছাই | ✓ slow/fast [1] | — doc-এ পাইনি | ◐ speed settings-এর উল্লেখ screenshot caption-এ [3] | ✓ mouse speed বাছাই, click-এর আগে pointer ধীরে গিয়ে পৌঁছায় | আছে |
| Model speed tier (Default/Fastest) | ✓ Pro 500-এ Fastest, বেশি allowance খরচ [1] | — | ◐ ChatGPT Fast mode-এ pause কমে [3] | ◐ brain routing strongest-first, নিজে tier বাছাই নেই | আংশিক। Provider-এর tier আমাদের হাতে না |
| Provider বাছাই: ChatGPT plan (SIWC/Codex) | ✓ নিজেরই ChatGPT Pro/Business Premium [1] | ✓ Codex দিয়ে [2] | ✓ sign-in, fail হলে API billing-এ নিজে যায় না [3] | ✓ ChatGPT sign-in | আছে |
| Claude (Code / API key) | — OpenAI model-ই [1] | ✓ Claude Code (সবচেয়ে বেশি পরীক্ষিত) বা API key [2] | ◐ সরাসরি Claude নেই; OpenRouter/TrustedRouter হয়ে [3] | ✓ Claude Code detect + plan, Claude API key | আছে। Subscription login app-এর ভেতরে বসানো হয় না — আপনি নিজে Claude Code-এ sign in করেন |
| Gemini Live (নিজের key) | — | ✓ Live, task-এ video পায় [2] | ✓ Live conversation, voice+screen stream [3] | ✓ Gemini Live desk+phone, key PC-তে থাকে | আছে |
| অন্য API provider (OpenRouter/DeepSeek/…) | — | ◐ OpenRouter, OpenAI, DeepSeek, নিজের server — "new and early" [2] | ✓ OpenAI, Google, OpenRouter, Vercel, DeepSeek, TrustedRouter [3] | ✓ generic OpenAI-compatible provider: নিজের endpoint + key + model দিলেই OpenRouter/DeepSeek/নিজের server সব চলে; Settings-এ test করে দেখাও যায় | আছে |
| নিজের server (Ollama/LM Studio/vLLM) | — | ◐ নিজের server, early [2] | ✓ OpenAI-API বলা যেকোনো server, model list নিজে জিজ্ঞেস করে [3] | ✓ Ollama detect + model list + এক click-এ model pull; generic endpoint দিয়ে বাকি server-ও | আছে |
| পুরো local model, এক click-এ download, offline brain | — | ◐ Settings থেকে এক click, early [2] | ✓ "Keep it on this PC": Qwen3-VL 2B + speech, 1.9 GB একবার [3] | ◐ Ollama থাকলে local planner, app থেকেই model pull হয়; app-এর সঙ্গে bundled model নেই | আংশিক। 1–2 GB bundled download, Bangla মান, দুর্বল PC-তে গতি — এগুলো যাচাই না করে bundle করা ঠিক হবে না। Ollama পথটা আছে |
| Private mode (সব cloud বন্ধ এক switch-এ) | ◐ screen/audio store করে না বলে দাবি [1]; local mode নেই | ✓ private mode সব cloud block করে [2] | ◐ local পথ বেছে নিলে সব on-PC [3] | ✓ এক switch: cloud brain বন্ধ, শুধু catalog + recipe + on-PC brain | আছে |
| Sensitive screen masking (password/banking ঢেকে রাখা) | ◐ safety check real-time block করে [1]; masking-এর কথা নেই | — doc-এ পাইনি | — README-তে পাইনি | ✓ password field, sensitive app/window, lock screen — fail-closed, masked ছবি provider-এ যায়ই না | **আমাদের এগিয়ে থাকা জায়গা** |
| নিজে বেছে দেওয়া app কখনো capture না করা | — doc-এ পাইনি | — doc-এ পাইনি | — README-তে পাইনি | ✓ Settings-এ "Never capture these apps" তালিকা: ওই app/window সামনে থাকলে screenshot, live picture, AI — সবাই blank screen দেখে। Masking off থাকলেও এই তালিকা কাজ করে | আছে। Screen record শুরুর আগেও একই check হয় |
| MCP server (অন্য AI assistant এই app দিয়ে screen চালাবে) | — | ✓ `mikuda mcp`, একই safety rule [2] | — README-তে পাইনি | ✓ `saydesk mcp`: catalog-এর নিরাপদ অংশটুকুই tool হিসেবে, gate আর masking একই থাকে | আছে, সীমাসহ: raw keystroke/mouse আর clipboard পড়া MCP দিয়ে দেওয়া হয় না |
| CLI থেকে command (`app "request"`, doctor) | — | ✓ `doctor`, `try …` [2] | ✓ `npm run cli -- "request"` [3] | ✓ `saydesk doctor` (mic/screen/provider/relay/hotkey check), `saydesk try "…"` | আছে |
| Phone থেকে remote control (বাইরে থেকে, mobile data) | — | — | — | ✓ phone app + relay (CGNAT-এ outbound), phone overlay bubble, dual-surface confirmation | **আমাদের সবচেয়ে বড় এগিয়ে থাকা জায়গা** — তিনজনের কেউই phone remote দেয় না |
| PC sleep থেকে জাগিয়ে কাজ (wake polling) | — | — | — | ✓ waitable timer + relay poll; shutdown থেকে wake নেই | আছে (sleep পর্যন্ত)। Shutdown wake = WoL, shared IP-তে কঠিন, আগেই optional/পরে ঠিক করা |
| দ্বিতীয় display বাছাই | — doc-এ পাইনি | — doc-এ পাইনি | ✓ "Screen to share until you quit" [3] | ✓ কোন monitor brain দেখবে Settings-এ বাছাই করা যায়; screenshot-এও `monitor? all\|primary` | আছে |
| কাজ চলার সময় অন্য app-এ typing চালিয়ে যাওয়া | ✓ follow-up type করা যায় [1] | — doc-এ পাইনি | ✓ typing চালানো যায়, তবে typing agent থামায় [3] | ◐ desk window-তে type করা যায়; আপনি typing শুরু করলে brain pause হয় | আংশিক। সত্যিকারের আলাদা input channel Windows-এ কঠিন; pause-টাই এখনকার নিরাপদ পথ |
| Voice reply / মুখে উত্তর | ✓ on-screen text + voice [1] | ✓ "in words and out loud" [2] | ◐ live-এ reply bar-এ text [3] | ✓ Gemini Live-এ voice reply, ৮টা voice থেকে বাছাই (PC); **Write on screen** mode-এ কথা বলে না, উপরে ছোট করে লেখে (PC + phone); brain/catalog পথে Windows TTS দিয়ে পড়ে শোনানোর setting | আছে, সীমাসহ: Bangla TTS voice-এর মান PC-তে কোন voice install আছে তার ওপর নির্ভর করে, যাচাই বাকি |
| Dry run (plan দেখবে, কিছু করবে না) | — doc-এ পাইনি | — doc-এ পাইনি | — README-তে পাইনি | ✓ dry-run mode: plan ধাপে ধাপে দেখায়, PC-তে কিছুই হয় না | আছে |
| Demo mode (AI ছাড়া নমুনা plan) | — doc-এ পাইনি | — doc-এ পাইনি | ◐ setup-এ practice request [3] | ✓ wizard আর Settings-এ "Try demo (no AI, nothing changes)": নমুনা plan দেখায়, কিছুই চালায় না; `demo` command-ও আছে | আছে। নমুনা plan-টা যে নমুনাই, সেটা পরিষ্কার লেখা থাকে |
| History-তে প্রতিটা কাজের সময় | — doc-এ পাইনি | — doc-এ পাইনি | — README-তে পাইনি | ✓ action log আর History-তে প্রতিটা কাজ কতক্ষণ লাগল দেখায়; brain step-এর সময় phone/desk progress-এও যায় ("Step 3 of 15 · 1.2 s") | আছে |
| বহু ভাষা UI / command | ◐ ChatGPT-র ভাষা [1] | ◐ English+Bangla built-in [2] | ✓ README 74 ভাষা, UI English/Korean/Chinese [3] | ◐ Bangla/Banglish/English command; UI English | আংশিক। Bangla UI যোগ করা বাকি; command-এর দিক থেকে আমরা Bangla-তে এগিয়ে |
| Installer, auto-update, signed | ✓ ChatGPT app-এর ভেতরে [1] | ◐ installer আছে, unsigned beta [2] | ✓ signed + notarized (Mac), প্রতিদিন background update [3] | ◐ Windows installer আছে (`windows-agent-rust/installer/SayDesk.iss`, Inno Setup); signed না, auto-update নেই | আংশিক। Signing certificate-এর খরচ আর update channel — ছাড়ার আগে সিদ্ধান্ত লাগবে। Unsigned হলে SmartScreen warning আসবে |
| Open at login | — | — doc-এ পাইনি | ✓ Settings-এ, mic/screen নিজে চালু হয় না [3] | ✓ autostart (HKCU Run key) | আছে |
| Platform | macOS + Windows (18 Dec থেকে) [1] | Windows 10/11 মূল; Mac early, Linux খুব early [2] | macOS/Windows/Linux download [3] | Windows PC + Android phone | Mac/Linux port ভারী (platform layer নতুন করে); target এখন Windows+phone-ই ঠিক করা |
| দাম / plan | ChatGPT Pro/Business Premium, allowance থেকে কাটে [1] | Free, নিজের plan/key [2] | Free MIT, built-in-এ account লাগে না [3] | Free পথ: built-in + নিজের Gemini free key | আছে — খরচ শূন্য রাখার শর্তের সঙ্গে মেলে |
| Setup-এ practice / mic test / permission check | ◐ permission prompt [1] | ◐ first setup-এ voice download [2] | ✓ setup-এ mic try, AI বাছাই, permission, তিনটা practice request [3] | ✓ wizard-এ practice ধাপ (timer, screenshot, system info, demo — AI ছাড়াই চলে), permission checklist | আছে |
| খরচের হিসাব user-কে দেখানো | ✓ plan অনুযায়ী ঘণ্টা [1] | — | ✓ provider অনুযায়ী ঘণ্টা-প্রতি খরচের table [3] | ✓ `usage` command আর Settings-এ আজ কত command/live session হলো দেখায় | আছে, সীমাসহ: টাকার হিসাব না, ব্যবহারের সংখ্যা — কারণ খরচ আপনার নিজের key/plan থেকে কাটে, app সেটা জানে না |
| Cloud-এ screen/voice পাঠানোর আগে একবারের consent | ◐ permission prompt [1] | — doc-এ পাইনি | ◐ permission ধাপ [3] | ✓ প্রথমবার cloud AI-কে screen/voice দেওয়ার আগে একবার জিজ্ঞেস করে, মনে রাখে | আছে |

## যেখানে SayDesk এগিয়ে (তিনজনের কারো নেই)

1. **Phone remote + relay** — বাইরে থেকে mobile data-তে PC চালানো, CGNAT-এও।
2. **Desk + phone একই brain, দুই জায়গায় confirmation** — যেখানে আছেন সেখানেই উত্তর, মুখে "হ্যাঁ" বলেও হয়।
3. **Sensitive-screen masking, fail-closed** — masked ছবি provider-এ যায় না; নিজের বেছে দেওয়া app-ও কখনো capture হয় না।
4. **Routine শেখা** — অভ্যাস দেখে প্রস্তাব, scheduler।
5. **Bangla/Banglish built-in parser + 73-command catalog** — Mikuda-রও Bangla আছে [2], কিন্তু housekeeping (recycle bin, temp, Wi-Fi, dark mode, zip, rename, timer, record) সহ এই গভীরতা ওদের doc-এ নেই।
6. **Sleep থেকে wake হয়ে relay poll** — দূর থেকে কাজ পাঠানো যায় PC ঘুমিয়ে থাকলেও।
7. **Recipe নিজে শেখে, parameter বদলে replay হয়, শেষে নিজে যাচাই করে** — Opensky workflow-র চেয়ে এক ধাপ এগিয়ে, কারণ ওদেরটা হাতে save করতে হয় [3]।
8. **Dry run + demo** — AI connect করার আগেই দেখে নেওয়া যায় app কীভাবে কাজ করে, কিছু না বদলে।

## যা এখনো নেই, কারণসহ

1. **Local Whisper STT** — voice PC ছাড়বে না, privacy/offline দুটোতেই লাভ। কিন্তু model download ভারী (564 MB-এর কাছাকাছি [2]) আর Bangla মান পরীক্ষা হয়নি। ছোট কাজ না, পরিকল্পনা করে করতে হবে। মুখের command এখন Gemini Live-এ চলে, তাই এটা শুধু internet না থাকলে কাজে লাগবে।
2. **Wake word desk-এ** — ready model-এর licence আটকায়, custom model train করা বাকি, always-listening mic-এর privacy প্রশ্নও আছে। Hotkey আর phone overlay দিয়েই এখন চলছে।
3. **সত্যিকারের আলাদা pointer** — Opensky-র মতো background pointer নেই; আপনি mouse/typing ধরলে brain pause হয়। পুরোটা করতে গেলে Windows input layer নিয়ে বড় কাজ।
4. **Bundled local model এক click-এ** — Ollama দিয়ে model pull app থেকেই হয়, কিন্তু app-এর সঙ্গে 1–2 GB model bundle করা হয়নি। Bangla মান আর দুর্বল PC-তে গতি যাচাই বাকি।
5. **Signed installer + auto-update** — installer আছে, কিন্তু signed না (SmartScreen warning আসবে) আর auto-update নেই। Certificate-এর খরচের সিদ্ধান্ত আপনার।
6. **Mac/Linux port** — platform layer নতুন করে লিখতে হবে; এখনকার target Windows PC + Android phone-ই।
7. **Bangla UI** — command Bangla/Banglish/English তিনটাই বোঝে, কিন্তু app-এর লেখা English। String তালিকা আলাদা করে Bangla করা বাকি।
8. **Shutdown থেকে wake** — WoL লাগবে, shared IP/CGNAT-এ বাইরে থেকে পৌঁছানো কঠিন। আগেই optional/পরে ঠিক করা আছে। Sleep থেকে wake হয়।

**আমাদের হাতে নেই:** Skydive-মানের live-video গতি — ওটা OpenAI-র
model/inference-এর ব্যাপার [1]; আমাদের কাছের পথ Gemini Live, যেটা আছেই।
Claude subscription login app-এর ভেতরে বসানোও হয় না — ওটা Claude-এর
শর্তের বাইরে; আপনি নিজে Claude Code-এ sign in করলে app সেটা ব্যবহার করে।

## Source

- [1] OpenAI, "Meet Skydive" (18 Dec 2026 Windows update সহ): https://openai.com/index/meet-skydive/
- [2] Mikuda repo ও README (MIT, beta): https://github.com/ferdousmikdad/Mikuda
- [3] Opensky repo ও README (MIT, 0.9.6): https://github.com/saadkamal/opensky
- [4] Skydive custom instructions/memory — secondary source, official announcement-এ পাইনি: https://www.scaler.com/topics/open-ai-skydive-explained/
- SayDesk: `windows-agent-rust/crates/agent-core/src/` (catalog.rs, parser.rs, dispatcher.rs, brain.rs, masking.rs, record.rs, routines.rs), `windows-agent-rust/crates/agent-app/src/` (main.rs, cli.rs, mcp.rs, live/, providers/), `windows-agent-rust/crates/agent-app/ui/app.slint`, `windows-agent-rust/installer/SayDesk.iss`, `phone-app/`, `docs/BRAIN.md`, `docs/PROVIDERS.md`
