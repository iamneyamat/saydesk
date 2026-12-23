# Relay deploy করা — ধাপে ধাপে

অবস্থা: code তৈরি, test করা হয়েছে (নিচে আছে), **এখনো deploy হয়নি**।
Deploy করতে আপনার নিজের Cloudflare account লাগবে, তাই এই ধাপটা আপনার
হাতে করতে হবে। খরচ শূন্য, card লাগে না (Workers Free plan)।

## এই relay দিয়ে কী হবে

বাসার internet shared IP (CGNAT) হলেও সমস্যা নেই। PC আর phone, দুইজনই
নিজে থেকে বাইরের এই relay server-এ connection খুলবে, relay দুইজনকে
মিলিয়ে দেবে। তারপর command, live screen, সবই এই connection দিয়ে যাবে।
Router-এ কোনো setting বদলাতে হবে না, port forward লাগবে না।
Phone mobile data-তে থাকলেও চলবে, এটাই মূল উদ্দেশ্য।

TURN লাগবে না। TURN লাগে WebRTC-র জন্য; এই version-এ live screen-এর
ছবিও relay WebSocket দিয়েই যায়, তাই আলাদা TURN server-এর দরকার নেই।

## ধাপ ১: Cloudflare account (একবারই)

1. https://dash.cloudflare.com/sign-up -এ গিয়ে email আর password দিয়ে
   account খুলুন। Email-এ আসা যাচাই link-এ click করুন।
2. Card চাইলে দেবেন না — Workers Free-তে card লাগে না। কোনো পর্দায়
   plan বাছতে বললে **Free** বাছুন।

## ধাপ ২: Deploy করা (সবচেয়ে সহজ পথ: নিজের PC থেকে command)

