# SayDesk phone app

The Android app (Flutter) for using your PC from your phone. The screens
are in English; you can speak or type Bangla, English, or Banglish.

## What it does

- Pairs by QR code, or by typing the PC's address and pairing code.
- Connects on the same Wi-Fi, or from outside through your own relay
  ([relay/DEPLOY.md](../relay/DEPLOY.md)).
- **Command** tab: type, or press the microphone and speak. With a
  Gemini key saved on the PC, this is live voice and the key stays on
  the PC. Without one, the phone's own speech recognition is used.
- **Live screen** tab: see the PC, touch to click, hold to right click,
  drag to scroll, and go full screen sideways.
- A floating button over other apps, with an always-listening option.
  There is no wake word.
- Stop is on every tab. Risky jobs ask for a Yes first.

It cannot wake a PC that is asleep or off, or unlock a locked one.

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
- `lib/connection/`: direct Wi-Fi and relay connections, encryption
- `lib/state/app_controller.dart`: connection, status, and log
- `lib/screens/`: pairing, command, live screen, settings
- `lib/l10n/strings.dart`: all wording
- `android/app/src/main/kotlin/`: the floating button and audio
- [OVERLAY-VOICE.md](OVERLAY-VOICE.md): floating button and voice protocol
