# agent-app — SayDesk v2 desktop app

Slint GUI (winit + software renderer), English only, simple words.
Screens: Home (status, big Stop, activity), Pair phone (big QR + code
+ relay), Connect AI, Live voice, Permissions, History, Away from home
checklist, Settings. Tray icon with menu + status flyout window.
Logical pixels + scrollable pages + wrapping text: no clipping or
overlap at 100/125/150% (min window 880x580).

Connect AI: built-in commands always work without AI. Gemini free key
(Get free key -> AI Studio, paste, real tiny generateContent test),
ChatGPT official Sign in with ChatGPT (dynamic_agent_client, PKCE,
127.0.0.1:1455 callback, Responses API on the user's plan), Claude
Code detection (no Claude login in this app; sign in inside Claude
Code), Claude/OpenAI API keys with real test calls, optional
Antigravity CLI (agy), Ollama detection. Every card shows honest
status and the real provider error (status + message + fix hint).
Keys/tokens: Windows Credential Manager via keyring (DPAPI-backed);
never plain files, never logs.

Live voice: Gemini Live `gemini-live-1` over BidiGenerateContent,
16 kHz PCM in / 24 kHz out, function calling to the core command
dispatcher (housekeeping asks Yes/No first; a `do_task` tool runs
multi-step jobs through the brain loop), explicit Start/Stop
listening, Listening/Thinking/Working/Speaking state, transcript,
free-limit guard (warn 12 min, stop 14:30, daily session count).
PC mic/speaker via cpal on Windows; phone audio via the
OVERLAY-VOICE.md bridge in `src/live/phone_voice.rs`, wired to the
core session socket by `src/core_adapter.rs`.

The real agent-core is the default backend (feature `core`): the app
auto-starts the LAN server + relay on launch, typed/spoken goals run
the core brain loop with progress/confirm/clarification in the GUI,
and pairing/settings/history come from the core config and action
log. `--mock` runs the standalone demo adapter instead.

Build:
```
cargo check -p agent-app
cargo build --release -p agent-app   # Windows target for the exe
```
Workspace release profile already strips + LTO. Expected exe size:
Slint software-renderer class, roughly 13-20 MB before measuring the
real Windows artifact (research budget); measure on CI
(windows-latest, MSVC) and record it. Icon + PerMonitorV2 DPI
manifest are embedded via winresource (assets/app.ico).
Slint royalty-free licence: attribution via AboutSlint in Settings.

See INTEGRATION.md for the core wiring and the honest stub list.
