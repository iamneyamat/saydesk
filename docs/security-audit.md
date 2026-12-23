# SayDesk security audit

Date: 2026-12-20
Scope: `windows-agent-rust/`, `phone-app/`, `relay/`, installer, GitHub workflows.
Method: static code review only. Nothing was built, run on a device, or pushed.
Line numbers are from the tree after the small fixes listed at the end.

## Status on 2026-12-22

The findings below are the audit as written on 2026-12-20. Since then, in the
source (not in any installed build yet):

| Finding | Now |
|---|---|
| C1 relay plaintext | Closed for the new apps: `agent-core/src/secure.rs` encrypts Wi-Fi and relay with keys both ends derive from the pairing code. Checked over the running relay. An old phone app still talks plain text until the PC has seen one encrypted connection; after that plain text is refused. No forward secrecy: someone who learns the code can read traffic they recorded earlier. |
| H1 verifier can sign in | Open. Someone who reads the relay's storage can sign in to the room, but cannot read or make encrypted messages. They can still cut the connection. |
| H2 first registration wins | Open. The result is the same: a blocked room, not access. A new pairing code gives a new room. |
| H3 code stored in plain text | PC: encrypted for the Windows user (DPAPI) from the first start. Phone: still in the app's private storage, with Android backup off; not in Keystore. No per-phone revocation; New code disconnects every phone. |
| H4 Wi-Fi plaintext and guessing | Encrypted as in C1. Ten wrong codes from one address close the door for 60 seconds, at most 48 connections, the code is no longer accepted in a URL, no CORS headers. |
| H5 permission gate | Permission switches apply to every source in the dispatcher. With nobody there to say yes, a command that needs a yes is refused. A yes counts for that exact command and its values, not for the next file. Still open: a yes to a click counts for the same button name until the task ends. |
| H6 short codes | New codes have 20 characters. A short code from an old version is still accepted; New code replaces it. |

## Verdict

SayDesk works as a personal remote-control tool, but it is not yet safe to
describe as strongly authenticated or private. Three facts drive most of the
risk:

1. Relay traffic is plaintext to the relay. Whoever controls the Worker can
   read screen frames, voice, commands and results, and can inject frames.
2. One permanent pairing code is the whole identity system. It sits in
   plaintext on the PC and the phone, inside the QR code, with no per-device
   revocation.
3. The AI paths (brain loop, planner, live voice) can type and press Enter.
   Until this audit, opening PowerShell and typing a command needed no
   confirmation that showed the command.

`docs/RELAY-SECURITY.md` describes the right target design (device identity
keys, one-time pairing, SAS, E2E encryption, Keystore/DPAPI, permission
tiers). The code does not implement it yet. Treat that document as a plan,
not as current behavior.

## Findings by severity

### Critical

**C1. No end-to-end encryption on the relay; frames are plaintext and injectable.**
`windows-agent-rust/crates/agent-core/src/relay.rs:5-8` says this plainly.
`relay/src/index.js` forwards text/binary frames verbatim after HMAC auth
(`forwardToPeer`, line 376; queueing lines 339-350). Queued `command`/`hello`
frames are stored plaintext in Durable Object storage for up to 15 minutes
(`relay/src/index.js:30,343-348`). TLS only protects the hop to Cloudflare.
A compromised or malicious Worker (or anyone who can deploy to that account)
can read live-screen JPEGs, screenshots, mic audio, transcripts, commands and
results, inject commands toward the PC as if from the phone, inject fake
results toward the phone, and answer confirmation prompts.
Fix: real E2E encryption with authenticated peer identity keys (the design in
`docs/RELAY-SECURITY.md`). Nothing short of that closes this.

