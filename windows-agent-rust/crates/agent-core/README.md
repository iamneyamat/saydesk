# agent-core — SayDesk v2 core

Everything except the GUI. The GUI crate (`agent-app`) talks to
[`AgentHandle`](src/agent.rs): start/stop, status watch channel,
pairing code + QR payload, config access, provider planner hook,
live-voice hook, and command execution entries
(`execute_function_call` for live-voice function calls,
`execute_text`, `execute_structured`).

## Architecture

| Module | What |
|---|---|
| `protocol` | Wire types, v1 phone-compatible JSON, result whitelist forwarding, pairing payload, `Frame` (text/binary) |
| `parser` | Bangla/Banglish/English fuzzy parser, ported 1:1 from v1 `CommandParser.cs` (same normalization, folding, priority order) + v2 housekeeping intents |
| `catalog` | 73 commands, with gated/dangerous flags |
| `dispatcher` | Routing, permission gate (confirm broadcast hub), action log, routine recording, provider planner hook + plan validation, vision-click two-step, stop switch |
| `server` | Direct LAN WS + legacy HTTP on one port (8765), per-session queue, status push on lock-state change, adaptive stream, voice routing |
| `relay` | Relay client: exact v1 HMAC scheme, register, challenge/proof, keepalive, backoff, bridge session, binary verbatim, wake-poll collection |
| `voice` | RPA1 binary audio frames + `voice_*` contract, `LiveVoiceHandler` trait, `VoiceSink` |
| `platform` | OS trait + Linux stub (honest `windows_only` errors) + shared pure-Rust commands |
| `platform_windows` | Windows impl: `windows` crate Win32 + PowerShell helpers for COM-only surfaces |
| `masking` | Sensitive-screen classification (fail-closed), toggle parsing |
| `routines` | history.json learning, habit detection, proposals, scheduler |
| `config` | v1-compatible config.json (unknown keys preserved), DPAPI key store |
| `stream` / `wake` | Adaptive live-frame logic / wake-poll decision logic (pure) |

## Behavior contracts kept from v1

- Phone JSON shapes exactly (hello/hello_ack/status/result whitelist/
  frame/confirm/routine_proposal/notice/pong), legacy HTTP dialect
  (`/health`, `/commands`, `POST /command`, test page), queueing and
  bypass rules, scroll-silent-success, screenshot result+frame.
- Relay derivation byte-exact (room/verifier/proofs; test vectors from
  the phone app's cross-checked tests). Pairing code never sent to the
  relay. Frames are encrypted between the PC and the phone
  (`secure.rs`); the relay passes on what it cannot read.
- Parser: all **160** v1 SelfTest cases ported and passing, plus the
  3 suggestion checks. Nothing dropped.
- Config/history/DPAPI paths and keys unchanged, so an upgrade keeps
  pairing code, routines and the saved Gemini key. Short old codes are
  not silently replaced.
- Masking fail-closed; capture failure with masking on becomes a
  masked frame; routine storage keeps only safe key args; action log
  redacts typed/clipboard params.

## v2 additions

- Housekeeping commands: empty Recycle Bin (gated), disk space,
  battery %, restart/shutdown PC (gated), show desktop, Task Manager,
  Settings, brightness, media keys, create folder, empty temp files
  (gated, user temp only, reports freed size), Wi-Fi status/control
  (control reports honestly when Windows needs admin), dark mode
  (registry), zip/rename (explicit path only, gated). Parser covers
  Bangla/Banglish/English variants for each.
- Unknown-command flow: parser → provider planner (must be tried when
  connected) → plain-English "not in the built-in list, connect
  Gemini or ChatGPT in the PC app" + suggestions. Provider errors
  propagate as structured `ProviderError` (HTTP status + provider
  message + plain-English explanation + fix hint); retry only
  429/503 with backoff (`with_provider_retry`). Model constants:
  planner `gemini-3.5-flash-lite`, fallback/vision `gemini-3.8-flash`.
  Planner allowlist includes housekeeping with danger flags; gated
  commands still ask the phone individually.
- Voice: binary RPA1 frames (kind 1 mic / kind 2 reply) + `voice_*`
  JSON routed to `LiveVoiceHandler`; unknown/malformed binary
  safe-dropped; relay forwards binary verbatim; live-screen fps caps
  at 2 during voice (relay 1800 msg/min limit).

## What's stubbed on Linux

`StubPlatform` runs the pure-Rust commands (file search, create
folder, rename, zip, empty temp, system info/disk/battery basics,
unlock info) and returns `windows_only` errors for the rest.
Screenshot capture is Windows-only. Secret store is in-memory only
off Windows (never writes a plaintext key). All core logic tests run
on Linux: `cargo test -p agent-core`.

## Tried on a real PC, and not

Tried on one Windows 11 PC: opening and closing apps, typing (Bangla
too), clicking and scrolling by name, screenshots, volume, and the
relay. `tests/real_pc.rs` holds those checks; they are skipped by
default because they take over the screen.

Not tried, or known to depend on the machine:

- More than one monitor, and scaling set differently on each.
- Brightness on external monitors (usually refused; the error says so).
- Turning Wi-Fi off and on, which can need administrator rights.
- Waking from sleep: `wake.rs` has the rules, but nothing runs them.

## Deliberate deviations / notes

- Result messages for v1 commands stay Bangla (phone compatibility);
  new housekeeping messages and the unknown-command reply are plain
  English. GUI UI is English only; spoken commands unchanged.
- `language` config key kept for compatibility; new configs default
  to `"en"`.
- LAN address for the QR code uses the UDP-route trick (single best address), not
  v1's full interface ranking.
- Timestamps are local ISO-8601 with offset (chrono), 7 fractional
  digits like v1.
