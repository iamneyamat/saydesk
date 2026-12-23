# SayDesk relay

A Cloudflare Worker with one Durable Object. It connects a phone on any
network to a PC behind a shared IP. To set it up, see
[DEPLOY.md](DEPLOY.md). Design notes (Bangla):
[docs/RELAY-SECURITY.md](../docs/RELAY-SECURITY.md).

## How it works

The PC and the phone each open a WebSocket to the Worker. The Durable
Object puts them in one room and passes frames between them unchanged:
commands, results, live screen pictures, and voice.

The pairing code never reaches the server. Both sides work these out
from it:

```
roomId   = SHA-256("rpca-relay-room-v1:" + code)      first 32 hex
verifier = SHA-256("rpca-relay-verifier-v1:" + code)  all 64 hex
proof    = HMAC-SHA256(verifier bytes, role + ":" + ts + ":" + nonce)
```

The server keeps only the verifier. The code must be long and random,
because the room number comes from it; the PC app makes one. Repeated
wrong proofs from one IP block that IP from the room for 15 minutes.

The apps encrypt the frames themselves with a key made from the pairing
code, so the Worker passes on data it cannot read. The code for that is
in `agent-core` on the PC and `lib/connection` on the phone.

## API

| Path | What it does |
|---|---|
| `GET /health` | Says the relay is up |
| `POST /register?room=<id>` | The PC registers its verifier |
| `GET /agent?room=<id>` | WebSocket for the PC |
| `GET /phone?room=<id>` | WebSocket for the phone |
| `GET /ws?room=<id>&role=pc\|phone` | Older name for the same thing |
| `POST /purge?room=<id>` | Ends a pairing and clears the room |
| `POST /turn-credentials` | For WebRTC later; not used now |

WebSocket steps:

1. The server sends `{"__relay":"challenge","nonce":"...","role":"..."}`.
2. The client answers `{"type":"auth","ts":<ms>,"proof":"<hex>"}`.
3. The server sends `{"__relay":"authed",...}` and
   `{"__relay":"peer_status","online":true|false}`.
4. After that, frames go to the other side unchanged. The relay's own
   messages carry `__relay`. A client `ping` gets a `pong` from the
   relay.
5. While the PC is offline, up to 20 waiting frames are kept for 15
   minutes.

Limits: 4 MB per frame, 1800 frames a minute per socket.

## Test

From the top of the repository:

```
node --test relay/test/relay.test.mjs
```

The tests use a stand-in for Cloudflare. A relay change also needs a try
with a real Worker, PC, and phone.
