# SayDesk: your Windows PC, in your pocket

<p align="center"><img src="assets/logo.png" alt="SayDesk mascot" width="180"></p>

<p align="center">
  <a href="../../releases/latest"><img src="https://img.shields.io/github/v/release/iamneyamat/saydesk?style=flat-square&label=latest&labelColor=0B1220&color=7C3AED" alt="Latest release"></a>
  <a href="../../releases"><img src="https://img.shields.io/github/downloads/iamneyamat/saydesk/total?style=flat-square&label=downloads&labelColor=0B1220&color=22D3EE" alt="Downloads"></a>
  <a href="../../stargazers"><img src="https://img.shields.io/github/stars/iamneyamat/saydesk?style=flat-square&label=stars&labelColor=0B1220&color=F59E0B" alt="GitHub stars"></a>
  <a href="../../forks"><img src="https://img.shields.io/github/forks/iamneyamat/saydesk?style=flat-square&label=forks&labelColor=0B1220&color=EC4899" alt="Forks"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/iamneyamat/saydesk?style=flat-square&label=license&labelColor=0B1220&color=2DD4BF" alt="MIT license"></a>
</p>
<p align="center">
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6?style=flat-square&labelColor=0B1220" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/Android-7%2B-3DDC84?style=flat-square&labelColor=0B1220" alt="Android 7 or newer">
  <img src="https://img.shields.io/badge/Rust-PC%20app-DEA584?style=flat-square&labelColor=0B1220" alt="Rust PC app">
  <img src="https://img.shields.io/badge/commands-Bangla%20%7C%20English%20%7C%20Banglish-8B5CF6?style=flat-square&labelColor=0B1220" alt="Bangla, English and Banglish commands">
  <img src="https://img.shields.io/badge/price-free%20forever-16A34A?style=flat-square&labelColor=0B1220" alt="Free">
</p>

**You are outside. Your PC is at home. You say "open Notepad, write today's tasks, save it on the Desktop", and it happens.**

SayDesk lets you run your Windows PC from your phone, on mobile data, with no port forwarding and no router settings. See the screen live, tap to click yourself, or give a voice command and watch it open apps, write, click and type for you. At the desk it works the same way, by voice or typing, in Bangla, English or Banglish.

- **Free.** Runs on a free Gemini key. Built-in commands need no AI at all.
- **Open source.** MIT licensed. A tool that controls your PC should be one you can inspect first.
- **Yours.** Your keys, your relay, your PC. No shared server in between.

<p align="center">
  <a href="../../releases/latest"><img src="https://img.shields.io/badge/Download-Windows%20app-7C3AED?style=for-the-badge&logo=windows&logoColor=white" alt="Download for Windows"></a>
  <a href="../../releases/latest"><img src="https://img.shields.io/badge/Download-Phone%20app%20(APK)-22D3EE?style=for-the-badge&logo=android&logoColor=white" alt="Download phone app"></a>
</p>

Windows 10 or 11, 64-bit. Phone app for Android 7 or newer.

## What it looks like

![SayDesk home screen](docs/screenshots/home.png)

*The PC app. The mascot also lives in a small notch at the top centre of the screen, so you can talk to it without opening the window.*

![Live voice screen](docs/screenshots/live.png)

*Live voice at the PC. The microphone stays off until you press Talk or the hotkey.*

<p align="center"><img src="docs/screenshots/phone-command.png" alt="Phone app, Command tab" width="260"> &nbsp; <img src="docs/screenshots/phone-live.png" alt="Phone app, full screen view of the PC" width="260"></p>

*The phone app: a job running on the left, the PC screen with typing keys on the right. Stop is always there.*

More pictures: [docs/screenshots](docs/screenshots).

## How it works

1. **You say it.** At the PC, press Talk or `Ctrl+Shift+Space` and speak, or type. From the phone, speak or type the same way. Bangla, English, and Banglish all work, including messy, roundabout sentences.
2. **It understands.** Everyday commands like "Notepad kholo", "volume 50", or "Recycle Bin clear koro" are built in (73 of them) and need no AI when you type them. To speak at the PC, use a free Gemini key, or download a Whisper model that listens on the PC itself. Bigger jobs go to the AI you connected.
3. **It does it.** It looks at the screen, takes one step, checks the result, and continues until the job is done. Progress shows in plain words.
4. **It tells you** what happened, out loud or only in writing. You choose in Settings, under "How SayDesk answers".