PC-তে Node.js থাকতে হবে (https://nodejs.org থেকে LTS version)।
তারপর এই project-এর `relay` folder-এ গিয়ে:

```bash
cd relay
npm install -D wrangler
npx wrangler login
npx wrangler deploy
```

- `wrangler login` দিলে browser খুলবে, Cloudflare account-এ login করে
  অনুমতি দিন (Allow)।
- `wrangler deploy` শেষ হলে একটা ঠিকানা দেখাবে, যেমন:
  `https://remote-pc-agent-signaling.<আপনার-account>.workers.dev`
  **এই ঠিকানাটাই relay URL।** কোথাও লিখে রাখুন।

Dashboard থেকে paste করে deploy করার পথও আছে, কিন্তু Durable Object-এর
binding সেখানে হাতে বসাতে হয়, ভুল হওয়ার সুযোগ বেশি। উপরের command-এর
পথটাই সহজ আর নির্ভরযোগ্য, কারণ `wrangler.toml`-এ সব setting তৈরি আছে।

যাচাই: browser-এ `https://<relay URL>/health` খুললে দেখাবে
`{"ok":true,"service":"remote-pc-agent-relay"}`।

## ধাপ ৩: PC-তে relay URL আর pairing code বসানো

PC agent-এর পাশে (exe যেখানে আছে সেই folder-এ) `relay-config.json`
নামে file বানান:

```json
{
  "relayUrl": "https://remote-pc-agent-signaling.<আপনার-account>.workers.dev",
  "pairingCode": "<লম্বা এলোমেলো code>"
}
```

Pairing code নিয়ে জরুরি কথা:

- Code অন্তত **20 অক্ষরের এলোমেলো** হতে হবে (অক্ষর + সংখ্যা মেশানো)।
  Room-এর নম্বর এই code থেকেই হিসাব করে তৈরি হয়, তাই ছোট code
  (যেমন 6 সংখ্যা) হলে বাইরের কেউ অনুমান করে ঢুকতে পারে। Relay-তে
  বারবার ভুল চেষ্টা আটকানোর ব্যবস্থা আছে, কিন্তু লম্বা code-ই আসল
  সুরক্ষা। ছোট code দিলে agent চালুর সময় সতর্কবার্তা দেখাবে।
- একই code phone-এও বসাতে হবে (ধাপ ৪)।
- Code কারো সঙ্গে share করবেন না, chat-এ পাঠাবেন না।

Environment variable দিয়েও দেওয়া যায়
(`REMOTE_PC_AGENT_RELAY_URL`, `REMOTE_PC_AGENT_RELAY_CODE`), file-টাই সহজ।
Relay URL না দিলে agent আগের মতোই শুধু একই Wi-Fi-তে চলবে, কিছু ভাঙবে না।

Agent চালু হলে console-এ দেখাবে relay connect হয়েছে কিনা।

## ধাপ ৪: Phone-এ relay দিয়ে pairing

Phone app-এর pairing screen-এ:

1. **বাইরে থেকে (relay)** বাছুন।
2. Relay URL-এর ঘরে ধাপ ২-এর ঠিকানাটা বসান।
3. Pairing code-এর ঘরে ধাপ ৩-এর একই লম্বা code বসান।
4. Connect চাপুন।

PC চালু থাকলে সঙ্গে সঙ্গে connect হবে। PC ঘুমিয়ে (Sleep) থাকলে
command relay-তে জমা থাকবে (১৫ মিনিট পর্যন্ত), PC জাগলেই পেয়ে যাবে।
PC পুরোপুরি বন্ধ (Shutdown) থাকলে এই version-এ চালু করা যাবে না —
সেটা পরে optional হিসেবে আসবে, আগেই বলা আছে।

## খরচ আর সীমা, সৎভাবে

- Workers Free: প্রতিদিন 100,000 request। Durable Object-এর WebSocket
  message গোনা হয় 20:1 হিসাবে (100টা message = 5টা request)।
- Live screen 2 fps-এ চললে ঘণ্টায় প্রায় 7,200 frame, মানে request
  হিসাবে প্রায় 360। সারাদিন live screen চালালেও free সীমার ধারেকাছে
  যাবে না। Command-এর data এর তুলনায় প্রায় শূন্য।
- Bandwidth: live screen-এর ছবি relay ঘুরে যায়, তাই mobile data খরচ
  হবে ছবির আকার অনুযায়ী (আনুমানিক প্রতি frame 50–200 KB, 2 fps-এ
  ঘণ্টায় মোটামুটি 0.4–1.4 GB — আসল সংখ্যা screen-এর ওপর নির্ভর করে,
  এটা হিসাব, মাপা নয়)। দরকার না হলে live screen বন্ধ রাখুন, command-এ
  data প্রায় লাগেই না।
- সীমা পার হলে Free plan-এ সেদিনের মতো relay বন্ধ থাকবে, বিল আসবে না
  (card দেওয়াই নেই)। পরের দিন আবার চলবে।
- Cloudflare চাইলে ভবিষ্যতে free tier বদলাতে পারে। তখন relay অন্য
  server-এ তুলে শুধু URL বদলালেই হবে, app বদলাতে হবে না।

## Security: কী সুরক্ষিত, কী নয়

সোজা কথায়:

- **Pairing code relay server-এ কখনো যায় না।** PC আর phone code থেকে
  হিসাব করে room নম্বর আর যাচাইয়ের proof বানায়, server শুধু proof
  মিলিয়ে দেখে। Code না জানলে room-এ ঢোকা যায় না, পুরনো proof আবার
  চালানোও যায় না (প্রতিবার নতুন nonce)।
- **রাস্তায় কেউ পড়তে পারবে না।** Connection wss (TLS) দিয়ে যায়,
  ISP বা public Wi-Fi মাঝখান থেকে কিছু পড়তে পারবে না।
- **Relay server-ও ভেতরটা পড়তে পারে না।** ২২ ডিসেম্বর ২০২৬-এর পরের
  PC আর phone app সব message নিজেরা encrypt করে পাঠায়। Relay দেখে
  শুধু আকার, সময় আর IP। পুরনো phone app হলে এটা খাটে না।
- নিজের account-এ নিজের deploy করা relay বলে ঝুঁকিটা মূলত Cloudflare-এর
  ওপর ভরসার প্রশ্ন। তবু password, OTP, banking-এর screen live-এ
  দেখাবেন না — সেটা এমনিতেও এই app-এর নিয়মের বাইরে।
- Phone হারিয়ে গেলে বা code ফাঁস হলে: PC-তে নতুন লম্বা code বসিয়ে
  agent আবার চালু করুন, পুরনো code আর কাজ করবে না (room বদলে যাবে)।

## সমস্যা হলে

- `/health` না খুললে deploy হয়নি বা URL ভুল।
- Phone-এ connect না হলে: PC agent চালু আছে কিনা, দুই জায়গায় code
  হুবহু এক কিনা (আগে-পিছে ফাঁকা জায়গা থাকলেও চলবে, মাঝখানে বদল হলে
  চলবে না), relay URL এক কিনা দেখুন।
- PC console-এ `[relay]` লেখা line গুলো দেখুন, কোথায় আটকেছে সেখানে
  বলা থাকবে।

## কী test হয়েছে, কী হয়নি

- হয়েছে: relay code-এর syntax (`node --check`), আর mock দিয়ে ৯টা
  আচরণ test (`node --test relay/test/relay.test.mjs`) — auth proof,
  ভুল proof আটকানো, পুরনো proof আবার চালানো আটকানো, frame এপাশ-ওপাশ
  (বড় frame আর binary সহ), PC ঘুমিয়ে থাকলে command জমা রাখা, rate
  limit, ভুয়া control frame ঠেকানো।
- হয়নি: আসল Cloudflare-এ deploy, আসল phone (mobile data) আর আসল PC
  (shared IP) দিয়ে connect। সেটাই আসল প্রমাণ, deploy-এর পর হবে।
