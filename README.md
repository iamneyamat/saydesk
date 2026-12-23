# SayDesk: talk to your PC, from your desk or from anywhere

<p align="center"><img src="assets/logo.png" alt="SayDesk mascot" width="180"></p>

**SayDesk is a voice assistant that uses your Windows PC for you.** Say what you want in Bangla, English, or Banglish, and it opens apps, writes, clicks, and types while you watch. It works at the PC, and it also works from your phone when you are away from home, even if your home internet has a shared IP (CGNAT). It is free, MIT licensed, and the PC app is written in Rust.

**Download:** see [Releases](../../releases) for `SayDesk-Setup.exe` (Windows) and the phone APK (Android).

> **This is an early release.** The owner uses it on his own PC and phone, and the main paths work there. Other PCs, other phones, and long messy tasks will still find rough edges. Bug reports with the exact words you said help the most.

## What it looks like

![SayDesk home screen](docs/screenshots/home.png)

*The PC app. The mascot also lives in a small notch at the top centre of the screen, so you can talk to it without opening the window.*

![Live voice screen](docs/screenshots/live.png)

*Live voice at the PC. Nothing is heard until you press Start listening. On the phone, the same brain answers, with the PC screen shown live and a red Stop button always in reach.*

## How it works

1. **You say it.** At the PC, press Talk or the hotkey and speak, or type. From the phone, speak or type the same way. Bangla, English, and Banglish all work, including messy, roundabout sentences.
2. **It understands.** Everyday commands like "Notepad kholo", "volume 50", or "Recycle Bin clear koro" run locally with no AI at all. Bigger jobs go to the AI you connected.
3. **It does it.** It looks at the screen, takes one step, checks the result, and continues until the job is done. Progress shows in plain words.
4. **It tells you** what happened, on screen and, if you turn it on, out loud.

## You stay in control

- Deleting, emptying the Recycle Bin, sending, paying, restarting, and shutting down wait for your Yes first, on the PC notch, the phone bubble, or a notification.
- Moving the mouse or typing pauses it. Esc twice, or the Stop button, stops it at once.
- Password, OTP, and banking screens are masked by default, and you can list apps that are never captured.
- Private mode blocks every cloud service. Built-in commands still work.
- Every action is written to a local log you can read.

## Connect an AI (optional, your own account or key)

Built-in commands need no AI. For bigger tasks, connect one of these in Settings. Keys are stored in Windows Credential Manager on your PC, never in this repo and never sent anywhere except to that provider.

- **Gemini** with a free key from Google AI Studio. This also powers live voice. Easiest place to start: get the key, paste it in Settings, press Talk.
- **ChatGPT** with the official Sign in with ChatGPT flow. No key to copy.
- **Claude Code** by connecting the real Claude Code program, or a Claude API key.
- **Other providers** through an OpenAI-compatible endpoint (OpenRouter, DeepSeek, Groq, and similar), or a **local model** through Ollama, where nothing leaves your PC.

Step-by-step instructions for every option, including what to do when a key is rejected or a limit runs out: [docs/SETUP-AI.md](docs/SETUP-AI.md).

## Install

1. Download `SayDesk-Setup.exe` from [Releases](../../releases) and run it. Next, Next, Install. The installer is not code-signed yet, so Windows SmartScreen may warn you; choose "More info" then "Run anyway" if you trust the download.
2. The first-run wizard walks you through connecting an AI (optional), testing the microphone, choosing the floating window style, and pairing your phone.
3. Install the APK on your Android phone (allow installs from your browser or file manager when Android asks), open it, and scan the pairing QR code on the PC. On the same Wi-Fi, that is all you need.

### Using it away from home

Home connections often use a shared IP, so the phone cannot reach the PC directly. SayDesk solves this with a small relay: the PC and the phone both connect out to the relay, and the relay passes messages between them. Traffic between your phone and PC is encrypted.

The relay code is in [`relay/`](relay/). Deploy your own copy to your free Cloudflare account by following [`relay/DEPLOY.md`](relay/DEPLOY.md) (about ten minutes, no card needed), then paste your relay address in the PC app under Pair phone, "Use away from home", and scan the QR code again. There is no shared public relay; yours is only for your devices.

## What leaves your computer

- Built-in commands and private mode: nothing leaves the PC.
- With a cloud AI connected, your request and, when a task needs it, pictures or text of your screen go to that provider. Gemini live voice sends your voice to Google while you talk.
- Through the relay, messages pass through your own Cloudflare Worker, encrypted between phone and PC.
- API keys stay in Windows Credential Manager. Pairing codes stay on your devices.

Honest limits: masking of sensitive screens is a safety net, not a guarantee. A locked Windows screen cannot be controlled remotely; no app can unlock it for you. If you leave the PC unlocked with the screen off so you can use it from outside, anyone with physical access can use it too. Decide that trade-off yourself.

## Questions

**What is SayDesk?** A free, open-source voice assistant for a Windows PC, with an Android phone app for using the same PC from anywhere. Commands work in Bangla, English, and Banglish.

**Does it need an AI subscription?** No. Built-in commands are free and local. For bigger tasks you can use a free Gemini key, your own ChatGPT or Claude access, another provider key, or a local model.

**Can it work when I am outside?** Yes, through your own relay (see above). It works on mobile data and needs no router settings or port forwarding.

**Is there a Mac or Linux version?** Not yet. The PC app is Windows only and the phone app is Android only. Help with ports is welcome.

**Why does Windows warn about the installer?** It is not code-signed yet. Signing certificates cost money; that is on the roadmap.

## Build it yourself

You need [Rust](https://rustup.rs) for the PC app and [Flutter](https://flutter.dev) for the phone app.

```
cd windows-agent-rust
cargo test --workspace
cargo build --release -p agent-app
```

The installer script is `windows-agent-rust/installer/SayDesk.iss` (Inno Setup). For the phone:

```
cd phone-app
flutter test
flutter build apk --release
```

For the relay, see [`relay/DEPLOY.md`](relay/DEPLOY.md). GitHub Actions workflows in `.github/workflows/` build the Windows app and the APK on every push that touches them.

## Project layout

- `windows-agent-rust/` — the PC app (Rust + Slint), including the notch mascot and the brain loop.
- `phone-app/` — the Android app (Flutter), including the floating bubble and live screen.
- `relay/` — the Cloudflare Worker relay for away-from-home use.
- `docs/` — how the brain, providers, and relay security work, plus the feature list.

## Help make it better

Try it on your own PC, report a bug with the exact words you said, or send code. [CONTRIBUTING.md](CONTRIBUTING.md) says how. Safety problems go in a private report; see [SECURITY.md](SECURITY.md).

Things that need help most: local Whisper speech-to-text with good Bangla, a wake word, macOS and Linux ports, a signed installer with auto-update, and more command coverage in Bangla and Banglish.

## License

MIT, see [LICENSE](LICENSE).
