# SayDesk 2.6.0

The Windows app 2.6.0 and the phone app 1.6.0. The last public versions were 2.5.0 and 1.5.0. Put the new version on both. Settings, sign-ins and phone pairing stay as they are.

## Voice

- **With a Gemini key it now hears the whole sentence.** Before, half a second of quiet ended your turn, so a long request was cut into pieces and each piece was taken for a command of its own. Now the pause it waits for grows with what you have said: short commands still start fast, long ones may have pauses in them.
- **It asks who should listen.** If Gemini is connected but the small model on the PC is still the one that listens, the **Voice** page says so and changes it with one press.
- **"Hey SayDesk" comes when you call.** The name is compared by its sounds, because the model writes it differently each time. You can also teach it your voice: say the name three times.
- **After the name you can speak Bangla too**, when Gemini listens. What you said goes on to Gemini as sound, from the first word.
- **It no longer answers itself.** The echo of the speakers is taken out of the microphone, and what is left is compared with what SayDesk just said. Noise without a voice is not sent.
- **No made-up actions.** An action nobody asked for is refused. When Gemini says "done" and nothing ran, SayDesk makes it do the work or say so.
- **Your own shortcut.** Under **Settings**, click Ctrl+Shift+Space, Ctrl+Space, Ctrl+Windows or Windows+Space. It works at once and is saved. Press it once to start and once to stop, or hold it while you speak.

## Long jobs

- **Many steps in one request stay together.** Before, a plain rule could take one of them and drop the rest.
- It looks at the proof before it says "done", and goes on when something is still missing.
- New text files with what you dictate, in the folder you name. Nothing is written over, and undo removes the file only if it was not changed since.
- Folders are found by name on every drive inside the PC.
- Two people with one name: it asks which one you mean.
- It remembers how earlier jobs went, on this PC only, and offers what usually comes next. Mail addresses, long numbers and passwords are not written down.

## Apps

- **A new page with every app on this PC.** Press **Connect** beside the ones you use. There is nothing to set up. Apps you did not connect work too; a connected one comes first when you do not say which.
- **Making things.** For programs with their own commands, SayDesk works inside them instead of clicking: EffectCraft, Blender, and FFmpeg for cutting film and sound. There are guides for Photoshop, Illustrator, Premiere, After Effects, Affinity and DaVinci Resolve as well, but see "Not tested".

## Files

- **A new page for files**, on the PC and on the phone. Drop files on it, or choose them, and they go to the phone. If the phone is not connected, they wait and go by themselves later.
- On the PC you can also right-click a file and choose **Send to > My phone (SayDesk)**.
- On the phone press **Share** in any app and choose SayDesk.
- You see what is on its way, and what came and went.

## Settings

- Four short tabs instead of one long page: General, Safety, How it works, Look.
- "Only tell the steps" ends when SayDesk starts again, and a line on top says so while it is on. Before, it could stay on unnoticed, and then nothing really ran.
- Every AI has its own **Disconnect**.
- With a Gemini key, SayDesk uses the strongest free model first. When its free limit is used up, the next one goes on.

## Tested

- The automatic tests of the PC app (479) and the phone app (187) pass.
- Gemini Live with recorded Bangla speech: requests of 12 and 20 steps, 28 and 44 seconds long, were each heard as one request.
- "Hey SayDesk": 16 of 16 recorded calls were heard, and none of 6 recordings of ordinary talk set it off.
- One request with many steps, on a practice web site in a hidden browser:

  | Steps | Gemini | Claude |
  |---|---|---|
  | 12 | 66 s | 49 s |
  | 15 | 137 s | 89 s |
  | 20 | 82 s | 60 s |

- EffectCraft, Blender and FFmpeg on one Windows 11 PC.

## Not tested, and known limits

- The voice tests used recordings, not many people with many microphones.
- The long jobs ran on a practice site, not on the real Facebook or Messenger. ChatGPT was not part of this round.
- This phone app was checked with automatic tests only.
- The guides for Photoshop, Illustrator, Premiere, After Effects, Affinity and DaVinci Resolve were never tried in the real programs.
- A television or another person in the room is a human voice too. SayDesk cannot tell them from you.
- "Start while I am still talking" works for English only.
- A locked PC cannot be unlocked from anywhere, and the phone can wake the PC only on the same Wi-Fi.

The installer is not code-signed, so Windows SmartScreen may warn.
