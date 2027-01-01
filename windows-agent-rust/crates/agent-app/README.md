# agent-app

The SayDesk program: windows, AI services and live voice. The work itself is in `agent-core`.

## Run

```
cargo run -p agent-app              # the real thing
cargo run -p agent-app -- --mock    # made-up data, touches nothing
cargo run -p agent-app -- --help    # the command line: doctor, try, mcp
```

## Where things are

| Path | What |
|---|---|
| `ui/app.slint`, `ui/pages/` | The main window, one file per page |
| `ui/notch.slint`, `src/notch.rs` | The notch, the three buttons and the bar |
| `ui/overlay.slint`, `src/pointer.rs`, `src/marks.rs` | SayDesk's own pointer, and what the AI draws on the screen |
| `ui/theme.slint`, `src/look.rs` | Colours, sizes, themes |
| `ui/lang/` | Bangla for the texts in the `.slint` files |
| `src/adapter.rs` | What the windows may ask of the core. `core_adapter.rs` is the real one, `MockAdapter` the made-up one |
| `src/providers/` | ChatGPT, Claude, Gemini, Ollama and other services |
| `src/live/` | Live voice with Gemini, see below |
| `src/shelf.rs` | The pages "Apps" and "Files" |
| `src/hotkey.rs`, `src/hotkey_hook.rs` | The shortcut to talk, also for keys Windows does not give out, like Ctrl+Windows |
| `src/speech.rs`, `src/whisper.rs` | Voice without Gemini: a Whisper model on this PC |
| `src/mcp.rs` | Lets another AI program use this PC. Every step that matters asks the person first |

## Live voice

| File | What |
|---|---|
| `audio.rs` | Microphone and speaker. Uses the echo-free microphone of Windows when it has one |
| `ear.rs` | Hears when somebody talks. Quiet and noise are not sent |
| `own_voice.rs` | Takes the echo of the speakers out, so SayDesk does not answer itself |
| `honest.rs` | Refuses actions nobody asked for, and a "done" when nothing ran |
| `called.rs` | "Hey SayDesk", heard only on this PC. Off until the user switches it on |
| `ahead.rs`, `early.rs` | Open an app, folder or site while the sentence is still going on (English only, needs the small model) |
| `mod.rs` | The session with Gemini. Takes a cut line up again by itself, stops after 10 quiet minutes |
| `tools.rs` | What Gemini may ask for |
| `phone_voice.rs` | The same for the phone, see `phone-app/OVERLAY-VOICE.md` |

## Two languages

Everything inside the program is English. It becomes Bangla only on the way to a person: `Words.say(...)` in Slint, `forward()` in the core's `server.rs` for the phone. The words are in `agent-core/src/words_bn.txt`. Two tests fail when a text has no Bangla: `every_fixed_text_has_its_bangla` here and `words_cover` in the core.

## Pictures of every page

`cargo run -p agent-app --example shot` draws the pages into files, without opening a window.

## Keys

Keys and sign-ins are in Windows Credential Manager, never in a file or a log.
