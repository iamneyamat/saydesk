# Connect an AI to SayDesk

Built-in commands work with no AI at all. Connect an AI when you want
SayDesk to handle bigger, messier jobs: "open Notepad, write a short
note about tomorrow, and save it on the Desktop", that kind of thing.

You connect **one** of the options below. Your key or login stays on
your own PC. SayDesk stores keys in Windows Credential Manager, and a
key is only ever sent to its own provider. Never paste a key into a
chat, an issue, or a screenshot.

## Option 1: Gemini, free (easiest, recommended first)

This also turns on live voice, where you just talk and SayDesk listens
and answers.

1. Open [Google AI Studio](https://aistudio.google.com/apikey) in your
   browser and sign in with your Google account.
2. Click **Create API key**. If it asks, let it create a new project.
3. Copy the key it shows you.
4. Open SayDesk on your PC. In the first-run wizard, or later in
   **Settings > Connect AI**, choose **Gemini**.
5. Paste the key and click **Test and save**. SayDesk checks the key
   with Google and tells you plainly if it works.
6. Press **Talk** and say something, for example "Notepad kholo".

The free tier has daily limits set by Google. When the limit runs out,
built-in commands still work, and live voice starts again when Google
resets the limit. If you already pay for a Google AI plan, the same
key works with higher limits.

Keep the key private. Anyone with your key can spend your limit.

## Option 2: ChatGPT, with your own account

1. In SayDesk, open **Settings > Connect AI** and choose **ChatGPT**.
2. Click **Sign in with ChatGPT**. Your browser opens OpenAI's own
   sign-in page.
3. Sign in there and approve. The browser sends you back to SayDesk.
4. SayDesk shows the connected account. No key to copy.

Usage counts against your ChatGPT plan. SayDesk never sees your
password, and the sign-in stays on your PC.

## Option 3: Claude

There are two honest ways, and SayDesk offers both:

**Claude Code (uses your Claude plan).** Install
[Claude Code](https://www.anthropic.com/claude-code) on your PC and
sign in to it once, the normal way. Then in SayDesk choose
**Settings > Connect AI > Claude Code** and click **Connect**.
SayDesk talks to the real Claude Code program on your PC.

**Claude API key (pay as you go).** Create a key at
[console.anthropic.com](https://console.anthropic.com), then paste it
in **Settings > Connect AI > Claude API key** and click
**Test and save**.

There is no "Sign in with Claude" button inside SayDesk, because
Anthropic does not allow other apps to offer Claude account login.
Any app that offers it is breaking Anthropic's rules.

## Option 4: Another provider with an API key

OpenRouter, DeepSeek, Groq, xAI, and similar services work through
their OpenAI-compatible endpoint.

1. Create an account with the provider and make an API key on their
   site.
2. In SayDesk, open **Settings > Connect AI > Other provider**.
3. Pick the provider from the list, or paste its endpoint address.
4. Paste your key, click **Test and save**, then choose a model from
   the list SayDesk loads for you.

Pick a model that can see images if you want SayDesk to look at your
screen during a task. SayDesk tells you if the model you picked
cannot.

## Option 5: A local model with Ollama (nothing leaves your PC)

1. Install [Ollama](https://ollama.com) on your PC.
2. In SayDesk, open **Settings > Connect AI > Ollama**.
3. Click the recommended model download, or pick a model you already
   have. Downloads are large, a few gigabytes.
4. When it finishes, SayDesk uses it like any other brain.

Local models are slower and weaker than the cloud options, and they
need a decent PC. In return, your voice, screen, and requests never
leave the machine. Turn on **Private mode** in Settings if you want
SayDesk to refuse cloud providers completely.

## Which one should I pick?

- Just starting, no budget: **Gemini free key**.
- You already pay for ChatGPT or Claude: connect that, the brain is
  stronger for long jobs.
- You want everything private: **Ollama**, with Private mode on.
- You have credit with another provider: use **Other provider**.

You can connect more than one and switch in Settings. The active
brain is always shown in the app, so you know who is answering.

## If something does not connect

- **"Key rejected"**: the key was copied with a missing character, or
  it belongs to a different provider. Copy it again from the
  provider's page. Gemini keys start with `AIza`, Claude keys with
  `sk-ant-`.
- **"Limit reached"**: a free tier or plan limit ran out. Wait for the
  reset, or connect another provider.
- **Live voice says no key**: live voice needs the Gemini key
  specifically. Connect Gemini even if your main brain is another
  provider.
- **Nothing happens after sign-in**: finish the sign-in in the
  browser tab that opened, then come back to SayDesk. Do not close
  SayDesk while signing in.

Still stuck? Open an issue with the exact message SayDesk showed.
Never include your key.