**C2. AI prompt injection could reach a shell with no meaningful confirmation.**
`known_app()` maps `cmd`, `powershell`, `terminal`/`wt`
(`windows-agent-rust/crates/agent-core/src/platform_windows.rs:75-77`).
Planner/brain validation blocked shell metacharacters in app names but not
shell app names themselves. Brain confirmation
(`windows-agent-rust/crates/agent-core/src/brain.rs:366`) did not ask for
`OpenApp`, `TypeText`, or `KeyPress enter`, and `type_text` turns newline
into Enter (`platform_windows.rs:1053`). So text on a webpage, document or
screenshot could steer the model to: open PowerShell, type a command, press
Enter — with no prompt showing the command. The one-shot planner asked, but
its prompt listed only command names, not parameters, so the user approved
blind. Live-voice tool calls skipped plan validation entirely.
Fixed in this audit (see Fixes). Residual: typing into an already-open
terminal, or clicking through a GUI installer, is still possible; Enter and
newline-typing now ask first, which is a speed bump, not a sandbox.

### High

**H1. The relay "verifier" is password-equivalent.**
Room and verifier are SHA-256 derivations of the pairing code
(`relay.rs:39-65`, `phone-app/lib/connection/relay_connection.dart:31-50`),
and the HMAC key is the verifier itself. The server stores the verifier
(`relay/src/index.js:124-129`). Anyone who reads Durable Object storage can
compute valid proofs as either `pc` or `phone`, purge the room, and
impersonate both sides. A stored value that can authenticate is not a
verifier in the usual sense.
Fix: asymmetric device keys (server stores public keys only) or a PAKE.

**H2. Relay registration is first-come and self-referential.**
`register()` accepts any 64-hex verifier for an unregistered room if the
request proves knowledge of that same verifier
(`relay/src/index.js:110-131`). That proves possession of the submitted
value, not of the pairing code. Room IDs travel in URLs
(`/agent?room=...`, `/register?room=...`), so a leaked room ID before first
registration lets an attacker squat the room permanently; purge needs the
squatter's verifier.
Fix: bind registration to a one-time pairing token issued by the PC, or to
the device identity key from H1.

**H3. Pairing code is a permanent bearer credential, stored plaintext.**
PC: serialized into `%APPDATA%\RemotePcAgent\config.json`
(`windows-agent-rust/crates/agent-core/src/config.rs:20-35,86-104`).
Phone: JSON in `SharedPreferences`, no Keystore-backed storage
(`phone-app/lib/state/app_controller.dart:178-185,702-705`).
QR contains the code itself, no expiry or one-time token
(`windows-agent-rust/crates/agent-core/src/protocol.rs:374-388`).
The code is also shown in the GUI with a Copy button
(`windows-agent-rust/crates/agent-app/src/main.rs:117`,
`ui/app.slint:993-1015`). A photo of the QR is permanent access until the
code is regenerated; regeneration abandons the old relay room instead of
purging it (`windows-agent-rust/crates/agent-core/src/agent.rs:138-139`), so
the old verifier and any queued frames stay server-side. There is no
per-phone revocation and no app lock/biometric gate on the phone: an
unlocked phone with saved pairing is full PC control.
Fix: short-lived one-time pairing token in QR, per-device credentials,
DPAPI/Keystore storage, purge on regenerate, optional phone app lock.

**H4. Direct LAN mode is plaintext, broadly bound, and unthrottled.**
The server binds `0.0.0.0:<port>` (`agent.rs:229`). The phone sends the
pairing code in a `ws://` hello; legacy HTTP on the same port accepts the
token in `X-Agent-Token` or `?token=` query, and WebSocket accepts a query
token too (`windows-agent-rust/crates/agent-core/src/server.rs:695-730`).
Query tokens leak through logs and screenshots. CORS is `*` on HTTP
responses. `GET /`, `/health` (machine name, version) and `/commands` need
no auth. There is no rate limit, lockout, or connection cap; one hello per
socket plus a 500 ms delay does not stop parallel guessing. With a fresh
20-character code guessing is impractical, but a legacy short code (H6) on
a shared LAN is a real exposure, and LAN sniffing reveals the code and all
screen/command traffic.
Fix: TLS or a noise-style encrypted channel for LAN too, drop query-token
auth and legacy HTTP, add auth-failure throttling and a connection cap.

