# The Brain — agent loop for SayDesk v2

The brain is what understands a messy spoken command and actually gets
it done on the PC. It lives in the Windows app. The phone is a remote
mouth and eyes; the desk (PC mic + app window) is the local mouth and
eyes. Same brain either way.

Code: `windows-agent-rust/crates/agent-core/src/brain.rs`
Tests: `windows-agent-rust/crates/agent-core/tests/brain_loop.rs`

## The core idea

A command is not one guess. It is a loop:

1. The user says the goal, however messy: Bangla, Banglish, English,
   mixed together, roundabout, half-finished, voice-to-text errors.
2. The brain looks at a screenshot of the PC.
3. The brain chooses **one** action.
4. The action runs. The brain looks at a new screenshot and verifies
   what really happened.
5. Repeat until done, stuck, stopped, or the step limit (60 in the app).

Understanding the messy words is the model's job. The system prompt
(`system_prompt()` in brain.rs) tells the brain: infer the real goal
like a smart human assistant, never ask trivial clarifications, map
Bangla-spoken app names ("ক্রোম") to real names yourself, and only ask
one short question when two very different outcomes are equally likely
and choosing wrong would do harm.

## Never "sorry, can't" while a way exists

This is a hard rule, in the prompt and in the loop code:

- No direct tool for something? Do it the **human way**: open the app
  or window, click the buttons a person would click, type, verify
  from the screenshot.
- First route fails or the screen does not change? Try a **different
  route** (another menu, search box, keyboard shortcut, right-click)
  before giving up. The loop enforces this: a `cannot` reply, a stuck
  screen, or three failed steps first gets pushed back with "try
  another way" (default 2 recovery attempts) instead of ending the
  task.
- Destructive steps are not a refusal reason. The user is asked
  **once**, and after yes the step executes fully. The same
  destructive thing is not asked about again in the same task.
- Refuse only what is truly impossible or unsafe without the user:
  unlocking a locked PC, typing a password or one-time code, solving
  a captcha, hardware that is off or unplugged. Those `cannot`
  replies are accepted at once, with a plain explanation of what the
  user must do themselves.

Example, Recycle Bin: "recycle bin clear kore dao" runs the gated
catalog command `empty_recycle_bin`, which is the same mechanism as
v1 C# (`SHEmptyRecycleBin` with no-confirmation flags, behind the
phone confirmation gate; Rust: `SHEmptyRecycleBinW` in
platform_windows.rs, catalog entry gated). In the brain loop the user
is asked once (desk + phone), then it empties fully. If that command
ever failed, the brain would open the Recycle Bin window and click
"Empty Recycle Bin" the human way instead of giving up.

## Dual mode: desk and phone, one brain

| | Desk mode | Remote mode |
|---|---|---|
| Speak | PC mic, push-to-talk hotkey | Phone mic |
| Type | Input box in the Windows app | Phone app |
| See progress | App window / toast | Phone |
| Answer questions | Desk window | Phone |
| Brain, catalog, recipes, safety gates | **Identical** | **Identical** |

Anything doable at the desk is doable from the phone, because both
are just surfaces feeding goals into the same loop in the Windows
app. The entry point takes a goal source
(`GoalSource::DeskVoice` / `DeskType` / `Phone`); the pipeline does
not branch on it. Only routing differs:

- Progress lines go to the originating surface **and** the phone, so
  a desk task is visible on the phone too.
- Confirmation and clarification questions are asked on both
  surfaces; the first real answer wins. A surface with nobody there
  (phone not connected, desk window closed) simply does not answer.
- Phone goals do not prompt the desk window (no duplicate prompts);
  the desk still sees status/results in the app.

Routing is `DualSurfaceChannel` in brain.rs. The GUI implements the
small `PhoneChannel` trait for its desk surface (progress toast,
confirm dialog, question input) and passes it to
`Dispatcher::execute_brain_goal_from(goal, source, desk_channel)`.

## Which brain runs

Strongest connected brain first, free fallback:

1. **ChatGPT** (sign-in) or **Claude** class brain — strong.
2. Paid small model / API key / local model — standard.
3. **Gemini free** (Flash) — free fallback.

If the strong brain errors mid-task (quota, network), the same step
falls through to the next connected brain so the task keeps moving.
In the app the full order is ChatGPT, Claude Code, Claude API key,
OpenAI API key, other service, Gemini, Antigravity CLI, Ollama.
**Use first** on the ChatGPT and Claude Code cards decides which of those
two goes first. Private mode uses only a model on this PC.

