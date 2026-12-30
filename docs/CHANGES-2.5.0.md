# SayDesk 2.5.0

The Windows app 2.5.0 and the phone app 1.5.0. The last public versions were 2.4.4 and 1.4.2. Put the new version on both: an older phone app still connects, but without video, files and your own buttons. Settings, sign-ins and phone pairing stay as they are.

This is the source in the repository. The files on the [Releases](../../../releases) page are still 2.4.4 until the next release.

## New look

- A new icon and logo. The mascot is gone.
- Every screen of the PC app and the phone app is drawn again, light and dark, with the same words and colours in both.
- **Bangla or English.** All screens, questions and answers are in the language you choose, on the PC and on the phone.
- The first setup has five short steps. You can skip any of them.

## Bigger jobs

- **Jobs of many steps** go on until the end. SayDesk looks at the screen, takes a step, and checks it. For work such as cutting a video, the AI can write a small script; it shows it and runs it only after your Yes.
- **It chooses exactly what you name.** It opens menus inside menus ("File > Save as > PNG picture"), finds things far down in long lists, and knows small icons by name.
- **It draws.** On the screen or in Paint, as in "draw a cat in Paint". 24 drawings are built in; the connected AI makes others.
- **It shows you the way.** Ask where something is, and it marks the place with a box, a circle or an arrow. With **Show me, do not click** on, it never clicks, in menus and Paint too.
- **History** keeps the steps and a picture of each one, so you can see what was done. They stay on the PC for 14 days.

## Voice

- **"Hey SayDesk"** starts it without a key press. The PC itself listens for the name; nothing goes out before that. It needs the 141 MB Whisper model.
- **Off and on by voice.** Say "SayDesk stop" to switch it off and "SayDesk on" to switch it on again. For "on" the program must still be running, with the same model.
- **Mute** stands beside **Stop** on the PC and on the phone. SayDesk hears nothing until you press Unmute.
- In English, an app or website can start to open before you finish the sentence.

## Phone

- The PC's screen comes as **video** instead of single pictures, up to 30 a second.
- **Talk while you watch.** You see the PC, speak to it, and hear the answer at the same time. Stop ends the job, not the picture.
- **Files both ways.** Press Share in any app and choose SayDesk, or say "send report.pdf to my phone".
- **Copy on one, paste on the other**, if you switch it on. Copies from a password manager stay where they are.
- **Your own buttons:** several commands behind one tap, without AI, also as a home screen widget.
- **Wake the PC** on the same Wi-Fi, if its network card allows it.
- Several phones can be paired. When you remove one, the code changes, so it cannot come back.
- Questions reach you as a notification, with a picture of the screen.

## Under the hood

- Everything between phone and PC is encrypted, on Wi-Fi and through the relay.
- The screen is captured with Windows' own fast copy, so pictures come sooner.
- A new version is announced in the app. If SayDesk crashes, it leaves a note on the PC. Only one copy runs at a time.

## Tested

- The automatic tests of the PC app and the phone app pass.
- On one Windows 11 PC with the real mouse and screen: finding things in Windows Settings, playing a video on a web page, choosing a shape and drawing in Paint.

## Not tested, and known limits

- Several monitors with different scaling.
- "Hey SayDesk" and speech with many voices and microphones. The words after the name have to be English.
- Many different phones. The video needs an H.264 decoder, which almost every phone has.
- Waking the PC works only on the same Wi-Fi. A locked PC cannot be unlocked from anywhere.
- Some small faults are known and will be fixed in the next versions.

The installer is not code-signed, so Windows SmartScreen may warn.