**H5. Permission gate is narrow, and the GUI permission toggles do not govern
phone/brain paths.**
Gated commands are only sleep, lock, empty Recycle Bin, empty temp files,
restart, shutdown, zip, rename
(`windows-agent-rust/crates/agent-core/src/catalog.rs:52-95`). Ungated:
type, key press, clipboard read/write, screenshot/live stream, open
app/URL/folder, file search, create folder, routine enable/disable, mouse
move/scroll; dangerous-but-ungated in direct execution: close app, mouse
click, Wi-Fi control. The gate fails open when no confirm hub is wired
(`dispatcher.rs:711-730`, comment says console/test-page behavior), and
`source == "routine"` / `"brain-confirmed"` bypass it. Brain confirm caching
is by command name / click label / key combo only
(`brain.rs:1365-1379`), so approving one rename or one "Delete" click
pre-approves different ones later in the task. The Permissions screen
toggles are enforced only in live-voice dispatch
(`windows-agent-rust/crates/agent-app/src/core_adapter.rs:705-760`); phone
commands, planner and brain ignore them. Turning off "See the screen" does
not stop the phone from streaming. That is a false sense of control.
Fix: enforce permissions in the core dispatcher for every source; cache
confirmations by exact parameters; fail closed without a hub on any network
path; widen the gated set (clipboard read, close app, Wi-Fi at minimum).

**H6. Legacy short pairing codes are kept, and only warned about.**
New codes are 20 chars from a 31-char alphabet (~99 bits, rejection
sampling) — good. But `repair()` deliberately keeps an existing short code
(`config.rs:66-80`) and `short_code_warning()` only warns; it does not block
relay use. Phone/manual pairing accepts any non-empty code. A short code
plus relay HMAC proofs is offline-guessable if a proof is captured, and
online-guessable against the LAN server (H4).
Fix: force regeneration below a minimum length, with a clear one-time
message; reject short codes on the phone.

### Medium

**M1. Unauthenticated LAN sessions received confirm/brain broadcasts.**
`run_session` registered every session with the confirm hub before auth, so
an unauthenticated LAN client received confirm prompts, routine proposals,
brain progress and brain questions (with IDs), and counted as a present
phone. It could not directly answer (non-hello frames are rejected pre-auth),
so this was an information leak and a false-presence problem, not a direct
approval bypass. Fixed in this audit. Remaining: any authenticated session
can answer any pending confirm; confirms are not bound to the originating
session/device. The relay bridge session also counts as a present phone
even when no phone peer is online, so gated commands wait out the full
timeout instead of denying immediately.

**M2. Screen masking is foreground-only heuristics.**
`masking.rs:111-165` classifies the foreground window by input desktop,
process name, title/class, and native `Edit` controls with `ES_PASSWORD`
(`platform_windows.rs:1251-1282`). Good: non-Default input desktop fails
closed to full-frame mask, capture failure returns a masked placeholder,
masked brain captures are withheld from the provider. Gaps: sensitive
windows on another monitor, behind the foreground window, or in
notifications/toasts are not classified; browser password fields are not
native Edit controls; generic sign-in pages are explicitly unmasked
(`masking.rs:315` test); title keywords miss local-language and
innocuous-title banking/payment/OTP screens; process name comes from a
PowerShell call that can fail; classify-before/after still leaves a race.
Vision-click locate sends the (rect-masked) capture to Gemini, unlike the
brain loop which withholds masked frames entirely. Masking can be switched
off in plaintext config.
Fix: classify all visible windows on all monitors, treat browser credential
UI as sensitive, withhold masked frames from every provider path.

**M3. Always-listening overlay has no wake word or speaker check.**
Armed mode keeps the mic open with local RMS speech detection; any clear
speech — another person, TV, a video — starts a session, and ~600 ms of
pre-roll audio is sent with it
(`phone-app/android/app/src/main/kotlin/com/neyamat/remote_pc_agent/overlay/OverlayService.kt:44-52,495-524,1201-1206`).
Audio streams phone → PC → Gemini Live, and live-voice tools can type,
click and open apps. The service is not exported and the notification/bubble
show listening state with stop controls — that part is right. Permissions
are broad but mostly justified (mic, overlay, foreground-service
microphone/special-use, notifications, camera for QR):
`phone-app/android/app/src/main/AndroidManifest.xml:3-21`.
Fix: wake word or push-to-talk as the default; speaker verification if
always-listening stays; make the armed state impossible to miss.

