# Connect an AI to SayDesk

Typed built-in commands ("open Notepad", "volume 50") work with no AI.
Connect one when you want to talk to SayDesk, or give it bigger jobs
such as "open Notepad, write a short note about tomorrow, and save it
on the Desktop".

Everything below is on the **Connect AI** page, on the left side of the
PC app. Keys and sign-ins stay on your PC, in Windows Credential
Manager. Never paste a key into a chat, an issue, or a screenshot.

## Option 1: Gemini, free (start here)

One free key gives you both voice and bigger jobs. You need a Google
account. You do not need a bank card.

1. In SayDesk, open **Connect AI**. The first card is **Gemini: free
   key, live voice**.
2. Press **Get free key**. Your browser opens
   [Google AI Studio](https://aistudio.google.com/apikey). Sign in with
   your Google account and accept Google's terms if it asks.
3. Press **Create API key**. If Google asks for a project, choose the
   one it offers or let it create a new one.
4. Press the copy button next to the new key. The key is one long line
   of letters and numbers.
5. Go back to SayDesk. Click the box that says "Paste your Gemini key",
   press `Ctrl+V`, then press **Save and check**.
6. SayDesk asks Google if the key works and shows the answer on the
   card. A brand new key can take a minute to start working, so if the
   first check fails, wait a minute and press **Test connection**.
7. Press **Talk** at the top of the screen, or `Ctrl+Shift+Space`, and
   say "Notepad kholo" or "open Notepad".

If Google does not offer you a key, AI Studio may not be available in
your country or for your account (work, school, and under-18
accounts can be blocked). Try a normal personal Google account, or
use another option below. Live voice works only with Gemini.

**Limits.** Google sets the free limits and changes them. When yours
runs out, SayDesk says so. Typed built-in commands keep working, and
the rest works again after Google resets the limit.

**Privacy.** On the free tier, Google says it may use what you send to
improve its products. That covers your voice, your requests, and the
screen pictures SayDesk sends. See
[Google's terms](https://ai.google.dev/gemini-api/terms).

Keep the key private. Anyone who has it can use up your limit. If it
leaks, delete it in AI Studio and make a new one.

## Option 2: ChatGPT, with your own account

1. On **Connect AI**, find **ChatGPT: use your plan** and press
   **Continue with ChatGPT**. OpenAI's sign-in page opens in your
   browser.
2. Sign in and approve. Keep SayDesk open while you do it.
3. Go back to SayDesk. The card shows that you are connected. Press
   **Test connection** to be sure.

Use counts against your own ChatGPT plan. SayDesk never sees your
password. This sign-in has had little testing with real plans; if it
fails, please open an issue with the message you got.

You can also use an **OpenAI API key** instead, on its own card. That
is billed by OpenAI per use.

## Option 3: Claude

**Claude API key (pay per use).** Create a key at
[platform.claude.com](https://platform.claude.com), paste it on the
**Claude API key** card, and press **Save and check**.

**Claude Code, if you already use it.** SayDesk can hand a job to the
[Claude Code](https://claude.com/claude-code) program installed on your
PC. Install it and sign in there first, then press **Check Claude
Code** in SayDesk. SayDesk never sees your Claude sign-in. Read
[Anthropic's rules](https://code.claude.com/docs/en/legal-and-compliance)
on using a Claude plan with other software before you choose this. The
API key is the option meant for apps like this one.

There is no "Sign in with Claude" button in SayDesk, because Anthropic
does not allow other apps to offer one.

## Option 4: Another service with an API key

OpenRouter, DeepSeek, Groq, xAI, Mistral, and others that offer an
OpenAI-compatible address.

1. Make an account and an API key on their site.
2. On **Connect AI**, find **Other AI service (custom)**.
3. Fill in the **Service address**, for example
   `https://openrouter.ai/api/v1`, and paste your **API key**.
4. Press **List models** and choose one, or type the model name.
5. Press **Test and save**.
6. Press **Check vision**. It sends one tiny test picture to see if the
   model can read screenshots. A model that cannot still plans
   commands, but it cannot look at your screen.

## Option 5: A local model with Ollama

Nothing leaves your PC.

1. On **Connect AI**, find **Local model (Ollama)** and press **Get
   Ollama**. Install it from [ollama.com](https://ollama.com).
2. Press **Check Ollama**.
3. Press **Download recommended model**. It gets `qwen2.5vl:3b`, about
   3.2 GB.

Local models are slower and weaker than cloud ones, Bangla may be
shaky, and an old PC will struggle. Live voice still needs Gemini.

To block every cloud service, turn on **Private mode** in **Settings**.
Then only a local model and the built-in commands work.

There is also a card for Google's **Antigravity CLI** (`agy`), for
people who already use that program.

## More than one connected?

SayDesk picks by itself, in this order: ChatGPT, Claude Code, Claude
API key, OpenAI API key, other service, Gemini, Antigravity CLI,
Ollama. If one fails during a job, it tries the next. There is no
switch for this yet; to stop using one, remove its key or sign out.
Live voice always uses Gemini.

## If something does not work

- **"The key was not accepted"**: copy the key again from the service's
  page. Take all of it, with no spaces. Make sure you pasted it on the
  right card. A new Gemini key may need a minute.
- **"The free limit or rate limit is used up for now"**: wait for the
  reset, or connect another service.
- **"Live voice needs a free Gemini key"**: live voice works only with
  Gemini. Do Option 1 even if you use another service for jobs.
- **Nothing happens after signing in**: finish in the browser tab that
  opened, with SayDesk still running, then go back to SayDesk.

Still stuck? Open an issue with the exact message SayDesk showed. Never
include your key.
