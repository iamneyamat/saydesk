# SayDesk 2.4.4

The Windows app 2.4.4 and the phone app 1.4.2. The last public versions were 2.4.1 and 1.4.0. The installer goes over any earlier version; settings, sign-ins and phone pairing stay as they are.

## Windows: what changed

- **ChatGPT plan.** The "error 400" on Connect AI is fixed. Choose the model, or leave it on automatic.
- **Claude Code.** Plans and carries out whole tasks with pictures of the screen. Choose the model. **Use first** decides whether ChatGPT or Claude Code gets the work.
- **Any API.** OpenAI-compatible services refuse different settings. SayDesk drops or renames the one a service complains about and tries again. A model that cannot see pictures gets the screen as a list and words.
- **Clicks and writing.** The AI picks a numbered thing from the list Windows gives, not a guessed place. Before a click SayDesk checks that this thing really is under the pointer. Text goes into the named box and is read back. If writing fails, the planned Submit is dropped.
- **Long tasks.** The AI keeps notes from one page to the next and can plan several sure steps at once.
- **No long waits.** If ChatGPT is silent for 20 seconds, or Claude Code for 25, the question is asked again. Things far down a page are found in about one second.
- **Fewer questions.** Submit, send and search are not asked about when you said so yourself. Deleting and paying always are.
- **Voice without Gemini.** Whisper models now run the command after you stop talking, with whichever AI is connected. **Show me the words before running** lets you read them first. The first download also fetches a 9 MiB speech program. Both come from GitHub and Hugging Face and are checked before they are installed.
- **Drawing pen.** The pen on the notch draws on the screen in red, blue or highlight. Eraser, Undo and Move are on its bar. Esc or Done clears everything.
- **Minimal style.** Settings has a small bar with a mic, a pen and an arrow, which you can drag anywhere on the main screen.

## Phone: what changed

- Speaking waits longer: up to 90 seconds, and it stops after 6 seconds of silence instead of 4.
- Pressing Stop while the microphone starts really stops it. Late words from a cancelled talk no longer reach the PC.
- A tap on an old or hidden picture of the screen is not sent. The app says why.
- Scrolling stays at the place where the finger began. Two fingers to zoom no longer end as a drag.
- An answer that comes late from the PC is still shown with the right command.

## Which voice model

| Model | Use it for | Download |
| --- | --- | --- |
| Whisper Bengali | Bangla, also mixed with English | 424 MiB |
| Whisper Base | English, fastest | 141 MiB |
| Whisper Small | English and other languages, more exact | 465 MiB |
| Gemini Live | A spoken conversation; needs a Gemini key | none |

Base and Small write Bangla in wrong letters. They only turn speech into text; the connected AI does the work.

## Tested

Eight hard tasks ran on a real desktop with each AI: note and submit, order form, one of 16 equal Edit buttons, price sum, canvas, slow three-page sign-up, several pages with a correction in mid-sentence, Calculator to web form. Each AI finished all eight, mostly in 14 to 53 seconds. In one round ChatGPT went silent during the sign-up and the task ran out of time; the pause was shortened (see above) and the task then passed twice. They used test pages on the PC, so other sites can still behave differently.

## Not tested

- Real keys of OpenAI, Groq, OpenRouter and others. Their refusals were imitated by a local server.
- A live microphone from start to finish. Recordings were used.
- Several monitors with different scaling.

The installer is not code-signed, so Windows SmartScreen may warn. Choose **More info**, then **Run anyway**.