**M4. QR/relay URL trust allows downgrade and fake-server pairing.**
The phone trusts a QR after checking `app == "remote-pc-agent"` or the
`rpca://` scheme; there is no signature or PC identity check. The relay URL
inside can point anywhere, and insecure schemes were accepted on both sides:
Rust mapped `ws://`→`http://` for register (`relay.rs:82-105`), the phone
maps `http`/`ws` to `ws` (`relay_connection.dart:146-159`), and the GUI
accepted `http://` relay URLs. Android `usesCleartextTraffic="true"` is
global, not scoped by a network security config
(`AndroidManifest.xml:26`). A malicious QR can pair the phone to a fake
PC/relay, harvest commands, show fake confirm dialogs, or collect HMAC
proofs. This audit made the GUI require `https://`; phone-side and
config-file downgrade paths remain.
Fix: require https/wss for relay everywhere (localhost dev exception only),
scope cleartext to LAN hosts, show the relay host during pairing.

**M5. Installer and APK trust is not production-grade.**
No auto-update exists, which avoids update-channel RCE but makes security
fixes easy to miss. The Inno Setup installer is per-user
(`PrivilegesRequired=lowest`, `windows-agent-rust/installer/SayDesk.iss:36`),
unsigned (no SignTool config), allows downgrade (`ignoreversion`, line 89),
defaults autostart on (line 84), and uninstall leaves config, pairing code,
recipes, history, logs, the DPAPI key file and Credential Manager entries
behind. A per-user install dir is writable by same-user processes, so
same-user malware can replace the exe and persist via autostart — a known
tradeoff, but it matters for a remote-control agent. The Android release
build is debug-signed (`phone-app/android/app/build.gradle.kts:35-36`), so
release identity/update trust is not real. GitHub Actions use mutable tags
(`actions/checkout@v4`, `subosito/flutter-action@v2`, etc.), not pinned SHAs,
and `windows-agent.yml` still builds the old .NET agent, so Rust release
builds may have no CI coverage at all.
Fix: code-sign installer + exe, real Android release keystore, pin action
SHAs, uninstall cleanup prompt, signed update channel when updates exist.

**M6. Claude Code / `agy` subprocess is unconstrained.**
The prompt (system instructions + goal + history) is passed as a command-line
argument (`windows-agent-rust/crates/agent-app/src/providers/mod.rs:485-489,521-524`),
visible to other local processes. Working directory is inherited; no sandbox,
tool restriction, permission mode, or environment scrubbing was found. If
the user's CLI config enables file/shell tools, prompt injection through
goal/history/screen context can act outside SayDesk's catalog and gates.
Binary discovery searches PATH and user folders including `.cmd`/`.bat`, so a
planted `claude.cmd` earlier in the search order would be run (same-user
threat). `run_capture()` reads stdout only after exit, so a verbose child
can deadlock on a full pipe until timeout.
Fix: run the CLI with the most restrictive tool/permission flags available,
in a scratch directory, with a scrubbed environment; resolve binaries from
known install paths.

**M7. Sensitive content in plaintext files and logs.**
Recipes store goal text and typed text verbatim
(`brain.rs:958-973`); recipe matching is 0.55 word-overlap, first replay
asks, later replays do not ask for the whole recipe, and click coordinates
replay blindly against a changed screen. A prompt-injected or mistaken
successful run can persist as a recipe. The action log stored the first 200
chars of free-text commands verbatim (fixed in this audit to length-only);
short URL/path/name params and 300 chars of result message are still logged,
beside the exe, daily files, no rotation/retention
(`windows-agent-rust/crates/agent-core/src/action_log.rs`). Routine history
stores safe keys only — good — but `history.json` is plaintext and the
scheduler replays the command name from file with gate bypass
(`dispatcher.rs:1063-1080`); tampering impact needs runtime verification.
Fix: redact/encrypt recipes or drop typed text from them, log retention,
re-confirm recipes whose steps type/click.

