# Floating button + voice — phone side and wire protocol

The Gemini Live session runs **on the PC**. The
phone is a thin audio endpoint: microphone PCM up, reply PCM down,
floating bubble UI, speech trigger and barge-in flush locally. The
Gemini API key never reaches the phone.

This document is the contract the PC side implements. The Dart
source of truth is `lib/protocol.dart` (`VoiceFrame`,
`PhoneMessages.voiceStart/voiceStop/voiceInterrupt`, and the
`voice_*` cases in `decodePcMessage`).

## What the user sees

- **Floating bubble** (native Kotlin foreground service, one window):
  56 dp round button, draggable, snaps to the nearest edge, position
  remembered. By default it stays below the status bar + camera
  cutout + mic-dot area; Settings → "Keep button below the camera
  notch" can turn that off. **Tap = talk** (the panel opens too, so
  Stop/Pause stay one tap away; while talking, tap only opens or
  closes the panel). Panel: connection + listening + brain status,
  last transcript line, Talk/Stop, Start/Stop always listening,
  Pause/Resume PC task and Stop PC task (shown while a task runs),
  Open app, Close, Hide. **Long-press = stop the PC task** and any
  voice session; the bubble itself stays (Hide removes it). The
  ring tells the truth: dark = ready, teal = the mic is live, a
  breathing white ring = the PC thinks or works, amber = paused or
  waiting for a yes, grey = no PC. Dart mirrors the brain state with the `setBrainState`
  method-channel call; the panel Pause/Resume/Stop emit
  `pauseRequested` / `resumeRequested` / `stopAllRequested` events.
- **Tap-to-talk is the default.** Always listening is an opt-in
  toggle in Settings → "Floating button & voice".
- **Always listening has no wake word yet.** The mic stays open and
  a local energy-based speech detector (adaptive noise floor, ~240 ms
  of clear speech) starts a session. A 600 ms pre-roll ring buffer
  keeps the first words. Before speech is detected, audio is
  discarded on the phone and nothing is sent. TV sound or other
  people talking can trigger a session; a speech-triggered session
  ends by itself after 15 s of silence (and no reply playing), then
  re-arms. Tap-started sessions run until the user or the PC ends
  them.
  - Why no wake phrase: openWakeWord's ready-made models are
    CC BY-NC-SA (non-commercial) and English-only, with no Android
    SDK; Porcupine is a paid commercial licence. Both break the
    zero-cost rule. A SpeechRecognizer restart loop was rejected:
    Android documents it as not for continuous recognition, it
    streams audio to a server, and words fall into restart gaps.
    Future path: train a custom openWakeWord model (licence-clean)
    and run it with ONNX Runtime in the same service.
- **Barge-in:** the PC decides (since 1.5.1). The phone keeps sending
  the microphone while a reply plays; the PC compares it with what it
  said and sends `voice_flush` when somebody else talks. Loudness
  alone took the speaker of the phone for the user. Capture uses `VOICE_COMMUNICATION`
  with echo cancellation / noise suppression / gain control when the
  phone offers them, speakerphone routing, and transient audio
  focus, all restored when the session ends.
- **Two languages**, Bangla and English, from Settings.

## Android rules that shape this

- "Display over other apps" (`SYSTEM_ALERT_WINDOW`) is special
  access: no pop-up, the user toggles it in Settings (Android 11+
  may open the full app list). The setup screen explains this first
  and the app re-checks on every resume.
- Android 14+: a `microphone` foreground service can only start
  while the app is visible with `RECORD_AUDIO` held. Always
  listening is therefore armed from inside the app. The service
  runs as `specialUse` (bubble only, mic off) and upgrades to
  `specialUse|microphone` while capturing; the notification text
  and the green mic dot always match reality. If the service is
  killed (OEM battery manager, reboot, swipe), listening stays off
  until the user opens the app again — no boot receiver, by design
  and by platform rule.
- The PC connection (direct WebSocket or relay) lives in the
  Flutter engine; the native service owns bubble + mic + speaker
  and talks to Dart over platform channels. If the app is swiped
  away, the bubble can survive but voice cannot: the panel says
  "Open the app and connect to your PC first." Backgrounded (not
  swiped) works: the foreground service keeps the process alive.

## Wire protocol (phone ⇄ PC, same WebSocket as everything else)

Backward compatible: new JSON types + binary frames. Old PC builds
drop binary frames and answer unknown JSON types with an error
result; the phone then reports "The PC did not start voice…" after
6 s instead of hanging. Old phone builds ignore `voice_*` JSON and
drop binary frames.

### JSON control messages

Phone → PC:

```jsonc
{"type":"voice_start","id":"v1","sessionId":123456,
 "quiet":false, // true: no reply sound comes back, only transcripts
 "format":"pcm_s16le","sampleRate":16000,"channels":1,"chunkMs":40}
{"type":"voice_interrupt","sessionId":123456}  // user talked over reply
{"type":"voice_stop","sessionId":123456}
```

PC → phone:

```jsonc
{"type":"voice_ready","sessionId":123456}       // Gemini session open, send audio
{"type":"voice_error","sessionId":123456,"message":"..."}  // plain English
{"type":"voice_state","sessionId":123456,
 "state":"listening"|"thinking"|"speaking"|"ended","message":"..."} // message optional
{"type":"voice_transcript","sessionId":123456,
 "role":"user"|"assistant","text":"...","final":true}
{"type":"voice_flush","sessionId":123456}       // drop queued reply audio now
```

Rules for the PC side:

- `sessionId` is chosen by the phone (positive 31-bit int), echoed
  in every reply message and every binary reply frame.
- Send `voice_ready` only when the Gemini Live session can accept
  audio. The phone buffers mic audio from the moment of the tap /
  speech trigger (pre-roll + up to ~3 s) and flushes it on
  `voice_ready`, so first words survive PC start-up.
- One voice session per phone connection. A second `voice_start`
  replaces the first. `voice_stop`, socket close, or Gemini session
  end must release the session; send `voice_state:"ended"` when the
  PC ends it by itself.
- On `voice_interrupt`, stop the current Gemini reply turn and send
  `voice_flush` (phone apps before 1.5.1 have flushed already; this covers
  audio still in flight).
- Reply frames go out at the speed of speech, about 0.7 s ahead, and
  messages that belong after them wait for them.
- `voice_transcript` with `final:true` is shown in the phone log
  and bubble panel. Partial transcripts (`final:false`) are
  accepted and ignored for now.
- Confirm/routine asks during voice keep using the existing
  `confirm` / `routine_proposal` messages; the phone shows them as
  dialogs when the app is open.

### Binary audio frames (both directions)

16-byte little-endian header + raw PCM payload:

| Bytes | Field | Value |
|---|---|---|
| 0..3 | magic | ASCII `RPA1` (0x52 0x50 0x41 0x31) |
| 4 | kind | 1 = mic phone→PC (16 kHz), 2 = reply PC→phone (24 kHz) |
| 5 | flags | bit0 = end of utterance/turn (optional hint); send 0 otherwise |
| 6..7 | header length | uint16 LE, always 16 today |
| 8..11 | sequence | uint32 LE, +1 per frame per direction |
| 12..15 | sessionId | uint32 LE, from `voice_start` |
| 16.. | payload | PCM signed 16-bit little-endian, mono |

Chunking: **40 ms frames.** Mic: 640 samples = 1280 bytes payload.
Reply: 960 samples = 1920 bytes payload. Do not send smaller
chunks: the relay allows 1800 messages/minute/socket and 40 ms is
1500/minute. (Running live screen at 10 fps at the same time over
the relay can exceed that limit — the relay limit may want raising
for voice, or live fps kept low during talk. Relay code is outside
the phone app.) The relay forwards binary frames verbatim and does
not queue them when the peer is offline; `voice_start` is not
queued either, so a sleeping PC never receives stale audio.

Rates: ~256 kbps up, ~384 kbps down before transport overhead.
No codec in v2; Opus on the phone⇄PC leg is a possible later step.

## Permissions the user must grant (in order)

1. **Display over other apps** — Settings list, find
   "SayDesk", turn on. (Bubble only; voice inside the app
   works without it.)
2. **Microphone** — normal pop-up.
3. **Notifications** — normal pop-up (Android 13+); without it the
   listening notification with its Stop button is hidden.
4. Optional, only if the phone brand kills the service: allow the
   app in battery settings / autostart. Not asked up front.

## Honest limits / not yet verified

- No real-device test yet: overlay drag/clamp on the user's phone,
  mic FGS upgrade from a bubble tap on their Android version,
  echo/barge-in behaviour on speaker, OEM (HyperOS) service
  killing, and an 8-hour screen-off battery soak all still need
  measuring. Battery wording in the app ("roughly 2–5% per hour")
  is a planning estimate from research, not a measurement.
- Speech trigger thresholds (RMS ≥ 900 and ≥ 4× noise floor) are
  starting values; they will need tuning on the real phone/room.
- Voice needs the PC reachable and a Gemini key saved on the PC;
  the phone cannot tell whether the key exists until `voice_ready`
  or `voice_error` arrives.