The user always sees which brain is working, in progress and status:

- `Brain: ChatGPT`
- `Brain: Gemini free - long tasks may struggle`

Provider implementations live in the GUI crate (`agent-app`) and
implement the `StepPlanner` trait (goal + screenshot + history in,
one action JSON out). `parse_step_decision()` parses every provider's
reply the same way, tolerating markdown fences and prose around the
JSON. A scripted mock provider (`ScriptedPlanner`) ships in core for
tests and GUI development without an API key.

## Safe actions, checked in code

The brain can only choose from a fixed action list. There is no shell
action, no script, no installer, no raw-coordinate click, no reading
the clipboard back into the model. Every step is validated in code
before it runs, whatever the model asked for:

- open app / website / folder (name and URL safety checks; public
  websites only, no local-network URLs)
- click by description, with coordinates on a 0–1000 screenshot grid
- type text, press keys (run-dialog and secure-attention combos are
  blocked)
- scroll, wait, wait-for-window
- built-in catalog commands (volume, create folder, rename, zip,
  empty Recycle Bin, empty temp files, lock/sleep/restart/shutdown,
  Wi-Fi, dark mode, ...), validated against the same allowlist as
  one-shot plans

Confirmation gates (ask once, then execute fully):

- destructive catalog commands (empty Recycle Bin, empty temp files,
  rename, zip, lock, sleep, restart, shutdown, close app, Wi-Fi)
- risky clicks: delete/remove/send/pay/submit/overwrite and similar
  target words are caught in code even if the model forgets to flag
  them; the model can also flag a click risky itself
- Alt+F4 / Delete key presses

If the user says no, or nobody answers, the step does not run.
Masked (sensitive) screenshots are never sent to a provider; the
brain is told the screen is hidden for privacy.

Stop works at any moment: the existing stop command cancels the loop
between steps, during waits, during provider calls, and while waiting
for a confirmation or clarification answer.

## Clarification

Truly ambiguous goal: the brain asks **one** short question
(`brain_question` message to the phone, desk dialog at the PC), waits
for the answer (default 120 seconds), then continues. No answer means
stop and explain, never guess. A second question in the same task is
refused by the loop; the brain must decide or stop honestly.

## Recipes: repeat tasks run locally

When a complex task (2+ steps) succeeds without needing a
clarification, its steps are saved as a recipe
(`recipes.json` next to config.json). A later similar goal runs the
saved steps locally with **no API call**:

- first replay asks the user first, showing the step list;
- destructive steps inside a recipe still ask (once per task);
- screenshots and stuck checks still run between steps;
- if a replay fails or gets stuck, the recipe is disabled and the
  brain does the job fresh instead.