**M8. Command/path injection surface beyond the shell chain.**
`shell_open()` runs `cmd /C start "" <target>`
(`platform_windows.rs:48-59`) for apps, URLs, folders, shortcuts and
protocol handlers. Rust's Windows quoting plus `cmd.exe` parsing is a known
sharp edge; no definite `&` injection was verified statically, and planner
validation blocks most metacharacters, but direct/live paths historically
bypassed that validation (live now validates; direct authenticated commands
still do not). `open_app` substring-matches Start Menu/Desktop `.lnk`
files; uninstall shortcuts are penalized, not excluded, so a vague name can
launch the wrong thing. `open_url` validation is weak (no real URL parse,
credentials/private hosts not rejected outside the planner, and the
planner's host check is simplistic). `rename_path`/`zip_path` accept
absolute paths with environment-variable expansion; planner blocks UNC and
wildcards, direct paths do not get that check. `search_file` reveals names,
paths, sizes and times. `empty_temp_files` recursive delete and
symlink/junction behavior need runtime verification. Vision-click pending
state is global, 90 s expiry, not bound to a session, and a plain "yes"
text message resolves it (`parser.rs:135-141`); the risk label shown is
model-supplied, so a destructive control can be described as harmless.
Fix: `ShellExecuteW` with validated targets, real URL parsing, one
validation layer for every structured entry point, bind vision pending to
the requesting session.

**M9. Relay/DoS details.**
HTTP proofs (register/purge/TURN) are `HMAC(verifier, "<role>:<ts>")` with a
2-minute window and no server nonce or replay cache
(`relay/src/index.js:32,438-452`); a captured proof replays inside the
window. WebSocket auth is better: fresh 32-byte server nonce, role/ts/nonce
bound, timing-safe compare, auth timeout. Auth-failure limiting is per
room+IP (10/10 min → 15 min block), so shared CGNAT IPs can block each
other and distributed IPs bypass it; the strong code is the real defense.
Message-rate limiting is in-memory and resets on Durable Object hibernation.
Queued commands execute up to 15 minutes late when the PC wakes; only
`command`/`hello` queue, not clicks/streams — good. Direct server: text
frames capped at 1 MB in session, binary frames not size-checked before the
session channel, no connection cap.
Fix: nonce-bound HTTP proofs or short-lived signed requests; connection and
binary-frame caps on the LAN server.

### Low

- **L1. ChatGPT OAuth leftovers.** PKCE S256, state/nonce, RS256/JWKS/issuer/
  audience/expiry validation are done right. But sign-out deletes the local
  record only, with no revocation call
  (`windows-agent-rust/crates/agent-app/src/providers/chatgpt.rs:159-170`);
  re-sign-in puts `id_token_hint` and `login_hint` (email) in the authorize
  URL query (lines 212-215), where they can persist in browser history;
  refresh does not re-validate a returned ID token/subject; an empty ID
  token is accepted. The stored record (email, subject, ID/access/refresh
  tokens) lives in Credential Manager — right place, wide contents.
- **L2. Two Gemini secret stores.** GUI/planner/live voice use keyring →
  Windows Credential Manager (`agent-app/Cargo.toml:51`,
  `providers/secret_store.rs:123-170`) with read-back verification and
  name-only logging — good. Agent-core also has a DPAPI file store
  (`config.rs:172-245`) exposed via `AgentHandle::secret_store()` with no
  caller found; if a v1 `gemini-key.dpapi` exists, deleting the key in the
  GUI and uninstalling both leave it. DPAPI CurrentUser protects it from
  other users, not from same-user processes. Provider keys are sent in
  headers, not URLs, and provider errors are sanitized for the exact secret
  before logging — good. `CachedStore` holds plaintext secrets in process
  memory for the run; normal, but crash dumps would expose them.
- **L3. No hardcoded secrets found** in the source tree by pattern scan
  (Google/OpenAI/Anthropic/GitHub key shapes, private keys). `.gitignore`
  covers build output and logs but not config/key files by name; keep it
  that way if runtime files ever land in the tree.
- **L4. Confirm/question IDs were 32-bit** with ignored RNG failure
  (predictable `00000000` possible). Fixed in this audit to 128-bit,
  fail-closed. Pairing-code generation fell back to time-derived bytes on
  RNG failure; also fixed to fail closed.

## What is already done right

- New pairing codes: ~99 bits, crypto random, rejection sampling.
- Relay WS auth: server nonce, HMAC-SHA256, timestamp window, timing-safe
  compare, auth timeout, per-room/IP failure limiting; clients cannot spoof
  `__relay` control frames.
- Relay queue: command/hello only, 15-minute TTL, count/size caps.
- Provider keys in Credential Manager/DPAPI, sent in headers, sanitized in
  error logs; secret store read-back verification.
- ChatGPT OAuth: PKCE, state, nonce, ID-token signature/claims validation.
- Brain/planner allowlist with parameter allowlist and step cap; brain loop
  blocks clipboard read, screenshot, raw mouse click and vision click as
  catalog steps; masked captures withheld from the provider.
- Confirm timeout/denial/no-phone denies gated commands when a hub exists.
- `close_app` uses `CloseMainWindow`, not process kill.
- Routine history stores safe keys only.
- Overlay service not exported; listening state visible with stop controls.

## Fixes applied in this audit (not built, not pushed)

Small, local changes only. They need a build and a phone/PC test before
anyone calls them done.

1. `config.rs:130` — pairing-code generation fails closed on RNG failure
   instead of minting a time-derived code.
2. `protocol.rs:63-69` — confirm/question/session IDs are 128-bit and
   fail closed instead of 32-bit with ignored RNG failure.
3. `dispatcher.rs:1152-1210` — planner/brain validation rejects shell and
   script-host app names (`cmd`, `powershell`, `pwsh`, `terminal`, `wt`,
   `bash`, `wsl`, `wscript`, `cscript`, `mshta`, `rundll32`, `regedit`,
   `command prompt`); `win+r` / `ctrl+alt+delete` checks now normalize
   spacing and part order.
4. `brain.rs:388-418` — brain asks before Enter, before typing text that
   contains newline (shows length, not text), and before opening a shell.
5. `dispatcher.rs:997,1163-1180,1306-1320` — planner confirmation lists
   each step with its parameters (typed/clipboard text as length only);
   typed text containing Enter is a danger reason.
6. `dispatcher.rs:315-340` — zip/rename gate prompts name the exact path
   and new name.
7. `server.rs:52-66,196-201` — sessions join the confirm hub only after
   authentication (relay bridge unchanged).
8. `core_adapter.rs:590,713-724` — GUI relay URL must be `https://`;
   live-voice tool calls go through the same plan validation as
   planner/brain steps (`stop` exempt).
9. `action_log.rs` — free-text commands are logged as `[N chars]`, not
   verbatim. Side effect: GUI history titles for free-text commands become
   less descriptive.
10. `AndroidManifest.xml:26` — `android:allowBackup="false"` so pairing in
    SharedPreferences is excluded from Android backup.

Known behavior changes to verify on device: voice "open terminal" will now
be refused by validation; brain tasks that press Enter will ask once per
exact action; free-text history titles change; relay URLs saved as
`http://` in an existing config still load (only new GUI saves are checked).

## Priority order from here

1. E2E encryption + device identity keys + per-device revocation (C1, H1,
   H2, H3). This is the design already written in `docs/RELAY-SECURITY.md`.
2. Enforce GUI permissions in the core dispatcher for all sources; widen
   the gated set; exact-parameter confirm caching (H5).
3. Short-lived QR pairing token, secure storage on both ends, purge old
   room on regenerate, force-regenerate short codes (H3, H6).
4. LAN channel encryption, drop query-token/legacy HTTP, throttling (H4).
5. Masking across all visible windows/monitors; withhold masked frames
   from vision locate too (M2).
6. Wake word or push-to-talk default for the overlay (M3).
7. Signed installer/APK, pinned CI actions, uninstall cleanup (M5).
8. Recipe/log redaction and retention; constrain CLI subprocesses (M6, M7).
