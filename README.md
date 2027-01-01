<p align="center"><img src="assets/logo.png" alt="SayDesk logo" width="112"></p>

<h1 align="center">SayDesk: your Windows PC, in your pocket</h1>

<p align="center"><img src="docs/screenshots/saydesk-intro.webp" alt="SayDesk in 30 seconds: from a phone, someone tells the PC at home to write a list in Notepad and save it on the Desktop, and it is done. English, Banglish and Bangla all work, and anything risky waits for a Yes." width="100%"></p>

<p align="center">
  <a href="../../releases/latest"><img src="https://img.shields.io/github/v/release/iamneyamat/saydesk?style=for-the-badge&label=LATEST&labelColor=050816&color=00E5FF" alt="Latest release"></a>
  <a href="../../releases"><img src="https://img.shields.io/github/downloads/iamneyamat/saydesk/total?style=for-the-badge&label=DOWNLOADS&labelColor=050816&color=FF2ECC" alt="Downloads"></a>
  <a href="../../stargazers"><img src="https://img.shields.io/github/stars/iamneyamat/saydesk?style=for-the-badge&label=STARS&labelColor=050816&color=FFD600" alt="GitHub stars"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/iamneyamat/saydesk?style=for-the-badge&label=LICENSE&labelColor=050816&color=00FF9D" alt="MIT license"></a>
</p>
<p align="center">
  <img src="https://img.shields.io/badge/WINDOWS-10%20%7C%2011-0078D6?style=for-the-badge&labelColor=050816&logo=windows&logoColor=white" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/ANDROID-7%2B-3DDC84?style=for-the-badge&labelColor=050816&logo=android&logoColor=white" alt="Android 7 or newer">
  <img src="https://img.shields.io/badge/RUST-PC%20APP-FF6B35?style=for-the-badge&labelColor=050816&logo=rust&logoColor=white" alt="Rust PC app">
  <img src="https://img.shields.io/badge/COMMANDS-BANGLA%20%7C%20ENGLISH%20%7C%20BANGLISH-8B5CF6?style=for-the-badge&labelColor=050816" alt="Bangla, English and Banglish commands">
  <img src="https://img.shields.io/badge/PRICE-FREE%20FOREVER-00C853?style=for-the-badge&labelColor=050816" alt="Free">
</p>

**You are outside. Your PC is at home. You say "open Notepad, write today's tasks, save it on the Desktop", and it happens.**

SayDesk lets you run your Windows PC from your phone, on mobile data, with no port forwarding and no router settings. See the screen live, tap to click yourself, or give a voice command and watch it open apps, write, click and type for you. At the desk it works the same way, by voice or typing, in Bangla, English or Banglish.