## You stay in control

- Deleting, emptying the Recycle Bin, sending, paying, restarting, and shutting down wait for your Yes first, on the PC or on the phone. You can also say yes.
- Moving the mouse or typing pauses it. Esc twice, or the Stop button, stops it at once.
- Password, OTP, and banking screens are masked by default, and you can list apps that are never captured.
- Private mode blocks every cloud service. Built-in commands still work.
- Every action is written to a local log you can read.

## Connect an AI (optional, your own account or key)

Built-in commands need no AI. For bigger tasks, open **Connect AI** on the left side of the PC app and set up one of these. Keys are stored in Windows Credential Manager on your PC and are sent only to the service they belong to.

- **Gemini** with a free key from Google AI Studio. This also powers live voice, where SayDesk talks back. Start here if you are unsure.
- **ChatGPT** by signing in with your own account in the browser, or an **OpenAI API key**. Best for long jobs, together with Claude.
- **Claude** through the Claude Code program if you already use it on this PC, or with a Claude API key.
- **Other providers** with an OpenAI-compatible address (OpenRouter, DeepSeek, Groq, and similar), or a **local model** through Ollama, where nothing leaves your PC.

Step-by-step instructions for every option, including what to do when a key is rejected or a limit runs out: [docs/SETUP-AI.md](docs/SETUP-AI.md).

## Install

1. Download `SayDesk-Setup.exe` from [Releases](../../releases) and run it. It installs for your user only and needs no admin password. **The installer is not code-signed**, so Windows SmartScreen will probably say "Windows protected your PC". That means Windows cannot tell who made the file; it is not proof that the file is safe. If you downloaded it from this page and trust it, choose "More info", then "Run anyway". If you would rather not, build it yourself (below).
2. The first-run setup has seven short steps: welcome, connect an AI (optional), voice and mic test, theme, floating style, pair your phone, and a few commands to try. You can skip any of them.
3. Install the APK on your Android phone (allow installs from your browser or file manager when Android asks), open it, and scan the QR code from **Pair phone** on the PC. If Windows asks about network access for SayDesk, allow it on private networks. On the same Wi-Fi, that is all you need.

**Updating?** Run the new installer over the old one. Settings, sign-ins, and the paired phone stay. The APK from Releases goes over an older one from Releases; over one you built yourself, remove the old app first and scan the QR code again.

Guides in Bangla: [how to use it, with example commands](docs/HOW-TO-USE.md), and [voice and the drawing pen](docs/VOICE-GUIDE-BN.md).

### Using it away from home

Home connections often use a shared IP (CGNAT), so the phone cannot reach the PC directly, and there is no port to forward. SayDesk does not punch through that. Instead, the PC and the phone both connect outward to a small relay, and the relay passes messages between them. Neither side needs an open port or a public IP, which is why it works on mobile data. The phone and the PC encrypt their messages before sending, so the relay cannot read them.

The relay code is in [`relay/`](relay/). Deploy your own copy to your free Cloudflare account by following [`relay/DEPLOY.md`](relay/DEPLOY.md) (no card needed). Then in the PC app open **Pair phone**, turn on **Use away from home**, paste your relay address, press **Save address**, and scan the QR code again with the phone. There is no shared public relay; yours is only for your devices. The PC must be on and awake: SayDesk cannot wake a sleeping PC yet.

## What leaves your computer

- Typed built-in commands and Private mode: nothing goes to any AI service.
- With a cloud AI connected, your request and, when a task needs it, pictures or text of your screen go to that provider. With a Whisper model your voice stays on the PC; only the written words go to the AI you connected. Gemini Live voice sends your voice to Google while it is on, and pictures of your screen too unless you turn off "Live voice sees my screen". Private screens are left out.
- On the free Gemini tier, Google says it may use what you send to improve its products. Use a paid key or a local model if that matters to you.
- Through the relay, messages pass through your own Cloudflare Worker, encrypted between phone and PC.
- API keys stay in Windows Credential Manager. Pairing codes stay on your devices.

