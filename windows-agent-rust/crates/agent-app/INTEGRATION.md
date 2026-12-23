# agent-app integration status

The GUI, providers, and live voice depend only on `adapter::CoreAdapter`
(src/adapter.rs). The default implementation is the real core:
`src/core_adapter.rs::RealCoreAdapter` (cargo feature `core`, on by
default). `MockAdapter` is the standalone demo, selected only by the
`--mock` flag (or a `--no-default-features` build).

## Wired

- **Lifecycle**: `start/stop` -> `AgentHandle::start/stop` on an owned
  tokio runtime (LAN server + relay + routine scheduler). The app
  auto-starts the core on launch; the GUI Start/Stop button toggles
  it. Pairing-code regeneration and relay-URL changes persist to the
  core config.json and restart the agent if running.
- **Status**: running, phone sessions, relay state/URL, PC name, LAN
  address, pairing code, PC lock state (`awake/locked/sleeping`),
  active planner name, brain line + strength note from the same
  router the loop uses, loop progress, and the pending confirm
  prompt — all in `StatusSnapshot`, refreshed by the GUI timer.
- **Pairing**: QR payload is core's exact v1 JSON
  (`AgentHandle::pairing_payload().to_qr_json()`), including
  mode/relayUrl when a relay is set.
- **Goals / brain loop**: `execute_goal` (DeskType),
  `execute_goal_from` (DeskVoice from the live-voice `do_task` tool,
  Phone from phone voice) -> `Dispatcher::execute_brain_goal_from`
  with a desk `PhoneChannel`: progress feeds the GUI loop bar,
  destructive-step confirmations show in the GUI Yes/No banner
  (`answer_confirmation`), clarification questions show in the loop
  bar answer box (`answer_clarification`). Desk goals also mirror to
  the phone and either surface can answer (core DualSurfaceChannel).
  With no brain connected, parser-known text and the one-shot planner
  still run through the text path; otherwise the loop's plain-English
  no-brain message is shown.
- **Planner router**: `providers::planner::brain_router(secrets)` ->
  `dispatcher.set_brain(BrainRuntime::with_file_recipes(router,
  BrainConfig::default()))` plus `set_planner(primary)` for one-shot
  plans and vision locate. Refreshed at startup, on provider
  key/sign-in changes, on Start, and before every goal. The runtime
  is installed even with an empty router so saved recipes replay
  with no brain connected.
- **Live-voice function calls** -> `Dispatcher::execute_structured`
  (aliases `clean_temp_files/lock_pc/sleep_pc` and voice arg shapes
  `key/direction/action:"50"` normalized to catalog params).
  Housekeeping (`catalog::is_gated`) from desk/GUI returns
  `NeedsConfirmation` first; after the GUI Yes it runs with source
  `brain-confirmed` so the core phone gate does not ask twice.
  `vision_click`'s core two-step confirm rides the same banner.
  Unknown commands return `adapter::unknown_command_message`.
- **Phone voice**: core routes `voice_start`, mic RPA1 frames,
  `voice_interrupt`, `voice_stop` to our `LiveVoiceHandler`
  (`dispatcher.set_live_voice`). It runs the existing
  `live::phone_voice::PhoneVoiceBridge` with a `VoiceDownlink` over
  the core session socket (`VoiceSink`): voice_ready / voice_state /
  voice_transcript / voice_flush / voice_error JSON and RPA1 reply
  frames (kind=2, 40 ms chunks) go down the direct or relay socket;
  relay forwards binary verbatim. Core caps live-screen at 2 fps
  while a voice session is open. Phone-voice housekeeping goes
  straight to the core dispatcher, whose gate broadcasts the
  existing `confirm` message to the phone and waits for
  `confirm_result`. Phone `do_task` goals are tagged Phone.
