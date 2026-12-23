# Security

## Report a problem privately

Please do not open a public issue for a security problem. Use GitHub's private vulnerability reporting on this repository (Security tab, "Report a vulnerability") so the fix can ship before details are public.

Include what you found, how to reproduce it, and which part is affected (PC app, phone app, or relay). Please do not include real pairing codes, API keys, or personal screen content.

## What SayDesk does to stay safe

- Phone and PC pair with a QR code or pairing code. Traffic between them is encrypted, including through the relay.
- Risky actions (delete, send, pay, restart, shut down) ask for confirmation first, on every path.
- Password, OTP, and banking screens are masked by default, and capture can be excluded per app.
- API keys are stored in Windows Credential Manager, not in plain files.
- Private mode blocks cloud providers entirely.

## Known limits

- Masking is a safety net, not a guarantee. Do not open banking or password screens while sharing control unless you accept the risk.
- The Windows installer is not code-signed yet.
- A locked Windows screen cannot be controlled remotely. Leaving a PC unlocked for remote use is a trade-off the owner must decide.
- Your relay runs on your own Cloudflare account. Keep that account secure; anyone with your pairing code and relay address could try to connect, so treat the pairing code like a password and rotate it if it leaks.