Honest limits: masking of sensitive screens is a safety net, not a guarantee. A locked Windows screen cannot be controlled remotely; no app can unlock it for you. If you leave the PC unlocked with the screen off so you can use it from outside, anyone with physical access can use it too. Decide that trade-off yourself.

## Questions

**What is SayDesk?** A free, open-source voice assistant for a Windows PC, with an Android phone app for using the same PC from anywhere. Commands work in Bangla, English, and Banglish.

**Does it need an AI subscription?** No. Typed built-in commands need nothing. A Whisper model or a free Gemini key adds voice. For bigger tasks you can use the same Gemini key, your own ChatGPT or Claude access, another provider key, or a local model.

**Can I speak without a Gemini key?** Yes, at the PC. Open **Live voice**, choose a Whisper model, and press Get: Whisper Bengali (424 MiB) for Bangla, Whisper Base (141 MiB) for English. The model only writes down what you say; the AI you connected does the work.

**Can it work when I am outside?** Yes, through your own relay (see above). It works on mobile data and needs no router settings or port forwarding.

**Is there a Mac or Linux version?** Not yet. The PC app is Windows only and the phone app is Android only. Help with ports is welcome.

**Why does Windows warn about the installer?** It is not code-signed yet. The project has no signing certificate so far. The APK is not from the Play Store either, so Android asks before installing it.

## What is new in 2.4.4

- **Voice without Gemini.** A free Whisper model listens on your own PC, with one made for Bangla. Your words then go to whichever AI you connected.
- **ChatGPT and Claude Code do whole jobs.** Both see the screen, plan the steps, and check the result. The ChatGPT "error 400" is fixed, and **Use first** decides which of them gets the work.
- **More AI services work.** When a service refuses a setting, SayDesk drops it and asks again.
- **Fewer wrong clicks.** SayDesk picks a real button from the list Windows gives, checks that it is under the pointer, and reads back what it typed.
- **A drawing pen** on the notch, to mark things on the screen.

The full list, with what was tested and what was not: [docs/WINDOWS-2.4.4.md](docs/WINDOWS-2.4.4.md).

## Build it yourself

You need [Rust](https://rustup.rs) for the PC app (on Windows, rustup also asks for the Visual Studio C++ build tools), and [Flutter](https://flutter.dev) with the Android SDK for the phone app.

```
cd windows-agent-rust
cargo test --workspace
cargo build --release -p agent-app
```

The app is then at `target/release/saydesk.exe`. The installer script is `windows-agent-rust/installer/SayDesk.iss` (Inno Setup). For the phone:

```
cd phone-app
flutter test --exclude-tags golden
flutter build apk --release
```

For the relay, see [`relay/DEPLOY.md`](relay/DEPLOY.md). GitHub Actions workflows in `.github/workflows/` build the Windows app and the APK on every push that touches them. An APK you build yourself is signed with your own test key, so remove the installed one first. To sign with a key of your own, put its details in `phone-app/android/key.properties` (`storeFile`, `storePassword`, `keyAlias`, `keyPassword`) and never commit that file.

## Project layout

- `windows-agent-rust/`: the PC app (Rust and Slint), including the notch and the brain loop.
- `phone-app/`: the Android app (Flutter), including the floating bubble and live screen.
- `relay/`: the Cloudflare Worker relay for away-from-home use.
- `docs/`: setup, usage, and design notes. Several of the design notes are in Bangla.

## Help make it better

Try it on your own PC, report a bug, or send code. A bug report helps most with three lines:

1. The exact words you said or typed.
2. What SayDesk understood or did.
3. What you expected instead.

Your microphone type helps too, for voice problems. [CONTRIBUTING.md](CONTRIBUTING.md) says how. Safety problems go in a private report; see [SECURITY.md](SECURITY.md).

Things that need help most: trying the Whisper voice with real microphones and accents, a wake word, macOS and Linux ports, a signed installer with auto-update, and more command coverage in Bangla and Banglish.

## License

MIT, see [LICENSE](LICENSE). You can use, copy, change, and share SayDesk, including in your own projects, as long as the copyright and licence notice stay with it. It comes with no warranty.

Speech on the PC can use [whisper.cpp](https://github.com/ggml-org/whisper.cpp) and a [Bangla model by SayedShaun](https://huggingface.co/SayedShaun/bengali-whisper-medium-ggml), downloaded only when you ask for them.
