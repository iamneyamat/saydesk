# Relay server — phone (mobile data) থেকে বাসার PC

অবস্থা: code তৈরি, mock দিয়ে test করা, **deploy হয়নি**, আসল
Cloudflare + আসল phone/PC দিয়ে পরীক্ষা বাকি।
Deploy-এর ধাপ: [`DEPLOY.md`](DEPLOY.md)।
Design-এর পুরো বিবরণ: `../docs/RELAY-SECURITY.md`

## কীভাবে কাজ করে

PC (shared IP / CGNAT-এর ভেতরে) আর phone (mobile data) — দুইজনই নিজে
থেকে এই Worker-এ WebSocket খোলে। Worker-এর Durable Object দুইজনকে একই
room-এ মিলিয়ে frame হুবহু এপাশ-ওপাশ পৌঁছে দেয়: command, result,
live screen-এর JPEG frame (base64 JSON), সবই। Router-এ port forward
লাগে না, TURN লাগে না।

Pairing code server-এ আসে না। Client-রা code থেকে হিসাব করে:

```
roomId   = SHA-256("rpca-relay-room-v1:" + code)     প্রথম 32 hex
verifier = SHA-256("rpca-relay-verifier-v1:" + code) পুরো 64 hex
proof    = HMAC-SHA256(verifier bytes, role + ":" + ts + ":" + nonce)
```

Server-এ থাকে শুধু verifier। Code লম্বা (20+ অক্ষর, এলোমেলো) হতে হবে,
কারণ room নম্বর code থেকেই তৈরি। ভুল auth বারবার হলে ওই IP থেকে
ওই room-এ ১৫ মিনিটের জন্য connect বন্ধ থাকে।

সৎ সীমা: এই version-এ frame end-to-end encrypt করা নয় — Worker নিজে
frame পড়তে পারে। wss/TLS রাস্তায় পড়া আটকায়। E2E পরের ধাপ
(`../docs/RELAY-SECURITY.md` §4)।

## API

| পথ | কাজ |
|---|---|
| `GET /health` | server বেঁচে আছে কিনা |
| `POST /register?room=<id>` | PC verifier নিবন্ধন করে (একই verifier আবার এলে ঠিক আছে) |
| `GET /agent?room=<id>` | PC agent-এর WebSocket |
| `GET /phone?room=<id>` | phone app-এর WebSocket |
| `GET /ws?room=<id>&role=pc\|phone` | পুরনো নাম, একই কাজ |
| `POST /purge?room=<id>` | pairing বাতিল, room মুছে ফেলা |
| `POST /turn-credentials` | পরে WebRTC হলে; এখন দরকার নেই |

WebSocket-এর নিয়ম:

1. Server প্রথমে পাঠায় `{"__relay":"challenge","nonce":"...","role":"..."}`।
2. Client জবাব দেয় `{"type":"auth","ts":<ms>,"proof":"<hex>"}`।
3. ঠিক হলে server পাঠায় `{"__relay":"authed",...}` আর অপর দিক আছে
   কিনা `{"__relay":"peer_status","online":true|false}`।
4. এরপর সব frame হুবহু অপর দিকে যায়। Relay-র নিজের খবরে `__relay`
   থাকে (`peer_online`, `peer_offline`, `queued`, `pong`); client
   `__relay` ওয়ালা frame পাঠালে সেটা অপর দিকে যায় না (`ping` হলে
   relay নিজে `pong` দেয়, এটাই keepalive)।
5. PC offline থাকলে phone-এর `hello`/`command` frame ১৫ মিনিট জমা
   থাকে (সর্বোচ্চ ২০টা), PC connect করলেই পৌঁছে যায়। Click/stream
   জাতীয় পুরনো হয়ে যাওয়া frame জমা থাকে না।

সীমা: frame সর্বোচ্চ 4 MB, এক socket থেকে মিনিটে সর্বোচ্চ 1800 frame
(live screen 10 fps = 600)।

## Test

```bash
node --check relay/src/index.js
node --test relay/test/relay.test.mjs
```

Mock Durable Object দিয়ে auth, forwarding, জমা command, rate limit
পরীক্ষা হয়। আসল Cloudflare-এ deploy করে আসল phone/PC দিয়ে দেখাটাই
আসল প্রমাণ, সেটা এখনো হয়নি।

## Free সীমা

Workers Free: প্রতিদিন 100,000 request, 10 ms CPU প্রতি request।
Durable Objects Free: প্রতিদিন 100,000 request, 13,000 GB-second
duration; WebSocket message 20:1 হিসাবে গোনা হয়, Hibernation API-তে
socket খোলা থাকলেও duration প্রায় গোনা হয় না। Live screen 2 fps-এ
ঘণ্টায় request হিসাবে প্রায় 360 — free সীমার ধারেকাছেও না।
বিস্তারিত হিসাব আর সতর্কতা `DEPLOY.md`-তে।