Matching is by goal words (Bangla/Banglish/English), so "open chrome
and open youtube please" matches the saved "open chrome and open
youtube". Changed names/words are substituted into the steps when
they line up safely (parameterized replay: "search youtube for jazz
piano" reuses the "lofi song" recipe with the new term); when they
do not line up, the recipe is not replayed and the brain does the
job fresh.

A recipe can carry an `expect` finish-line check in `recipes.json`,
for example `{"kind": "window_title", "text": "YouTube"}` or
`{"kind": "clipboard", "text": "report.pdf"}`. It is filled in
automatically from the last wait-for-window step when the recipe is
saved, and can be edited by hand. After a replay, the expect is
checked locally against the foreground window title or the
clipboard (contains, case-insensitive, a few tries while windows
settle). A mismatch fails the replay and disables the recipe. If
the title/clipboard cannot be read, the result says it could not
verify instead of claiming success. There is no OCR: screen text
is not read for this check, and clipboard text is compared on the
PC only, never sent anywhere.

## Progress the user sees

Plain English, one line at a time, on the originating surface and the
phone: `Brain: ChatGPT`, `Looking at the screen`, `Opening Chrome`,
`Clicking the search box`, `Waiting for your OK on the phone`,
`Let me try another way`, `Done: YouTube is open and the song is
playing.` Step progress frames also carry `step`, `maxSteps` and
`durationMs`, so the desk and phone can show "Step 3 of 60 · 1.2 s";
the action log and History show how long each action took.

## Built-ins around the brain

- **Screen record** (`record 5`, "৫ সেকেন্ড record করো", max 60 s):
  Windows only, via ffmpeg gdigrab when ffmpeg is installed;
  otherwise an honest error names ffmpeg and the install command.
  The file lands in Videos (or Desktop) with a timestamp name, no
  audio, and never leaves the PC. A private/excluded foreground
  screen refuses the start; switching to a private app mid-recording
  will be in the video, and the start message says so.
- **Follow-ups** ("a little more", "আরেকটু", "আবার", "less",
  "একটু কম"): repeat the last scroll/volume/zoom within 2 minutes,
  or reverse it. Nothing to repeat means an honest message, never a
  guess.
- **Say-Allow:** while live voice runs, a short spoken "allow /
  yes / হ্যাঁ" (or "no / না / cancel") answers a waiting Yes/No
  confirmation, same as tapping. Only a whole short utterance
  counts; silence still times out to No.
- **Never-capture apps:** Settings lists apps/window titles that
  are never captured (blank frame + honest notice), even when
  sensitive-screen masking is off.
- **Demo:** `demo` / "Try demo (no AI, nothing changes)" shows a
  clearly labelled sample plan and runs nothing.

## Honest limits

- **Free Gemini is weaker.** Short, clear tasks are fine. Long or
  very messy tasks may lose track, click wrong, or need the recovery
  pushbacks. A strong brain needs the user to connect ChatGPT
  (sign-in) or Claude in the PC app. The status line always says
  which brain is running so this is never hidden.
- **Vision clicks can miss.** The brain first picks a numbered control
  from the list Windows gives, and the app checks that this control is
  under the pointer before it clicks. Where Windows gives no list (games,
  canvases), it picks a place on the screenshot, and small or crowded
  buttons can be misread. The loop
  verifies with a fresh screenshot after every step and tries another
  route when nothing changes, and risky clicks ask first, but a wrong
  harmless click can still happen. Stop is always available.
- **Wait-for-window has no window-title check yet.** It waits, breaks
  early when the screen changes, and the brain verifies visually. A
  real title check needs a platform API.
- **Screenshots go to the provider.** Except masked screens, which
  never leave the PC. Free-tier provider terms may use content to
  improve their products; say this in onboarding. Recipes and
  built-in commands need no provider at all.
- **Step limit.** 60 steps in the app, then the loop stops and says so,
  instead of running away. The user can say "continue".
- **One question maximum.** If the goal is still unclear after one
  answer, the loop stops and asks the user to say it again more
  clearly, rather than interrogating them.

## Integration points (for the GUI / phone agents)

Core (done, tested):

- `Dispatcher::set_brain(Option<BrainRuntime>)` — connect brains.
  Unknown free text then runs the loop first; the one-shot planner
  remains the fallback when no brain is connected and no recipe
  matches (planner must-try rule preserved).
- `Dispatcher::brain_status_line()` — `Brain: ...` for GUI status.
- `Dispatcher::execute_brain_goal_from(goal, source, desk_channel)` —
  dual-mode entry. `execute_brain_goal(goal)` is the phone shortcut.
- `BrainRouter::new(vec![...])` — order does not matter, strongest
  connected wins. `BrainRuntime::with_file_recipes(router, config)`.
- Provider impls implement `StepPlanner` (+ existing
  `ProviderPlanner`) and reply via `parse_step_decision`.
- Stop: existing stop command / `Dispatcher::stop_current()` also
  cancels a running brain loop.

Still needed outside core:

1. **Server routing (1 match arm):** phone replies
   `{"type":"brain_answer","id":"...","answer":"..."}` must call
   `hub.resolve_text(id, answer)` next to the existing
   `confirm_result` arm in server.rs. Until then, phone
   clarification answers time out and the loop stops honestly;
   confirmations already work through the existing `confirm`
   message. Relay forwards text frames verbatim, so no relay change.
2. **Phone app:** handle `brain_progress` (show the line, replacing
   the previous one), `brain_question` (show question + answer box,
   send `brain_answer`), and show the `Brain: ...` line. Unknown
   message types are ignored by old builds, and the final `result`
   still arrives, so this is backward compatible.
3. **GUI (agent-app):** provider impls (ChatGPT sign-in / Claude /
   Gemini) as `StepPlanner`s; desk surface implementing
   `PhoneChannel`; push-to-talk hotkey + mic transcription feeding
   `execute_brain_goal_from(..., DeskVoice, ...)`; typed input box
   feeding `DeskType`; brain status line in the window.