- **Settings/permissions**: persisted in core config.json (v1 keys
  `maskSensitive`, `wakePoll*`; extra keys `guiPermissions`,
  `closeToTray`, `speakReplies`, `wakePhrase`, `hotkey` preserved by
  core save). Hide-private-screen applies live (core MaskToggle
  re-reads the file). Start-with-Windows uses the core HKCU Run-key
  helper on Windows. Permission toggles are enforced on the adapter
  dispatch path (desk voice / GUI / provider calls).
- **History/activity**: core action log (`logs/actions-<today>.log`
  beside the exe) parsed into rows; activity prepends session events
  (start/stop/pairing/goal). Typed/clipboard params are already
  redacted by the core log.
- **Stop**: `stop_current_task` -> `dispatcher.stop_current()` plus
  resolving any GUI confirm/question wait so the loop unblocks at
  once.

Provider error rule (unchanged): real HTTP status + provider message
+ plain-English explanation + fix hint in the UI card, notice bar,
and `logs/provider-errors.log`. Keys are sanitized out and never
logged. Retry only 429/503 with backoff. Gemini models:
`gemini-3.5-flash-lite` primary, `gemini-3.8-flash` fallback/vision,
`gemini-live-1` live voice.

## Still stubbed / known limits (honest list)

- **Phone-originated brain goals** (unknown phone text): progress,
  clarification and confirmations go to the phone only; the GUI loop
  bar/banner does not mirror them. Core's DualSurfaceChannel excludes
  the desk surface for Phone goals and there is no observer API.
  Desk goals do mirror to both.
- **Phone-voice housekeeping confirm** shows on the phone only, not
  the GUI banner (no core confirm-observer hook). Desk-voice
  housekeeping asks the GUI only, not the phone.
- **Permission toggles** do not gate phone structured commands or
  brain-loop executor steps (core has no permission-config hook);
  gated commands still always ask for confirmation on those paths.
- **Wake poll**: wake settings persist, but `AgentHandle` never arms
  the waitable timer or runs the relay wake-poll loop (core-side
  missing loop), so wake-from-sleep is not functional yet.
- **Speak-replies / wake-phrase toggles** persist only; there is no
  TTS or wake-phrase listener. Desk live-voice replies always play
  on the PC speaker (Windows).
- **Checklist** power/sign-in rows have no real done-state (core has
  no read API); they open the ms-settings page and stay unchecked.
  Only the relay row is real.
- **Phone identity**: name is generic ("Your phone"), paired means
  "seen this run", last-connected is session-scoped (core sessions
  carry no device name or history).
- **History** is today's action-log file only (core `recent()`).
- **`set_phone_audio_sink`** is a legacy seam: stored, never fed.
  Phone audio really arrives through the core LiveVoiceHandler.
  Desk and phone live sessions can run at the same time (two Gemini
  sessions); there is no arbitration.
- **Voice fps cap** is owned by the core server; if the Gemini
  session ends by itself the 2 fps cap stays until the phone sends
  `voice_stop` or disconnects. Interrupt sends `voice_flush` twice
  (core + bridge); harmless.
- **Planner HTTP calls block tokio workers** (`plan_step`/`plan` do
  synchronous ureq inside the future; 4 runtime workers mitigate).
  Planner errors reach the brain loop as transport-wrapped text
  (the formatted message still carries status + fix hint).
- **Ollama** is detected on the Connect AI screen but is not in the
  brain router/planner set.
- **Gemini key storage split**: the GUI store (Windows Credential
  Manager) is what planner/voice use; the v1 DPAPI
  `gemini-key.dpapi` file core can read is not migrated, so the key
  must be pasted once in the v2 GUI.
- **Current task** shows the brain goal only; a structured command
  in flight is not exposed by the dispatcher.
- One pending GUI confirm and one pending clarification at a time;
  a second registration resolves the first as denied/no-answer.
- Windows runtime behavior is unverified: the crate type-checks for
  `x86_64-pc-windows-gnu` (stub mingw, no link) and tests run on
  Linux against the stub platform.
