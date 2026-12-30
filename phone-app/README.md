# SayDesk phone app

The Android app (Flutter, Android 7 or newer) for using your PC from your
phone. The screens are in Bangla or English; you can speak or type Bangla,
English, or Banglish. How to use it, in Bangla:
[docs/HOW-TO-USE.md](../docs/HOW-TO-USE.md).

![The phone app: Talk, a running job, the live screen, Settings](../docs/screenshots/phone.png)

## What it does

- Pairs by QR code, or by typing the PC's address and pairing code.
- Connects on the same Wi-Fi, or from outside through your own relay
  ([relay/DEPLOY.md](../relay/DEPLOY.md)).
- **Talk** tab: type, or press the microphone and speak. With a
  Gemini key saved on the PC, this is live voice and the key stays on
  the PC. Without one, the phone's own speech recognition is used.
- **Screen** tab: see the PC as video, touch to click, hold to right click,
  drag to scroll, and go full screen sideways. You can keep talking while
  you watch; **Mute** stands beside **Stop**.
- **Show me**: the PC marks where something is, without clicking it.
- Your own buttons: several commands behind one tap, also as a home screen
  widget.
- Files both ways: press Share in any app and choose SayDesk, or tell the
  PC to send one. Copy and paste between the two can be switched on.
- A floating button over other apps, with an always-listening option.
- Stop is on every tab. Risky jobs ask for a Yes first.

On the same Wi-Fi it can wake a sleeping PC whose network card allows that.
It cannot wake one from outside, and it cannot unlock a locked one.

## Permissions

Camera (QR code only), microphone (when you talk), display over other
apps (only for the floating button), and notifications.

## Build it

You need Flutter with the Android SDK. CI uses the Flutter version in
[phone-app.yml](../.github/workflows/phone-app.yml).

```
flutter pub get
flutter analyze
flutter test --exclude-tags golden
flutter build apk --release
```

The APK is at `build/app/outputs/flutter-apk/app-release.apk`. It is
signed with your computer's debug key, so Android will not install it
over an APK from someone else. Remove the old app first.

The tests tagged `golden` compare screenshots. Fonts draw differently
on each system, so they are only checked on the maintainer's Windows PC.
Run `flutter test --update-goldens` there after changing a screen.

## Where things are

- `lib/protocol.dart`: messages, pairing details, QR reading
- `lib/connection/`: direct Wi-Fi and relay connections; `secure_link.dart`
  encrypts both
- `lib/state/app_controller.dart`: connection, the running job, and log
- `lib/state/command_delivery.dart`: no command is lost or run twice when
  the line drops
- `lib/state/file_transfers.dart`, `own_buttons.dart`: files, and the
  user's own buttons
- `lib/screens/`, `lib/widgets/`, `lib/theme/`: the screens
- `lib/l10n/strings.dart`: all wording, English and Bangla side by side
- `android/app/src/main/kotlin/`: the floating button and audio, the video
  picture (`VideoPlayer.kt`), the widget (`PadWidget.kt`), shared files
  (`PhoneFiles.kt`), and the pairing secret (`Vault.kt`)
- [OVERLAY-VOICE.md](OVERLAY-VOICE.md): floating button and voice protocol

Messages are JSON text over one WebSocket, plus binary frames for sound and
video. `lib/protocol.dart` is the full list; the PC's side is
`windows-agent-rust/crates/agent-core/src/server.rs`. Both sides ignore
messages they do not know, so an older app or PC keeps working.
