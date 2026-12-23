# Set up your own relay

You need this only to use your PC from outside your home Wi-Fi. The
relay is a small program on your own free Cloudflare account. The PC
and the phone both connect out to it, so it works behind a shared IP
(CGNAT) with no router settings.

You need [Node.js](https://nodejs.org) (LTS version) on the PC and a
copy of this repository: use **Code > Download ZIP** on GitHub and
unzip it, or `git clone`.

## 1. Make a Cloudflare account

Sign up at <https://dash.cloudflare.com/sign-up> and confirm your
email. Choose the **Free** plan if it asks. No card is needed.

## 2. Put the relay online

Open a terminal in the `relay` folder and run these one at a time:

```
npm install -D wrangler
npx wrangler login
npx wrangler deploy
```

- `wrangler login` opens your browser. Sign in and press Allow.
- The first `wrangler deploy` may ask you to choose a `workers.dev`
  name for your account. Any free name is fine.
- When it finishes it prints your address. It looks like
  `https://remote-pc-agent-signaling.<your-name>.workers.dev`.

Open that address with `/health` at the end in a browser. You should
see:

```json
{"ok":true,"service":"remote-pc-agent-relay"}
```

## 3. Tell the PC

1. Open SayDesk and go to **Pair phone**.
2. Turn on **Use away from home**.
3. Paste your relay address and press **Save address**.
4. Wait for "Relay connected."

## 4. Tell the phone

Open the phone app and scan the QR code on **Pair phone** again. The
new code carries the relay address, so there is nothing to type.

To test it, turn off Wi-Fi on the phone and open the app on mobile
data. It should say "From outside, through the relay".

## What to expect

- The PC must be on, awake, and running SayDesk. The relay cannot wake
  or start a PC.
- If the PC is offline, a command waits at the relay for up to 15
  minutes and runs if the PC comes back in that time.
- The live screen uses mobile data. As a rough estimate, not a
  measurement, two pictures a second is 0.4 to 1.4 GB an hour. Turn the
  live screen off when you do not need it. Commands use very little.
- The Workers Free plan has daily limits, and one person's use normally
  stays far below them. If you pass a limit, the relay stops until the
  next day. See Cloudflare's current limits for
  [Workers](https://developers.cloudflare.com/workers/platform/limits/)
  and [Durable Objects](https://developers.cloudflare.com/durable-objects/platform/pricing/).

## Safety

- The pairing code never goes to the relay. The PC and the phone prove
  they know it without sending it.
- The PC and the phone encrypt messages before sending. The relay sees
  sizes, times, and IP addresses, not the content.
- If you lose the phone or the code leaks, press **New code** on **Pair
  phone**. The old phone is disconnected at once. Scan the new code.
- Keep your own relay address out of screenshots and bug reports.

## If it does not connect

- `/health` does not open: the deploy did not finish, or the address is
  wrong. Run `npx wrangler deploy` again and read its last lines.
- The PC says "Relay not connected": the reason is on the same line.
- The phone says the relay works but SayDesk is not running: open
  SayDesk on the PC.
- The phone still uses the old address: scan the QR code again.