![A phone shows the PC's screen live while SayDesk writes a list on the PC](docs/screenshots/phone-and-pc.png)

- **Free.** Runs on a free Gemini key. Built-in commands need no AI at all.
- **Open source.** MIT licensed. A tool that controls your PC should be one you can inspect first.
- **Yours.** Your keys, your relay, your PC. No shared server in between.

<p align="center">
  <a href="../../releases/latest"><img src="https://img.shields.io/badge/Download-Windows%20app-7C3AED?style=for-the-badge&logo=windows&logoColor=white" alt="Download for Windows"></a>
  <a href="../../releases/latest"><img src="https://img.shields.io/badge/Download-Phone%20app%20(APK)-22D3EE?style=for-the-badge&logo=android&logoColor=white" alt="Download phone app"></a>
</p>

Windows 10 or 11, 64-bit. Phone app for Android 7 or newer.

## What it looks like

![The PC app, Home page](docs/screenshots/pc-home.png)

*The PC app. SayDesk also lives in a small notch at the top of the screen, so you can talk to it without opening the window.*

![The phone app: Talk, a running job, the live screen, Settings](docs/screenshots/phone.png)

*The phone app: give a job, follow its steps, or watch the screen and keep talking. Stop is always there.*

![The phone held sideways, showing the whole PC screen](docs/screenshots/phone-sideways.png)

*Full screen: touch to click, hold to right click, drag to scroll.*

![A finished job in History, with its steps and a picture](docs/screenshots/pc-history.png)

*History: every step of a job, with a picture.*

![The PC app and the phone app in Bangla](docs/screenshots/bangla.png)

*Both apps speak Bangla and English.*

![The Apps page: every app on the PC, with a Connect button](docs/screenshots/pc-apps.png)

*Apps: everything installed on your PC. One press connects it.*

![The Files page: drop a file, and it is on the phone](docs/screenshots/pc-files.png)

*Files: drop them here and they are on your phone.*

More pages: [Settings](docs/screenshots/pc-settings.png), [Phone](docs/screenshots/pc-phone.png), [AI](docs/screenshots/pc-ai.png), [Voice](docs/screenshots/pc-voice.png), [Safety](docs/screenshots/pc-safety.png). The pictures are the real apps with sample data.

## How it works

1. **You say it.** At the PC, say "Hey SayDesk", press Talk or `Ctrl+Shift+Space` and speak, or type. You can choose another shortcut with one click. From the phone, speak or type the same way. Bangla, English, and Banglish all work, including messy, roundabout sentences.
2. **It understands.** Everyday commands like "Notepad kholo", "volume 50", or "Recycle Bin clear koro" are built in (79 of them) and need no AI when you type them. To speak at the PC, use a free Gemini key, or download a Whisper model that listens on the PC itself. Bigger jobs go to the AI you connected.
3. **It does it.** It looks at the screen, takes one step, checks the result, and continues until the job is done. One request can hold 12, 15 or 20 steps. Progress shows in plain words.
4. **It tells you** what happened, out loud or only in writing. You choose on the **Voice** page.

## You stay in control

- Deleting, emptying the Recycle Bin, sending, paying, restarting, and shutting down wait for your Yes first, on the PC or on the phone. You can also say yes.
- **Mute** stands beside **Stop**. While muted, SayDesk hears nothing.
- **Show me, do not click** makes it point at things and never press them.
- Moving the mouse or typing pauses it. Esc twice, or the Stop button, stops it at once.
- Password, OTP, and banking screens are masked by default, and you can list apps that are never captured.
- Private mode blocks every cloud service. Built-in commands still work.
- **History** shows every job step by step, with pictures. They stay on your PC for 14 days.

![SayDesk asks before it shuts the PC down](docs/screenshots/pc-asks-first.png)

## Connect an AI (optional, your own account or key)

Built-in commands need no AI. For bigger tasks, open **AI** on the left side of the PC app and set up one of these. Keys are stored in Windows Credential Manager on your PC and are sent only to the service they belong to.

- **Gemini** with a free key from Google AI Studio. This also powers live voice, where SayDesk talks back. Start here if you are unsure.
- **ChatGPT** by signing in with your own account in the browser, or an **OpenAI API key**. Best for long jobs, together with Claude.
- **Claude** through the Claude Code program if you already use it on this PC, or with a Claude API key.
- **Other providers** with an OpenAI-compatible address (OpenRouter, DeepSeek, Groq, and similar), or a **local model** through Ollama, where nothing leaves your PC.

Step-by-step instructions for every option, including what to do when a key is rejected or a limit runs out: [docs/SETUP-AI.md](docs/SETUP-AI.md).

## Install

1. Download `SayDesk-Setup.exe` from [Releases](../../releases) and run it. It installs for your user only and needs no admin password. **The installer is not code-signed**, so Windows SmartScreen will probably say "Windows protected your PC". That means Windows cannot tell who made the file; it is not proof that the file is safe. If you downloaded it from this page and trust it, choose "More info", then "Run anyway". If you would rather not, build it yourself (below).
2. The first start has a few short steps: connect an AI (optional), voice, pair your phone, and a command to try. You can skip any of them.
3. Install the APK on your Android phone (allow installs from your browser or file manager when Android asks), open it, and scan the QR code from the **Phone** page on the PC. If Windows asks about network access for SayDesk, allow it on private networks. On the same Wi-Fi, that is all you need.

**Updating?** Run the new installer over the old one. Settings, sign-ins, and the paired phone stay. The APK from Releases goes over an older one from Releases; over one you built yourself, remove the old app first and scan the QR code again.

**"SayDesk only shows the steps" at the top of the window?** Press **Let it work** there.

Guides in Bangla: [how to use it, with example commands](docs/HOW-TO-USE.md), and [voice and the drawing pen](docs/VOICE-GUIDE-BN.md).

### Using it away from home

![At home the phone reaches the PC directly over Wi-Fi. Outside, both connect to your own relay. Both ways are encrypted.](docs/screenshots/connection.png)

Home connections often use a shared IP (CGNAT), so the phone cannot reach the PC directly, and there is no port to forward. SayDesk does not punch through that. Instead, the PC and the phone both connect outward to a small relay, and the relay passes messages between them. Neither side needs an open port or a public IP, which is why it works on mobile data. The phone and the PC encrypt their messages before sending, so the relay cannot read them.

The relay code is in [`relay/`](relay/). Deploy your own copy to your free Cloudflare account by following [`relay/DEPLOY.md`](relay/DEPLOY.md) (no card needed). Then in the PC app open **Phone**, turn on **Reach this PC from anywhere**, save your relay address, and scan the QR code again with the phone. There is no shared public relay; yours is only for your devices. The PC must be on and awake: the phone can wake a sleeping PC on the same Wi-Fi, but not from outside.

## What leaves your computer

- Typed built-in commands and Private mode: nothing goes to any AI service.
- With a cloud AI connected, your request and, when a task needs it, pictures or text of your screen go to that provider. With a Whisper model your voice stays on the PC; only the written words go to the AI you connected. Gemini Live voice sends your voice to Google while it is on, and pictures of your screen too if you turn on "Let it see the screen while you talk". Private screens are left out.
- On the free Gemini tier, Google says it may use what you send to improve its products. Use a paid key or a local model if that matters to you.
- Through the relay, messages pass through your own Cloudflare Worker, encrypted between phone and PC.
- API keys stay in Windows Credential Manager. Pairing codes stay on your devices.

Honest limits: masking of sensitive screens is a safety net, not a guarantee. A locked Windows screen cannot be controlled remotely; no app can unlock it for you. If you leave the PC unlocked with the screen off so you can use it from outside, anyone with physical access can use it too. Decide that trade-off yourself.

## Questions

**What is SayDesk?** A free, open-source voice assistant for a Windows PC, with an Android phone app for using the same PC from anywhere. Commands work in Bangla, English, and Banglish.

**Does it need an AI subscription?** No. Typed built-in commands need nothing. A Whisper model or a free Gemini key adds voice. For bigger tasks you can use the same Gemini key, your own ChatGPT or Claude access, another provider key, or a local model.

**Can I speak without a Gemini key?** Yes, at the PC. Open **Voice**, choose **This PC**, and download a model: Whisper Bengali (424 MiB) for Bangla, Whisper Base (141 MiB) for English. The model only writes down what you say; the AI you connected does the work.

**Is there a wake word?** Yes, on the PC: "Hey SayDesk", with the small Whisper model (141 MiB). The PC itself listens for the name; nothing leaves it before that. With Gemini you can go on in Bangla or English. If it does not come, teach it your voice on the **Voice** page: say the name three times.

**How do I send a file to my phone?** Drop it on the **Files** page, or right-click it and choose **Send to > My phone (SayDesk)**. From the phone, press Share in any app and choose SayDesk.

**Can it work when I am outside?** Yes, through your own relay (see above). It works on mobile data and needs no router settings or port forwarding.

**Is there a Mac or Linux version?** Not yet. The PC app is Windows only and the phone app is Android only. Help with ports is welcome.

**Why does Windows warn about the installer?** It is not code-signed yet. The project has no signing certificate so far. The APK is not from the Play Store either, so Android asks before installing it.

## What is new in 2.6.0

- **It understands you through Gemini.** A long request is no longer cut into pieces at the first short pause.
- **"Hey SayDesk" comes when you call**, and what follows the name can be Bangla.
- **Long jobs.** 12, 15 and 20 steps in one request, done to the end in our tests.
- **Apps.** A page with every app on your PC and a Connect button. Nothing to set up.
- **Files.** Drop a file on the Files page and it is on the phone. If the phone is away, the file waits for it.
- **Shortcut.** Choose Ctrl+Shift+Space, Ctrl+Space, Ctrl+Windows or Windows+Space with one click.
- **Settings** in four short tabs.

The full list, with what was tested and what was not: [docs/CHANGES-2.6.0.md](docs/CHANGES-2.6.0.md). Before that: [2.5.0](docs/CHANGES-2.5.0.md), [2.4.4](docs/WINDOWS-2.4.4.md).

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

- `windows-agent-rust/`: the PC app (Rust and Slint), including the notch and the brain loop. Its icon is in `assets/`.
- `phone-app/`: the Android app (Flutter), including the floating bubble and live screen.
- `relay/`: the Cloudflare Worker relay for away-from-home use.
- `docs/`: setup, usage, changes, and design notes. Several of the design notes are in Bangla.

## Help make it better

Try it on your own PC, report a bug, or send code. A bug report helps most with three lines:

1. The exact words you said or typed.
2. What SayDesk understood or did.
3. What you expected instead.

Your microphone type helps too, for voice problems. [CONTRIBUTING.md](CONTRIBUTING.md) says how. Safety problems go in a private report; see [SECURITY.md](SECURITY.md).

Things that need help most: trying the Whisper voice and "Hey SayDesk" with real microphones and accents, macOS and Linux ports, a signed installer with auto-update, and more command coverage in Bangla and Banglish.

## License

MIT, see [LICENSE](LICENSE). You can use, copy, change, and share SayDesk, including in your own projects, as long as the copyright and licence notice stay with it. It comes with no warranty.

Speech on the PC can use [whisper.cpp](https://github.com/ggml-org/whisper.cpp) and a [Bangla model by SayedShaun](https://huggingface.co/SayedShaun/bengali-whisper-medium-ggml), downloaded only when you ask for them.
