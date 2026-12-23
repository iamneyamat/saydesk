# Feature parity research appendix — verification pass

Written 20 Dec 2026 (Asia/Dhaka) as a research-only appendix to
`docs/FEATURE-PARITY.md`. That file was **not** edited. External facts below
were read the same day from primary sources (OpenAI announcement, the
projects' own GitHub READMEs). SayDesk status was checked by grepping
`windows-agent-rust/crates/` and `phone-app/lib/` — "have" means code exists,
not that it was verified on a real PC/phone. Competitor features are what
each project *claims* in its README; several are explicitly beta/preview.

Sources:
- [S1] OpenAI, "Meet Skydive" (incl. 18 Dec 2026 Windows update):
  https://openai.com/index/meet-skydive/
- [S2] Mikuda README: https://github.com/ferdousmikdad/Mikuda
- [S3] Opensky README (download now 0.9.7): https://github.com/saadkamal/opensky
- [S4] OpenDive (elreco, builds on Opensky): https://github.com/elreco/opendive
- [S5] OpenDive (hasanyahsitr, Rust/Tauri): https://github.com/hasanyahsitr/opendive
- [S6] Freefall (largest of the wave): https://github.com/walidboulanouar/freefall
- [S7] Landscape index (secondary, for scope only):
  https://github.com/manuelpaulo/awesome-skydive-alternatives

Scope note: the index [S7] counts ~255 Skydive-alternative repos created
since 14 Dec 2026. "No feature missing vs every one of them" is not a
finishable target; this appendix covers Skydive, Mikuda, Opensky, the two
most feature-complete OpenDive projects, and Freefall. New user-facing
features found in S4–S6 that S1–S3 lack are marked ★.

---

## 1. Every user-facing feature claimed, per app

### Skydive (OpenAI) [S1]
- Voice or typing, switchable mid-session; starts acting before you finish
  describing the task; redirect/feedback mid-task.
- Live video of whole desktop + voice as audio-token stream to the model
  (not screenshot loop); claimed 17× (Default) / 26× (Fastest) response vs
  prior computer use; ~2 min vs ~11 min per OSWorld 2.1 task.
- Overlay graphics: draw, annotate, circle where to click (teach mode),
  on-screen text replies, user can ask to change overlay bg/text colour.
- Start: ChatGPT sidebar icon, dock/taskbar icon, keyboard shortcut
  (default Ctrl+Space per Help-Center-derived guides; rebindable in
  Settings → Keyboard shortcuts). Voice/typing toggle shortcut (Cmd+D on
  Mac, per same guides).
- Stop: on-screen stop button, Esc twice, or the start shortcut. Moving
  mouse/typing takes priority (user input wins).
- Pauses for review before e.g. sending a message or permanently deleting.
- Real-time safety safeguards can block/stop an action before it happens.
- Mouse/cursor speed setting — Help-Center-derived guides name three
  Action speed levels: Deliberate / Balanced (default) / Fast.
- Custom instructions in Skydive settings (e.g. "Use Apple Mail for
  email") — corroborated by multiple guides citing the Help Center.
- Model speed tiers: Default for all; Fastest only on Pro 500, burns
  allowance faster. Usage drawn from ChatGPT+Codex limits: Pro 100
  5 h/week, Pro 200 10 h, Pro 500 25 h (Default) / 2.7 h (Fastest),
  Business Premium 5 h.
- Privacy claim: screen images/video and mic audio never stored/retained,
  not trained on; transcript/summary/action record may be retained if
  safety-flagged.
- Platforms/access: macOS (26+) first, Windows added 18 Dec 2026; Pro
  (outside EEA/UK/Switzerland) and Business Premium. Permissions:
  Screen Recording, Accessibility/Device Control, optional Microphone.
- Announcement in ~50 languages (incl. Bangla) — that is the web page,
  not evidence of Bangla voice/UI support.

### Mikuda [S2] (MIT, Rust, beta; Windows 10/11 main, Mac early, Linux very early/X11 only)
- Voice or type; tap Ctrl+Space or hold it while speaking; wake word
  "Hey Mikuda".
- Local Whisper speech-to-text on PC; optional Sarvam for Bangla (voice
  then leaves PC). Voice pack is a separate 564 MB download (519 MB Mac),
  via first setup or Settings → Voice.
- Built-in no-AI commands in English **and Bangla** (open calculator,
  "zip these", "set a timer for 10 minutes").
- Providers: Claude Code (most tested) or Claude API key; Codex/ChatGPT
  plan; Gemini Live with own key (gets video during a task; otherwise
  screen pictures+text on demand); OpenRouter, Command Code, OpenAI,
  DeepSeek, own server (new/early); local model one-click download in
  Settings → Dependencies (early); or no AI at all.
- Autonomy choice under the chat ("how much Mikuda may do") + AI choice.
- Safety: delete/pay/send wait for user's own click/key; touching the
  mouse pauses; Esc twice stops; "say undo".
- Replies in words and out loud (spoken replies).
- Private mode blocks every cloud service.
- `mikuda mcp` MCP server for other AI assistants, same safety rules.
- CLI: `doctor` (says what is missing), `try instant|voice|brain|
  background` part-tests, `--help`; `run.bat` double-click toggles app.
- Installer needs no admin; beta unsigned (SmartScreen warning expected).
  App window needs WebView2 (falls back to Edge).

### Opensky [S3] (MIT, Electron; macOS/Windows/Linux; 0.9.7)
- Voice or text in a draggable floating bar; Ctrl+Space (rebindable in
  Settings → Shortcut) or tray/menu-bar "Ask Opensky"; typing stops
  listening; Esc stops task, Esc again within 1 s hides bar; say/press
  Stop. `opensky --stop` on Hyprland.
- Own blue pointer: user can keep using mouse while it works (typing
  stops it); supported buttons clicked without moving user's mouse;
  local accessibility check can point to a control without sending a
  screenshot; AI can request a close-up crop for small buttons and
  re-checks the spot before clicking.
- Annotation: "point to the Search button", `label Hello`, `show numbers`
  + `click 2` with preview before approving.
- Confirmation: before send/buy/delete/move/record it shows exactly what
  it will do; press **or say** Allow; paying/deleting require click/key;
  Settings → Ask before: only when it matters / every click+keystroke /
  never.
- Local no-model commands (typed or via local STT): open app/folder/
  browser, scroll (incl. amount), click, double click, type, press
  primary+key, next tab, zoom in, bold the selection, label, screenshot
  → clipboard, `record 1–15` silent WebM to Movies/Videos, follow-ups
  ("scroll down a bit" → "a little more" within 15 s), multilingual
  command phrases in Automatic voice-language mode.
- Workflows: save a sequence of local commands, parameterised ("what to
  find each time"); `expect selected Page 1` assertion step to stop a
  re-run skipping a page.
- Separate browser window for web-form-by-name tasks (`open browser
  <url>`), user picks site, approves each click/replacement, no AI needed.
- Providers: ChatGPT sign-in (reuses Codex sign-in; fetches OpenAI
  sign-in program if needed; failed request never falls back to API
  billing; Speed → Fast on supported models shortens voice pause
  1.2 s→0.9 s, uses more plan); API keys auto-recognised for OpenAI,
  Google, OpenRouter, Vercel, DeepSeek, TrustedRouter (Claude via
  TrustedRouter/OpenRouter); model picker with "More models" (vision-
  capable list); keys also via environment variables; own server
  (Ollama/LM Studio/vLLM/Azure/MonstarX/any OpenAI-API): asks server for
  model list, tests with tiny picture, manual model name allowed,
  LAN http allowed, https elsewhere.
- Live conversation (Gemini Live / OpenAI Realtime): streams voice+screen
  (~1 s screen-change checks), replies as text in bar, costs more;
  Settings → Voice → "Start listening when Opensky opens" opt-in;
  otherwise mic press required. Live shares mic+screen even while silent.
- Local/offline: "Keep it on this PC/Mac" = Qwen3-VL 2B + speech, one
  1.9 GB download, Mac/Windows; local Whisper STT default on Mac/Windows
  (Linux: add Whisper yourself); if local STT fails, voice stops — never
  silently sends audio elsewhere; own-server mode always transcribes
  locally even if model accepts audio.
- Settings → Voice shows who hears you; voice language Automatic or fixed,
  independent of UI language; UI in English/Korean/Simplified+Traditional
  Chinese following OS language; README in 74 languages.
- Second display: Settings → More → "Screen to share until you quit"
  (Mac/Windows). Keep typing in another app while it reads/presses.
- Open at login (starts quiet, mic/screen off until bar opened); Quit
  from tray/menu bar; setup wizard: mic try-out, AI choice, permissions,
  three practice requests, setup by voice; "Decide later" = built-ins
  with no account; Settings → More → Set up again.
- Signed Mac+Windows downloads, Mac notarized; SHA-256 checksums;
  daily background auto-update (~130–190 MB, installs on quit, never
  restarts itself, first-check opt-out notice, manual Check for updates;
  ZIP/AppImage-in-readonly-place show link instead).
- Cost table per provider per hour of use; latency measurements published.
- CLI: `npm run cli -- "request"` runs text request without window
  (source checkout). Linux specifics: Hyprland/Omarchy guide, GNOME
  Wayland portal, experimental niri/Sway (scroll/screenshot/open/label
  only), X11 via xdotool, one active display on Hyprland.

### OpenDive — elreco [S4] (MIT, builds on Opensky; Win/macOS/Linux; Microsoft Store build too)
Everything Opensky-class plus ★:
- ★ Four modes: **Dry run** (preview proposed steps, no input),
  **Background** (target one chosen window on any display, review each
  call, stops if app can't accept background input), **Drive**
  (foreground control), **Guide** (visual help only).
- ★ Optional GPT-Live 1.2 continuous main-screen video + two-way voice
  inside the ChatGPT/Codex connection (separately billed OpenAI API key,
  manual mic start).
- ★ MCP server over stdio; each screen image and desktop action needs
  separate approval.
- ★ Browser workspace: temporary browser, or opt-in to signed-in browser
  for web tasks.
- ★ Action review of predictable steps as a batch; routine prompts can be
  answered by voice (local Whisper); "Allow once".
- ★ Edit/redirect a running request (text edit or voice interrupt);
  pending work stops, prior goal+action types carried into next request.
- ★ Focus-settle wait / re-look before input; stale coordinates dropped;
  approximate app name → confirm unique inferred match.
- ★ Session History: up to 50 recent requests, steps, durations,
  provider usage/costs; clear list or quit discards.
- ★ Settings → Memory: separate preference note per provider.
- ★ Live-screen vs Snapshots sharing modes (live keeps sending images
  even with mic muted); Speak replies + reply engine choice in
  Voice & language; speech recognition and spoken replies separate.
- Ctrl+D / Cmd+D toggles voice in bar; chevron collapses bar.
- Installers unsigned (GitHub) / ad-hoc signed Mac; SHA-256 checksums.

### OpenDive — hasanyahsitr [S5] (MIT, Rust+Tauri, Win/macOS, v0.6.3, unsigned)
- Guide Mode (highlight next step) vs Autonomous Mode; change
  instructions or stop mid-run; floating "four dots" orb UI; Shift-click
  to type; Ctrl+Shift+Space speak, Ctrl+Shift+X stop (rebind fallback
  Alt+Shift+Space / tray).
- Providers: ChatGPT via official Codex CLI sign-in; API keys OpenAI/
  Claude/Gemini; Ollama local vision; keys in OS keyring; neural TTS
  (BYOK) claimed in repo description; voice via saved OpenAI/Gemini key
  or Web Speech (may be remote).
- ★ Learning: previously verified control matches suggested again
  (re-located + approval); app launch wait adjusted after 3 successes;
  disable learning / Reset Memory deletes records.
- ★ Loop guard: repeated screen-switching step withheld, planner asked
  for another approach, stops if cycle persists; repeat-input guard when
  a click shows no visible response; visible-response check after each
  action fed to planner.
- ★ Ordinal targeting: "Click the second photo" orders visible items
  locally; ambiguous match → asks which one.
- ★ Step timings: last 20 steps broken down (capture / accessibility /
  model / execution); busy-model stage+elapsed display, one retry on
  HTTP 502/503/504.
- ★ MCP: Settings → MCP → Enable for session; approve each task and
  each screenshot separately.
- Pointer speed Normal→Ultra setting (their benchmark claim).
- Custom instructions exist (mentioned as disabling the fast local
  exact-button path).

### Freefall [S6] (MIT; macOS 14+ Apple Silicon main, Windows/Linux preview, unsigned)
- Menu-bar app, hold-to-talk ⌃Space, on-screen companion showing where
  it will act; four modes Dry-run/Background/Drive/Guide.
- ★ Demo mode: scripted model, no key/network; "See it work first"
  dry-run before any permission; onboarding dry-run on real screen.
- ★ Exclude any app from screen capture (`--exclude-app`); change-gated
  timestamped frame stream, multi-display aware.
- ★ Readiness file + `doctor` naming the missing permission and where to
  turn it on; answer card does the same in-app.
- Any model via `vendor:model`: OpenAI/Anthropic/Gemini/OpenRouter/
  Ollama/LM Studio/vLLM/any OpenAI-compatible; ChatGPT plan via Codex
  CLI; one-click ChatGPT sign-in on Mac; best-benchmarked model picked
  by default on first launch (user choice always wins).
- Local Whisper STT (127.0.0.1 only, other hosts refused); STT language
  flag; partial transcripts checked while speaking, starts when request
  complete; instant no-model commands incl. "again"/"a little more".
- Spoken replies off by default, on-device TTS no key/network, optional
  OpenAI voice; full-duplex Gemini Live opt-in (talk over it stops voice
  + actions; "stop" stops work); OpenAI Realtime / Gemini Computer Use
  providers; always-on Live mode preview.
- Consent disclosure before first frame (Win/Linux): names every hosted
  service receiving screen, sends nothing until agreed.
- MCP server; brain server over local WebSocket; CLI (run/doctor/bench/
  replay, dry-run unless `--live`); per-action timing logs (JSONL).
- Safety: asks only before send/delete/pay/password by default; Esc
  twice stops; touching mouse/keyboard pauses.

---

## 2. SayDesk status for the full feature union (code evidence)

Have (✓) / partial (◐) / missing (—). Only rows where status is not
already correctly covered in FEATURE-PARITY.md, plus corrections, are
detailed; unchanged rows stand.

| Feature | SayDesk | Evidence |
|---|---|---|
| Annotation / guide mode / label / show numbers | — | no `annotation`/`label` overlay in crates or phone lib; `vision_click` clicks after yes/no (`catalog.rs:61`) |
| Dry-run preview mode ★ | — | no dry-run in code |
| Background-window mode (own pointer, user mouse free) | — | single real cursor `SetCursorPos` (`platform_windows.rs:865`); no pause-on-user-mouse/typing either (no GetCursorPos poll) |
| Redirect/edit running brain goal | — (Live barge-in only) | barge-in `live/mod.rs:136`, phone `overlay_service.dart:109`; brain loop has stop + 1 clarification (`brain.rs:773`), no new-goal injection |
| Local Whisper STT | — | no whisper anywhere; desk+phone voice = Gemini Live |
| Wake word | ◐ dead setting | `wake_phrase` persisted (`adapter.rs:88`, `core_adapter.rs:505`) but **no UI toggle in app.slint and no listener implementation found**; phone explicitly "no wake word" (`voice_setup_screen.dart:177`), always-listening overlay instead |
| Hold-to-talk | — | press-toggle only; hook deliberately avoided (`hotkey.rs:5`) |
| Esc×2 stop | — | stop command incl. Bangla থামো (`catalog.rs:69`); Esc only as key_press target (`parser.rs:583`) |
| Timer/reminder command | — | `timer` hits are wake timers only (`platform_windows.rs:1466`) |
| Undo own actions | ◐ | parser undo = Ctrl+Z (`parser.rs:628`); action_log exists, no reversible-action undo |
| Custom instructions / per-provider memory note ★ | — | fixed system prompt (`brain.rs` `system_prompt()`) |
| Autonomy / ask-before levels | — | fixed gates: gated catalog entries + risky-word gate; no user level |
| Private mode one-switch | — | masking ✓ (`config.rs:24` default on, fail-closed) but no cloud-off switch |
| Exclude-app-from-capture ★ | — | masking covers sensitive windows, not user-picked app exclusion |
| Mouse/cursor speed levels | — | no speed setting |
| Model picker / speed tier choice | ◐ | strongest-first routing (`brain.rs:41-55`), no user tier/model choice |
| Generic OpenAI-compatible endpoint (OpenRouter/DeepSeek/Vercel/LM Studio/vLLM/Azure) | — | keys only Gemini/Claude/OpenAI (`secret_store.rs:23-25`); Ollama planner implemented (`planner.rs:450+`), detect+model list (`providers/mod.rs:358`) |
| Bundled local model one-click | — | Ollama must be installed by user (app.slint:1361) |
| MCP server | — | no mcp in code |
| CLI / doctor / readiness ★ | — | GUI only; permissions checklist UI exists (app.slint:805,1573) but no doctor command |
| Auto-update | — | Inno installer exists (`installer/SayDesk.iss`, no signing directive found), autostart task (iss:86-97); no update check in code |
| Session history / activity | ◐ have UI | History page + Recent activity (app.slint:803-804,896,1074,1554); no per-step timings/cost breakdown ★ |
| Step timings / cost display ★ | ◐ | Live daily session count + time-left (`live/mod.rs:11-13,269,358`); no $/hour table, no step timing |
| Spoken replies | ◐ | `speak_replies` toggle (app.slint:1690-1694) only gates Gemini Live audio on PC (`main.rs:328`, `live/mod.rs:456`); catalog/brain replies not spoken (no TTS) |
| Local commands: next tab / zoom / bold selection / record WebM / screenshot→clipboard / follow-up "a little more" | — | catalog is 42 commands (`catalog.rs:121` test); screenshot returns base64 (`catalog.rs:50`), clipboard get/set separate; parser has copy/paste/cut/undo/redo/select-all (`parser.rs:625-640`) |
| Parameterised workflow + expect assertion ★ | ◐ | recipes auto-save + replay no-API (`brain.rs:767-790`); no parameters, no assertions, no manual workflow editor |
| Learning verified controls / loop guard / ordinal click ★ | ◐ | stuck detection + recovery attempts (BRAIN.md); routine learning ✓ (`routines.rs`); no control-match learning, no ordinal targeting |
| Browser-workspace / signed-in browser opt-in ★ | — | open_url only; brain clicks real browser |
| Second-display choice for brain/Live | ◐ | screenshot `monitor? all|primary` (`catalog.rs:50`); no persistent share-screen choice |
| Setup practice requests / demo mode ★ | ◐ | 6-step wizard (app.slint:1860+, theme/float-style/provider pages); no practice request or demo found |
| Consent disclosure before first frame ★ | ◐ | masking + provider status lines; no explicit "these services get your screen, agree?" gate found |
| Phone remote + relay, dual-surface confirm, masking, routine learning, sleep-wake poll | ✓ | unchanged from FEATURE-PARITY.md; still unique vs all six |
| Antigravity CLI (`agy`) provider | ◐ unverified | `providers/mod.rs:545-573` — text-only, prompt flags explicitly UNVERIFIED in code comment; not in old parity doc |
| Phone UI language | ✓ Bangla/English | `phone-app/lib/l10n/strings.dart:8-20` (desk UI English only, `config.rs:19-21`) |

---

## 3. What in FEATURE-PARITY.md is wrong or stale

1. **Opensky version**: doc says 0.9.6; README download is now **0.9.7**
   [S3]. (PROVIDERS.md says 0.9.4 — also stale.)
2. **Skydive custom instructions**: doc flags as secondary-source-only.
   Now corroborated by several guides citing OpenAI's Help Center, with
   exact location (Skydive settings → Edit). Treat as real. The
   "memory reset" half of that row remains **unverified** — no source
   found this pass; Reset Memory is an OpenDive-hasanyahsitr feature [S5],
   possibly the origin of the confusion.
3. **Skydive mouse speed**: doc says slow/fast; guides name three Action
   speed levels (Deliberate/Balanced/Fast). Also missing from doc:
   default shortcut Ctrl+Space, voice/typing toggle shortcut, X button
   only minimises (doesn't stop), macOS 26+ requirement.
4. **Wake word row**: doc says desk = hotkey only. Code now has a
   persisted `wake_phrase` setting with no UI and no listener — a dead
   setting, not a feature. Doc's conclusion stands, but anyone reading
   the code could mistake it for shipped.
5. **Voice reply row**: doc ◐ is right, but there is now a visible
   `speak_replies` toggle that only controls Gemini Live audio; it does
   not speak catalog/brain answers. Easy to over-claim from the UI.
6. **Installer row**: doc says no update system found — still true for
   auto-update, but an Inno Setup installer now exists
   (`installer/SayDesk.iss`, per-user install, autostart task, no signing
   directive). "Signed installer" gap = signing + update channel, not
   installer itself.
7. **Ollama row understated**: doc says detect + model list; a full
   Ollama step-planner is implemented (`planner.rs:450+`, routing
   `planner.rs:555-556,916-917`).
8. **Provider list incomplete**: Antigravity CLI (`agy`) text-only
   provider exists in code, flags unverified (`providers/mod.rs:545`).
   Doc doesn't mention it; it should not be advertised until verified.
9. **History/activity omitted**: desk app has History page + Recent
   activity; doc's table has no history row (OpenDive has 50-request
   history with costs [S4]).
10. **UI language row**: doc says UI English — true for desk; phone UI
    is Bangla/English with language setting (`strings.dart`).
11. **Opensky feature list incomplete** (new since doc / missed):
    browser-form-by-name window, `expect` workflow assertion, close-up
    crop + re-check, local accessibility pointing without screenshot,
    click without moving mouse, say-Allow, 15 s follow-ups, env-var
    keys, model picker, start-listening opt-in, Traditional Chinese UI,
    update opt-out notice, checksums.
12. **Whole competitor class missing**: OpenDive (multiple unrelated
    projects share the name) and Freefall add modes (Dry-run/Background/
    Guide), MCP with per-action approval, session history with costs,
    per-provider memory, control learning, loop guards, step timings,
    demo mode, exclude-app capture, doctor/readiness. Doc's "three
    competitors" framing understates the field (~255 repos [S7]).

Nothing in the old doc's SayDesk "have" claims was found false this pass;
items 4–10 are precision/staleness, not reversals.

---

## 4. Missing-in-SayDesk, ranked

### Feasible (code-sized, no external dependency)
1. Annotation/guide mode (circle/label/show-numbers) — transparent
   always-on-top window + existing vision coordinates.
2. Pause-on-user-mouse/typing (GetCursorPos poll) — safety; prerequisite
   for any background mode.
3. Private-mode switch + autonomy/ask-before levels — config flags on
   existing gates.
4. Custom instructions (+ per-provider note) — settings text into prompt.
5. Timer/reminder command; catalog adds: next tab, zoom, bold selection,
   screenshot→clipboard, record short WebM, follow-up "a little more".
6. Generic OpenAI-compatible endpoint — covers OpenRouter/DeepSeek/
   Vercel/LM Studio/vLLM/Azure in one stroke; model list + tiny-image test.
7. Dry-run mode — brain loop already produces one action at a time;
   show instead of execute.
8. Esc×2 stop (bar-focused at minimum), mouse-speed levels (animated
   pointer move), say-Allow in Live confirmations.
9. Doctor/readiness command + setup practice requests + demo script.
10. Session history enrichment: step timings, provider cost/usage line.
11. Parameterised recipes + expect-style assertion; reversible-action
    undo from action_log (rename/zip/create only, stated honestly).
12. MCP server over catalog/brain with existing gates + per-action approval.
13. Redirect running goal (queue new instruction into loop); consent
    disclosure gate before first cloud frame; exclude-app capture list.
14. Spoken catalog/brain replies via Windows TTS (Bangla voice quality
    must be checked on device first).
15. Second-display persistent choice; Bangla desk UI strings.

### Hard / decision-gated
16. Local Whisper STT — 500 MB+ voice pack, Bangla accuracy unproven;
    high value (privacy/offline/cost) but not small.
17. Wake word on desk — custom model (licence) + always-listening
    privacy call; remove or finish the dead `wake_phrase` setting either way.
18. True background mode / own pointer (click without moving user mouse,
    work in unfocused window) — Windows input/focus limits; partial
    version via UI Automation for supported controls only.
19. Bundled local vision model one-click (~1.9 GB class) — weak-PC
    speed + Bangla quality; strengthen Ollama path first.
20. Signed installer + auto-update channel — certificate cost + hosting;
    installer itself exists.
21. Hold-to-talk — low-level keyboard hook, antivirus/trust trade-off.
22. Mac/Linux port — new platform layer; outside current target.

### Infeasible / not in our hands
23. Skydive-class live-video speed (17–26×) — OpenAI model/inference
    property [S1]; closest available path is Gemini Live, already in.
24. Claude subscription login inside the app — Anthropic terms
    (PROVIDERS.md); Claude Code detect path is the ceiling.
25. Shutdown wake over shared IP/CGNAT — already decided optional/later.
26. "Undo" for arbitrary clicks/typing/sends — impossible in general;
    only reversible file actions can be undone.
