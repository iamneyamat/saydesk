# Contributing to SayDesk

Thanks for helping. SayDesk is small, and a clear bug report is as valuable as code.

## Report a bug

Open an issue and include:

- The exact words you said or typed (Bangla, English, or Banglish, exactly as given).
- What SayDesk understood or did.
- What you expected instead.
- Your microphone type, for voice problems (laptop mic, headset, phone).
- Whether you were at the PC or on the phone, same Wi-Fi or away from home.
- A screenshot if the problem is visible. Hide pairing codes, keys, and personal content first.

## Send code

1. Fork the repo and make a branch.
2. Keep changes focused: one fix or one feature per pull request.
3. Add a test with the exact command string when you fix command understanding.
4. Run the tests before opening the pull request:
   - PC app: `cd windows-agent-rust && cargo test --workspace`
   - Phone app: `cd phone-app && flutter analyze && flutter test --exclude-tags golden`. The `golden` tests compare screenshots and match only on the Windows PC they were made on.
   - Relay: `node --test relay/test/relay.test.mjs`
5. Describe what you tested on a real PC or phone, and what you could not test.

## Rules that keep SayDesk safe

- No dead buttons and no "Coming soon" placeholders. If a control is shown, it must work.
- Permission gates stay on every path: desk, phone, brain, routines, and live voice.
- Sensitive-screen masking stays fail-closed.
- Secrets never go in code, logs, issues, or chat. Keys belong in Windows Credential Manager or your own relay secrets.
- The PC and phone apps use the same wording for the same thing. Every text is in simple English and in the Bangla people speak; commands may be Bangla, English, or Banglish.
- Do not add a Claude.ai subscription login. Anthropic does not allow third-party apps to offer it. Claude Code and API keys are the supported routes.

## Help wanted

Good first changes:

- More ways to say a command in Bangla and Banglish. Add the phrase to
  `windows-agent-rust/crates/agent-core/tests/phrase_list.txt` with a fix
  in `parser.rs`.
- Trying SayDesk on other PCs and phones and reporting what breaks.
- English versions of the design notes that are only in Bangla.

Bigger jobs. Please open an issue first so we can agree on the approach:

- **Better local speech-to-text.** Whisper runs on the PC now
  (`agent-app/src/speech.rs`), but it was tested with recordings, not
  with many people. Bangla accuracy and speed on an ordinary PC are the
  hard part.
- **Wake word.** "Hey SayDesk" works on the PC with the small Whisper
  model (`agent-app/src/live/called.rs`), and
  what follows the name can be Bangla when Gemini listens. A better model must be free to ship under MIT. The phone has
  no wake word.
- **Waking a sleeping PC from outside.** The phone can wake it on the same
  Wi-Fi. `agent-core/src/wake.rs` decides when a PC would check the relay,
  but nothing in the app runs it yet.
- **macOS and Linux.** `agent-core` has a `Platform` trait; only the
  Windows side is real. On other systems most commands return an error.
- **Signed installer and automatic updates.** The installer script is
  `windows-agent-rust/installer/SayDesk.iss`. A certificate costs money.
