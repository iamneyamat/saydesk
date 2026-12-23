# SayDesk — Relay আর Security Design

তারিখ: ২০ ডিসেম্বর ২০২৬। এটা প্রথম দিকের design note। এখন আসলে কী চলে সেটা ঠিক নিচের অংশে, আর বসানোর ধাপ [relay/DEPLOY.md](../relay/DEPLOY.md)-তে।

> **২২ ডিসেম্বর ২০২৬, এখন code-এ যা আছে:** নিচের design-এর WebRTC, আলাদা device key আর TURN বানানো হয়নি। Phone আর PC দুটোই relay-তে WebSocket খোলে, আর সব message pairing code থেকে বানানো key দিয়ে encrypt হয়ে যায় (`agent-core/src/secure.rs`, `phone-app/lib/connection/`)। Relay শুধু আকার, সময় আর IP দেখে। PC-তে Pair phone > "Use away from home" চালু করে নিজের relay-র ঠিকানা বসিয়ে Save address চাপলে relay চলে। আসল relay দিয়ে test code-এ মাপা: connect ১.২ থেকে ১.৪ সেকেন্ড, command-এর উত্তর ০.২ থেকে ০.৩ সেকেন্ড। আসল phone আর mobile data-তে পরীক্ষা বাকি। কোনটা খোলা আছে: `security-audit.md`-এর শুরুর table।

মূল কথা এক লাইনে: বাসার internet shared IP (CGNAT) হলেও সমস্যা নেই, কারণ PC-ও বাইরে থেকে আসা connection-এর জন্য অপেক্ষা করবে না, phone-ও না। দুইটাই নিজে থেকে বাইরের একটা ঠিকানায় connection খুলবে, সেখানে প্রথমে দেখা হবে, তারপর হয় সরাসরি নিজেদের মধ্যে কথা হবে, না হলে মাঝখানের relay দিয়ে যাবে। Router-এ কোনো setting বদলাতে হবে না, port forward লাগবে না, TP-Link router যেমন আছে তেমনই থাকবে।

## ১. Connection কীভাবে হবে (CGNAT-এর ভেতর থেকে)

### কেন সরাসরি ঢোকা যায় না

Shared IP মানে বাসার router-এর বাইরের ঠিকানাটা আসলে আরও অনেক বাসার সঙ্গে ভাগ করা। বাইরে থেকে কেউ ওই ঠিকানায় connection পাঠালে সেটা কোন বাসার PC-তে যাবে, ISP-র যন্ত্র সেটা জানে না, তাই প্যাকেট ফেলে দেয়। Router-এ port forward করলেও লাভ নেই, কারণ আটকাটা router-এ না, ISP-র কাছে। তাই "phone থেকে সরাসরি PC-র ঠিকানায় ঢোকা" এই পথটাই বাদ।

### যেই পথে হবে: দুই দিক থেকেই outbound

ভেতর থেকে বাইরে connection খোলা সবসময় চলে, CGNAT-এও চলে। তাই:

1. PC চালু হলেই PC-র agent নিজে থেকে signaling server-এ একটা WebSocket connection খুলে বসে থাকবে (wss, মানে TLS-এর ওপর দিয়ে)। এটা সবসময় খোলা থাকবে, মাঝে মাঝে ছোট ping যাবে যাতে connection মরে না যায়।
2. Phone app খুললেও একই signaling server-এ connection খুলবে।
3. Signaling server দুইজনকে একই "room"-এ মেলাবে। Room মানে শুধু একটা নাম/নম্বর, যেটা pairing-এর সময় তৈরি হবে (নিচে ৩ নম্বর অংশে আছে)।
4. এরপর phone আর PC নিজেদের মধ্যে WebRTC connection বানানোর চেষ্টা করবে। Signaling server শুধু পরিচয় করিয়ে দেওয়ার খবরগুলো (offer, answer, ICE candidate) এপাশ-ওপাশ পৌঁছে দেবে। আসল কাজের data signaling server দিয়ে যাবে না।
5. WebRTC-র ভেতরে প্রথমে STUN দিয়ে সরাসরি পথ খোঁজা হবে। দুই দিকের NAT যদি সহযোগিতা করে, তাহলে phone আর PC সরাসরি নিজেদের মধ্যে কথা বলবে, মাঝখানে কেউ থাকবে না। এটাই সবচেয়ে দ্রুত আর সবচেয়ে সস্তা পথ।
6. সরাসরি পথ না মিললে (CGNAT-এ এটা হতেই পারে, বিশেষ করে দুই দিকেই কড়া NAT থাকলে) WebRTC নিজে থেকেই TURN relay ব্যবহার করবে। তখন data মাঝখানের relay server ঘুরে যাবে, কিন্তু encryption আগের মতোই থাকবে (৪ নম্বর অংশ দেখুন)। ব্যবহারকারীকে কিছু করতে হবে না, app নিজে বুঝে নেবে কোন পথে গেল, আর screen-এ ছোট করে দেখাবে "সরাসরি" নাকি "relay দিয়ে"।

সত্যি কথা হলো, বাসার CGNAT + phone-এর mobile data, এই দুইটা মিললে সরাসরি পথ মেলার সম্ভাবনা কম। বেশির ভাগ সময় relay দিয়েই যাবে ধরে নিয়ে design করা ভালো। সরাসরি মিললে সেটা বাড়তি পাওয়া।

### দুইটা channel আলাদা

একই WebRTC connection-এর ভেতরে দুই ধরনের data যাবে, আলাদা আলাদা channel-এ:

**Command channel** — WebRTC DataChannel, reliable আর ordered mode-এ। এখান দিয়ে যাবে: phone থেকে command, PC থেকে ফলাফল, permission চাওয়া আর অনুমতি দেওয়া, file-এর ছোট টুকরো, agent-এর অবস্থা (কাজ চলছে / আটকে আছে / শেষ)। এটা ছোট data, কিন্তু একটা অক্ষরও হারানো চলবে না, তাই reliable mode। Command যেন live screen-এর ভিড়ে আটকে না যায়, সেজন্য এই channel-এর priority বেশি থাকবে।

**Live screen channel** — WebRTC video track। PC-র screen ধরে H.264 বা VP8 দিয়ে encode করে পাঠানো হবে। এখানে এক-দুইটা frame হারালে ক্ষতি নেই, কিন্তু দেরি হলে চলবে না, তাই এই channel দেরি কমানোর দিকে ঝুঁকবে, দরকার হলে quality কমিয়ে দেবে। Phone থেকে touch/click/keyboard-এর input যাবে আরেকটা ছোট DataChannel দিয়ে, যেটা unreliable mode-এ থাকবে, কারণ পুরনো mouse position পৌঁছে লাভ নেই, সবচেয়ে নতুনটাই দরকার।

আলাদা রাখার লাভ: live screen আটকে গেলেও command যাবে, command-এর উত্তরের জন্য screen-এর frame-এর অপেক্ষা করতে হবে না। আর permission-এর মতো জরুরি খবর কখনো ভিডিওর পেছনে লাইন ধরে থাকবে না।

### WebRTC একেবারেই না চললে

কোনো network-এ UDP পুরোপুরি বন্ধ থাকলে WebRTC ব্যর্থ হতে পারে। তখন শেষ ভরসা হিসেবে command channel signaling WebSocket দিয়েই চলবে, message-level encryption দিয়ে (৪ নম্বর অংশ)। তাতে লেখা command আর ফলাফল যাবে-আসবে, কিন্তু live screen চলবে না, বড়জোর মাঝে মাঝে একটা করে screenshot। v0.1-এ এই fallback রাখা হবে শুধু command-এর জন্য, live screen-এর জন্য না। এটা design-এর সিদ্ধান্ত, এখনো বানানো হয়নি।

### Connection ভেঙে গেলে

Internet এক মুহূর্তের জন্য গেলে বা phone-এর network বদলালে (Wi-Fi থেকে mobile data) WebRTC-তে ICE restart করে আবার পথ খোঁজা হবে, নতুন করে pairing লাগবে না। Signaling WebSocket ভেঙে গেলে দুই দিকই নিজে থেকে আবার connect করবে, অপেক্ষার সময় আস্তে আস্তে বাড়িয়ে (যেমন ১ সেকেন্ড, ২, ৫, ১০, সর্বোচ্চ ৬০ সেকেন্ড), যাতে server-এর ওপর একসঙ্গে চাপ না পড়ে। PC ঘুমিয়ে থাকলে phone command পাঠালে সেটা server-এ encrypted অবস্থায় জমা থাকবে, PC জাগলেই পেয়ে যাবে (৭ নম্বর অংশ)। জমা command-এর মেয়াদ থাকবে, যেমন ১৫ মিনিট, তারপর সেটা ফেলে দেওয়া হবে, যাতে পুরনো command হঠাৎ অনেক পরে চলতে না শুরু করে।

## ২. Cloudflare free tier — যাচাই করা তথ্য

নিচের সংখ্যাগুলো ২০ ডিসেম্বর ২০২৬-এ Cloudflare-এর নিজের docs আর কয়েকটা স্বাধীন সূত্র দেখে নেওয়া। দাম আর সীমা বদলাতে পারে, deploy করার আগে আবার দেখে নিতে হবে।

### Signaling: Cloudflare Workers + Durable Objects

- Workers Free plan-এ প্রতিদিন 100,000 request, প্রতি request-এ 10 ms CPU time। সীমা প্রতিদিন 00:00 UTC-তে নতুন করে শুরু হয়। সূত্র: Cloudflare Workers pricing docs (developers.cloudflare.com/workers/platform/pricing)।
- Durable Objects Free plan-এও আছে (শুধু SQLite-backed ধরনেরটা): প্রতিদিন 100,000 request আর 13,000 GB-second duration। WebSocket message গোনা হয় 20:1 হিসাবে, মানে 100টা message = 5টা request। WebSocket Hibernation API ব্যবহার করলে socket খোলা থাকলেও object ঘুমিয়ে থাকে, তখন duration গোনা হয় না। সূত্র: Cloudflare Durable Objects pricing docs (developers.cloudflare.com/durable-objects/platform/pricing)।
- আমাদের হিসাব: PC আর phone মিলে প্রতিদিন বড়জোর কয়েকশো connection আর কয়েক হাজার ছোট message। Free সীমার ধারেকাছেও যাবে না। একটা বাসার জন্য এটা অনেক বেশি জায়গা।
- Workers Free শুরু করতে card লাগে না, শুধু email দিয়ে account খুললেই হয়। একাধিক সূত্রে এটা বলা আছে, Cloudflare-এর plans page-এও "no credit card required" লেখা থাকে বলে সূত্রগুলো জানিয়েছে। আমরা নিজে account খুলে পরীক্ষা করিনি, তাই এটা সূত্রের কথা, নিজে দেখা না।
- সীমা পার হলে Free plan-এ request ব্যর্থ হবে, বিল আসবে না, কারণ card-ই দেওয়া নেই। পরের দিন আবার চলবে।

### TURN relay: Cloudflare Realtime

- প্রতি মাসে প্রথম 1,000 GB egress free। Egress মানে Cloudflare থেকে client-এর দিকে পাঠানো data। SFU আর TURN মিলে এই একটাই allowance, আলাদা আলাদা না। আমরা SFU ব্যবহার করব না, তাই পুরো 1,000 GB-ই TURN-এর জন্য থাকবে।
- 1,000 GB পার হলে প্রতি GB $0.05। সূত্র: Cloudflare Realtime TURN FAQ (developers.cloudflare.com/realtime/turn/faq), ২০ ডিসেম্বর ২০২৬-এ পড়া।
- STUN service (stun.cloudflare.com) free আর unlimited, একই FAQ-তে বলা আছে।
- TURN credential সর্বোচ্চ 48 ঘণ্টার মেয়াদে দেওয়া যায়, আমাদের design-এ ১ ঘণ্টার মেয়াদ দেওয়া হবে, দরকার হলে নতুন করে নেওয়া হবে। Credential তৈরি হয় server-side TURN key দিয়ে, key কখনো phone বা PC-তে যাবে না, শুধু ছোট মেয়াদের username/password যাবে। সূত্র: Cloudflare "Generate Credentials" docs (developers.cloudflare.com/realtime/turn/generate-credentials)।
- আমাদের হিসাব: live screen 2 Mbps গতিতে চললে ঘণ্টায় প্রায় 0.9 GB। সেই হিসাবে 1,000 GB দিয়ে মাসে প্রায় 1,100 ঘণ্টা live screen চলবে। প্রতিদিন কয়েক ঘণ্টা ব্যবহারে free সীমা শেষ হওয়ার কথা না। Command channel-এর data এর তুলনায় প্রায় শূন্য।

### যেটা যাচাই হয়নি, সৎভাবে

- **Realtime (TURN) চালু করতে card লাগে কিনা, সেটা Cloudflare-এর docs-এ স্পষ্ট করে পাওয়া যায়নি।** একটা স্বাধীন সূত্র (freetier.wiki) বলেছে card লাগবে কিনা সেটা প্রকাশিত তথ্যে নেই। Workers-এর বেলায় card লাগে না এটা মোটামুটি নিশ্চিত, কিন্তু TURN key বানানোর সময় dashboard card চাইতেও পারে, নাও চাইতে পারে। এটা account খুলে নিজে দেখা ছাড়া বলা যাবে না। Design এমনভাবে করা যে card চাইলে সিদ্ধান্তটা তখন নেওয়া যাবে, code বদলাতে হবে না।
- **Free allowance শেষ হলে কী হবে, সেটাও স্পষ্ট না।** Docs-এ কোনো hard stop-এর কথা নেই। Card দেওয়া থাকলে 1,000 GB-এর পর থেকে বিল আসতে পারে। Card দেওয়া না থাকলে হয়তো relay বন্ধ হয়ে যাবে। খরচ শূন্য রাখতে হলে হয় card দেওয়াই যাবে না, নয়তো app-এর ভেতরে নিজেদের হিসাব রাখতে হবে (মাসে কত GB গেল) আর সীমার কাছে গেলে live screen-এর quality কমিয়ে বা relay বন্ধ করে দিতে হবে। v0.1-এ app-এর ভেতরে এই হিসাব রাখা হবে, মাসে 800 GB পার হলে সতর্ক করবে, 950 GB-তে relay দিয়ে live screen বন্ধ করে শুধু command চলবে। এই সংখ্যাগুলো আমাদের নিজেদের বসানো সতর্কতা, Cloudflare-এর সীমা না।
- Cloudflare চাইলে যেকোনো সময় free tier বদলে দিতে পারে। সেজন্য signaling code এমনভাবে লেখা যে অন্য server-এ (যেমন নিজের ছোট VPS বা অন্য free service) তুলে নেওয়া যাবে, phone/PC-র app-এ শুধু server-এর ঠিকানা বদলাতে হবে।

### Code কোথায় আছে

Signaling server-এর ছোট আসল code লেখা হয়েছে `relay/` folder-এ: একটা Cloudflare Worker আর একটা Durable Object, WebSocket দিয়ে PC আর phone-কে এক room-এ মেলায়, offer/answer/ICE এপাশ-ওপাশ পৌঁছে দেয়, আর যাচাই করা client-কে ছোট মেয়াদের TURN credential দেয়। Deploy করা হয়নি। Deploy-এর ধাপ `relay/README.md`-তে আছে। Code-টা syntax পরীক্ষা করা হয়েছে, কিন্তু আসল Cloudflare-এ তুলে পরীক্ষা করা হয়নি, তাই "চলবে" বলা যাবে না, বলা যাবে "লেখা হয়েছে, পরীক্ষা বাকি"।

## ৩. Pairing: QR code আর গোপন key

Pairing মানে phone আর PC প্রথমবার একে অপরকে চিনে নেওয়া। এটা একবারই হবে, PC-র সামনে বসে। এরপর থেকে দুইজন দুইজনকে চিনবে, বাইরের কেউ মাঝখানে ঢুকতে পারবে না।

### ধাপে ধাপে

1. PC-তে setup চালালে PC নিজে একজোড়া identity key বানাবে (Ed25519): একটা private key, যেটা PC ছাড়া কেউ জানবে না, আর একটা public key, যেটা সবাইকে বলা যায়। একইভাবে phone app প্রথমবার খুললে phone নিজের identity key বানাবে।
2. PC screen-এ একটা QR code দেখাবে। QR-এর ভেতরে থাকবে: signaling server-এর ঠিকানা, একটা এলোমেলো room নম্বর (128-bit, অনুমান করা যাবে না), PC-র public key, আর একবার ব্যবহারের একটা pairing token, যার মেয়াদ ১০ মিনিট।
3. Phone দিয়ে QR scan করলে phone signaling server হয়ে PC-র সঙ্গে যোগাযোগ করবে, নিজের public key পাঠাবে, আর pairing token দিয়ে প্রমাণ করবে যে সে QR-টা আসলেই দেখেছে।
4. তখন PC screen-এ আর phone screen-এ একই ৬ সংখ্যার code দেখাবে। এই code দুইজনের public key থেকে হিসাব করে বানানো। দুই screen-এ code মিললে বুঝতে হবে মাঝখানে কেউ নেই। ব্যবহারকারী PC-তে "অনুমতি দিন" চাপলেই pairing শেষ।
5. Pairing শেষ হলে token-টা পুড়িয়ে ফেলা হবে, দ্বিতীয়বার ব্যবহার করা যাবে না। PC phone-এর public key মনে রাখবে, phone PC-র public key মনে রাখবে।

### Key কোথায় থাকবে

- PC-র private key Windows-এর নিজের সুরক্ষিত জায়গায় থাকবে (DPAPI দিয়ে encrypt করে, বা Windows Credential Manager-এ)। File আকারে খোলা অবস্থায় কোথাও থাকবে না।
- Phone-এর private key Android Keystore-এ থাকবে, যেখান থেকে key বের করে নেওয়া যায় না, শুধু sign করার কাজে ব্যবহার করা যায়।
- Public key দুই জায়গাতেই থাকতে পারে, এটা গোপন না।
- Signaling server-এ কোনো private key থাকবে না, গোপন key-ও না। Server-এ থাকবে শুধু room নম্বর আর যাচাই করার জন্য একটা verifier hash।

### অন্য কেউ কেন ঢুকতে পারবে না

- Room নম্বর 128-bit এলোমেলো, QR না দেখলে জানার উপায় নেই, অনুমান করে মেলানো বাস্তবে অসম্ভব।
- Room নম্বর জানলেও হবে না। প্রতিবার connection-এর সময় দুই দিককেই প্রমাণ করতে হবে যে তাদের কাছে private key আছে (server একটা এলোমেলো challenge পাঠাবে, client সেটা sign করে ফেরত পাঠাবে, server public key দিয়ে যাচাই করবে)। Private key শুধু আসল phone আর আসল PC-তেই আছে।
- Pairing-এর সময় ৬ সংখ্যার code মিলিয়ে দেখা হয় বলে মাঝখানে বসে কেউ নিজের key ঢুকিয়ে দিলে code মিলবে না, ব্যবহারকারী ধরে ফেলবে।
- WebRTC connection বানানোর সময় DTLS fingerprint-ও identity key দিয়ে sign করে পাঠানো হবে আর অপর দিক সেটা যাচাই করবে। ফলে signaling server নিজে চাইলেও মাঝখানে বসে data পড়তে পারবে না, কারণ সে fingerprint বদলে দিলে sign মিলবে না।

### Pairing বাতিল করা

- PC থেকে: paired phone-এর তালিকা থেকে phone-টা মুছে দিলেই হবে। সঙ্গে সঙ্গে room নম্বর বদলে যাবে, পুরনো room server থেকে মুছে যাবে, চলতি connection কেটে যাবে। ওই phone আর কখনো ঢুকতে পারবে না, নতুন করে QR scan করে pairing করতে হবে।
- Phone থেকে: PC-টা মুছে দিলে phone তার কাছে থাকা PC-র public key আর room নম্বর ফেলে দেবে।
- Phone হারিয়ে গেলে PC থেকে বাতিল করাটাই আসল পথ, তাই PC-র এই setting-টা সহজ জায়গায় রাখতে হবে, লুকানো menu-তে না।
- TURN credential-এর মেয়াদ মাত্র ১ ঘণ্টা, তাই বাতিল করার পর পুরনো credential দিয়ে relay ব্যবহার করার সুযোগও অল্প সময়ের মধ্যে শেষ হয়ে যাবে। দরকার হলে Cloudflare-এর API দিয়ে credential সঙ্গে সঙ্গে বাতিলও করা যায়, docs-এ সেই পথ আছে।

## ৪. Encryption: কোন channel-এ কী

### Live screen আর command (WebRTC)

WebRTC-তে encryption বাধ্যতামূলক, বন্ধ করার উপায় নেই। Video যাবে DTLS-SRTP দিয়ে, DataChannel যাবে DTLS-এর ওপর SCTP দিয়ে। মানে phone আর PC-র মধ্যে data encrypt হয়েই যাবে, সরাসরি গেলেও, relay ঘুরে গেলেও। Relay server শুধু encrypt করা প্যাকেট এপাশ-ওপাশ পৌঁছে দেয়, ভেতরে কী আছে পড়তে পারে না। Cloudflare-এর নিজের FAQ-তেও এটা বলা আছে: TURN দিয়ে WebRTC গেলে তারা media-র ভেতরের জিনিস দেখতে পারে না, শুধু IP ঠিকানা, port আর session-এর সময়ের মতো metadata তাদের কাছে যায়।

শর্ত একটাই: DTLS fingerprint যাচাই ঠিকমতো করতে হবে (৩ নম্বর অংশে যেমন বলা আছে)। Fingerprint যাচাই না করলে মাঝখানের কেউ নিজেকে PC সাজিয়ে বসতে পারত। আমাদের design-এ fingerprint identity key দিয়ে sign করা থাকবে, তাই এই ফাঁকটা বন্ধ।

### Signaling (WebSocket)

Signaling WebSocket চলবে wss দিয়ে, মানে TLS encryption থাকবে। তাতে রাস্তার মাঝখানের কেউ (ISP, public Wi-Fi) কিছু পড়তে পারবে না। কিন্তু signaling server নিজে message-গুলো দেখতে পাবে, কারণ TLS শেষ হয় server-এ এসে।

সেজন্য signaling message-এর ভেতরের আসল অংশটা (offer, answer, ICE candidate, জমা command) আবার আলাদা করে encrypt করা হবে phone আর PC-র নিজেদের মধ্যে, যাতে server শুধু encrypt করা blob দেখে। পদ্ধতি: দুই দিকের identity key থেকে X25519 দিয়ে shared secret বানানো, সেখান থেকে HKDF দিয়ে session key, তারপর AES-GCM বা ChaCha20-Poly1305 দিয়ে প্রতিটা message encrypt করা, প্রতিবার আলাদা nonce। কোন library ব্যবহার হবে সেটা PC আর phone-এর code লেখার সময় ঠিক হবে, পদ্ধতিটা এখানে ঠিক করে দেওয়া হলো।

Server তখন যা দেখতে পাবে: কোন room-এ কখন কে connect করল, কত বড় message গেল, IP ঠিকানা। যা দেখতে পাবে না: command কী, screen-এ কী আছে, file-এর ভেতরে কী।

### Relay মাঝখানে কী দেখতে পারে, সৎভাবে

| কে | যা দেখতে পারে | যা পারে না |
|---|---|---|
| Signaling server (Cloudflare Worker) | Room নম্বর, কখন connect হলো, IP ঠিকানা, message-এর আকার আর সময় | Command, screen, file, password — সব encrypt করা |
| TURN relay (Cloudflare) | দুই দিকের IP, কত data গেল, কখন গেল | Screen-এর ছবি, command-এর লেখা — DTLS দিয়ে encrypt করা |
| ISP / Wi-Fi | কোন server-এ connection গেছে, কত data যাচ্ছে | ভেতরের কিছুই না, TLS আর DTLS দুইটাই আছে |
| Phone হাতে পাওয়া কেউ | App খুলতে পারলে সবকিছু, যদি phone-এর lock খোলা থাকে | — |

শেষ লাইনটাই সবচেয়ে বড় ঝুঁকি। Encryption যতই ভালো হোক, phone unlock অবস্থায় অন্যের হাতে গেলে সে PC-তে ঢুকতে পারবে। সেজন্য app খোলার সময় fingerprint বা PIN চাওয়া হবে, আর permission gate (পরের অংশ) তো আছেই। PC-র দিকেও একই কথা: PC unlock অবস্থায় অন্য কেউ বসলে সে pairing বাতিল বা নতুন pairing করতে পারবে। এটা এই ধরনের সব app-এরই সীমা, আমাদেরও।

আরেকটা সৎ কথা: Cloudflare চাইলে service বন্ধ করে দিতে পারে বা free tier তুলে নিতে পারে। তাতে data ফাঁস হবে না, কিন্তু app চলবে না, যতক্ষণ না অন্য server-এ তোলা হচ্ছে।

## ৫. Permission gate: কোন কাজে অনুমতি লাগবে

মূল নিয়ম: যেই কাজ উল্টানো যায় না বা বাইরের কারো কাছে যায়, সেই কাজের আগে phone-এ অনুমতি চাইতে হবে। অনুমতি না পেলে কাজ হবে না। চুপচাপ করে ফেলা যাবে না।

### স্তর ভাগ

**স্তর ০ — অনুমতি ছাড়াই চলবে (শুধু দেখা/পড়া)**
- Screen দেখা, file-এর তালিকা দেখা, file খুলে পড়া
- কোন app চলছে, PC-র অবস্থা জানা
- Screenshot নেওয়া (mask করা অবস্থায়, ৬ নম্বর অংশ)

**স্তর ১ — চলবে, কিন্তু phone-এ জানিয়ে দেওয়া হবে**
- App খোলা বা বন্ধ করা (save না করা কাজ থাকলে বন্ধ করা যাবে না, তখন স্তর ২)
- লেখা type করা, কিন্তু send/submit না করা
- নতুন file বানানো, copy বানানো
- Download করা

**স্তর ২ — আগে phone-এ অনুমতি, তারপর কাজ**
- Message/email send করা, form submit করা, post করা
- File save করে পুরনো লেখার ওপর লিখে ফেলা (overwrite)
- File delete করা (recycle bin-এ পাঠানো হলেও)
- Software install বা update করা
- Script বা command চালানো (terminal-এ কিছু চালানো)
- PC restart বা shutdown করা
- Setting বদলানো

**স্তর ৩ — v0.1-এ agent করবেই না, ব্যবহারকারী নিজে করবেন**
- টাকা পাঠানো, payment, banking-এর যেকোনো কাজ
- Password বা OTP type করা
- File স্থায়ীভাবে delete করা (recycle bin থেকেও মোছা)
- Security setting বদলানো (antivirus বন্ধ করা, firewall, নতুন user বানানো)
- Pairing বদলানো বা নতুন device যোগ করা

স্তর ৩-এর কাজে agent শুধু screen-টা ওই জায়গা পর্যন্ত এনে দেবে, তারপর থামবে। বাকিটা ব্যবহারকারী নিজে phone থেকে live screen দেখে নিজের হাতে করবেন, বা PC-তে বসে করবেন। এই সীমাটা ইচ্ছা করে বসানো, পরে চাইলে বদলানো যাবে, কিন্তু v0.1-এ এটাই থাকবে।

### অনুমতি চাওয়ার ধরন

- Phone-এ পরিষ্কার করে লেখা থাকবে কী হতে যাচ্ছে: "Email পাঠানো হবে — কাকে, বিষয় কী" বা "File delete হবে — কোন file, কোথায় আছে"। শুধু "অনুমতি দিন?" লিখে রাখা যাবে না, কারণ তাতে না বুঝে চাপ দেওয়ার সুযোগ থাকে।
- অনুমতি শুধু ওই একটা কাজের জন্যই খাটবে। কাজের বিবরণ বদলে গেলে (অন্য কাউকে email, অন্য file delete) আগের অনুমতি চলবে না, আবার চাইতে হবে। ভেতরে ভেতরে অনুমতিটা কাজের বিবরণের hash-এর সঙ্গে বাঁধা থাকবে, একবার ব্যবহার হলেই শেষ।
- স্তর ২-এর অনুমতিতে fingerprint বা PIN লাগবে, শুধু একটা button চাপলেই হবে না। যাতে phone অন্যের হাতে থাকলেও সহজে অনুমতি দেওয়া না যায়।
- একসঙ্গে অনেকগুলো অনুমতি জমিয়ে "সব অনুমতি দিন" জাতীয় button থাকবে না। প্রতিটা কাজ আলাদা করে দেখতে হবে।

### Timeout হলে কী হবে

- অনুমতি চাওয়ার পর ৬০ সেকেন্ডের মধ্যে উত্তর না এলে ধরে নেওয়া হবে অনুমতি দেওয়া হয়নি। কাজটা হবে না, agent ওই জায়গায় থেমে থাকবে আর phone-এ জানাবে "অনুমতি পাওয়া যায়নি, কাজ থামিয়ে রাখা হয়েছে"।
- Timeout মানে "হ্যাঁ" কখনোই না। উত্তর না পাওয়া মানেই না।
- একই কাজের জন্য বারবার অনুমতি চেয়ে বিরক্ত করা যাবে না। একবার timeout হলে agent থামবে, ব্যবহারকারী নিজে আবার command দিলে তখন আবার চাইবে।
- Phone offline থাকলে স্তর ২-এর কাজ এমনিতেই আটকে থাকবে, কারণ অনুমতি নেওয়ার উপায় নেই। স্তর ০ আর ১-এর কাজও phone ছাড়া চলবে না, কারণ command-ই আসবে phone থেকে। নিজে থেকে চলা routine-এর কথা এখানে বলা হচ্ছে না, সেটা আলাদা design, আর সেখানেও স্তর ২-এর কাজ অনুমতি ছাড়া চলবে না।

## ৬. Password / OTP / banking screen ঢেকে রাখা (mask)

উদ্দেশ্য দুইটা: live screen phone-এ গেলেও password যেন দেখা না যায়, আর agent নিজেও যেন password পড়তে না পারে। Mask করা হবে PC-তেই, screen encode করে পাঠানোর আগেই। মানে আসল ছবিটা PC ছাড়বেই না, phone-এ যাবে ঢাকা অবস্থায়।

### কীভাবে চেনা হবে

একটা উপায়ের ওপর ভরসা করা যাবে না, কয়েকটা স্তর একসঙ্গে থাকবে:

1. **Windows-এর নিজের তথ্য:** UI Automation দিয়ে জানা যায় কোন box-টা password-এর box (IsPassword)। সেই box-এর জায়গাটা কালো করে দেওয়া হবে। Browser-এর password box-ও সাধারণত এভাবেই ধরা পড়ে।
2. **App আর window চেনা:** Banking app, password manager (যেমন Bitwarden, 1Password), Windows-এর নিজের login/UAC screen — এগুলো সামনে এলে পুরো screen-টাই ঢেকে দেওয়া হবে, শুধু লেখা থাকবে "সংবেদনশীল screen, ঢেকে রাখা হয়েছে"। UAC আর login screen এমনিতেও সাধারণ উপায়ে ধরা যায় না, Windows নিজেই সেখানে বাধা দেয়, সেটা আমাদের পক্ষেই যায়।
3. **Browser-এর ঠিকানা:** ব্যবহারকারীর নিজের বানানো তালিকা থাকবে কোন কোন website-এ পুরো screen ঢাকতে হবে (bank, bKash/Nagad-এর web page, email-এর login page ইত্যাদি)। তালিকায় নতুন ঠিকানা যোগ করা সহজ হবে। শুরুতে কিছু পরিচিত ধরনের ঠিকানা (bank, payment) আগে থেকে চেনার চেষ্টা থাকবে, কিন্তু তালিকাটা শেষ পর্যন্ত ব্যবহারকারীর নিজের হাতে থাকবে।
4. **লেখা পড়ে চেনা (OCR):** Screen-এর লেখা PC-তেই পড়ে "OTP", "password", "PIN", "verification code" জাতীয় শব্দ খোঁজা হবে। মিললে ওই অংশটা বা পুরো window ঢেকে দেওয়া হবে। OCR PC-র বাইরে যাবে না, কোনো server-এ পাঠানো হবে না।
5. **ব্যবহারকারীর নিজের button:** Phone-এ একটা "screen ঢেকে রাখুন" button সবসময় থাকবে। চাপলেই live screen সঙ্গে সঙ্গে কালো হয়ে যাবে, আবার চাপলে ফিরবে। সন্দেহ হলেই এটা ব্যবহার করা যাবে।

### সীমা কোথায়, সৎভাবে

- কোনো app যদি নিজের মতো করে password box বানায় (Windows-এর নিয়ম না মেনে), তাহলে ১ নম্বর উপায়ে ধরা পড়বে না। OCR আর তালিকা দিয়ে ধরার চেষ্টা হবে, কিন্তু শতভাগ নিশ্চয়তা দেওয়া যাবে না।
- Notification-এ OTP এলে সেটা screen-এর কোণে ভেসে উঠতে পারে। Notification-এর জায়গাটা সবসময় ঢেকে রাখা একটা উপায়, কিন্তু তাতে দরকারি notification-ও দেখা যাবে না। v0.1-এ notification এলাকা ঢেকে রাখাই default থাকবে, ব্যবহারকারী চাইলে খুলতে পারবেন, নিজের ঝুঁকিতে।
- Screen বদলানোর মুহূর্তে একটা frame ঢাকার আগেই চলে যেতে পারে, এই ঝুঁকি পুরোপুরি দূর করা যায় না। কমানোর উপায়: সংবেদনশীল app সামনে এলেই আগে stream থামিয়ে তারপর mask চালু করা, যাতে ফাঁকটা যতটা সম্ভব ছোট হয়।
- Mask মানে agent ওই কাজটা করতে পারবে না। OTP পড়ে নিজে বসিয়ে দেওয়ার মতো কাজ agent করবে না, এটা স্তর ৩-এর নিয়মের সঙ্গেও মেলে। ব্যবহারকারী নিজে OTP বসাবেন।
- এই mask শুধু আমাদের app-এর live screen-এর জন্য। PC-র আসল monitor-এ যা দেখা যাচ্ছে সেটা বদলাবে না, পাশে দাঁড়ানো কেউ দেখতে পাবে।

## ৭. Wake: PC ঘুমিয়ে থাকলে বা বন্ধ থাকলে

### স্তর ভাগ

**PC চালু আছে:** সঙ্গে সঙ্গে কাজ হবে। Agent signaling server-এর সঙ্গে connect হয়ে বসে আছে, command এলেই শুরু।

**PC Sleep-এ আছে (সাধারণ ঘুম):** দুইভাবে হতে পারে। Phone থেকে command এলে server সেটা জমা রাখবে। PC নিজে থেকে মাঝে মাঝে জেগে উঠে দেখবে কোনো command জমা আছে কিনা, থাকলে পুরোপুরি জেগে কাজ শুরু করবে, না থাকলে আবার ঘুমিয়ে যাবে। এই জেগে ওঠার ব্যবধান হবে ৫ থেকে ১৫ মিনিটের মধ্যে, ব্যবহারকারী setting থেকে ঠিক করতে পারবেন। মানে Sleep-এ থাকা PC-তে command পৌঁছাতে সর্বোচ্চ ওই ব্যবধানটুকু দেরি হতে পারে। Windows-এ wake timer চালু থাকতে হবে ("Allow wake timers" setting), setup-এর সময় app নিজে এটা দেখে নেবে আর বন্ধ থাকলে চালু করার পথ দেখাবে। Laptop battery-তে চললে Windows অনেক সময় wake timer মানতে চায় না, সেটা setting-এ জানিয়ে দেওয়া হবে।

**PC Hibernate-এ আছে:** একই wake timer পদ্ধতি, তবে সব PC-তে Hibernate থেকে timer দিয়ে জাগা কাজ করে না, যন্ত্র আর setting-এর ওপর নির্ভর করে। যেখানে কাজ করে সেখানে ৫–১৫ মিনিটের ব্যবধানে জেগে দেখবে, যেখানে করে না সেখানে PC হাতে চালু করা ছাড়া উপায় নেই। Setup-এর সময় একবার পরীক্ষা করে জানিয়ে দেওয়া হবে এই PC-তে এটা চলবে কিনা, আন্দাজে "চলবে" বলা হবে না।

**PC পুরোপুরি Shutdown:** v0.1-এ এটা থাকবে না। Shutdown অবস্থা থেকে PC চালু করতে হলে বাসার ভেতরে আরেকটা যন্ত্র লাগে যেটা সবসময় চালু থাকে (router থেকে Wake-on-LAN পাঠানো, বা আলাদা ছোট device, বা smart plug আর BIOS-এ "বিদ্যুৎ এলেই চালু হও" setting)। এটা পরে যোগ করা যাবে, design-এ জায়গা রাখা আছে: ওই যন্ত্রটা signaling server-এর সঙ্গে connect হয়ে থাকবে, phone থেকে "PC চালু করুন" command এলে সে বাসার network-এ Wake-on-LAN packet পাঠাবে। কিন্তু v0.1-এ এটা বানানো হবে না, আর ব্যবহারকারীকে পরিষ্কার করে বলা হবে PC বন্ধ থাকলে app দিয়ে চালু করা যাবে না, Sleep-এ রাখলে যাবে।

### v0.1-এ আসলে যা থাকবে

- PC চালু: সঙ্গে সঙ্গে।
- PC Sleep: wake timer দিয়ে ৫–১৫ মিনিটের মধ্যে জেগে command নেওয়া। এটা v0.1-এর অংশ।
- PC Hibernate: যেই PC-তে wake timer কাজ করে সেখানে চলবে, না করলে চলবে না, setup-এ পরীক্ষা করে জানানো হবে।
- PC Shutdown: v0.1-এ নেই, পরে optional হিসেবে আসতে পারে।

একটা ব্যবহারিক কথা: প্রতিদিন ব্যবহারের জন্য PC Shutdown না করে Sleep-এ রাখলেই এই ব্যবস্থা সবচেয়ে ভালো চলবে। বিদ্যুৎ খরচ Sleep-এ খুবই কম। Setup-এর সময় এই কথাটা ব্যবহারকারীকে বুঝিয়ে বলা হবে, জোর করে setting বদলে দেওয়া হবে না।

## যা এখনো বাকি / যাচাই হয়নি

- Signaling code লেখা হয়েছে। প্রত্যেকে নিজের Cloudflare account-এ deploy করে নেন।
- Cloudflare TURN চালু করতে card লাগে কিনা জানা যায়নি, account খুলে দেখতে হবে।
- বাসার CGNAT-এ সরাসরি P2P মেলে কিনা, নাকি প্রতিবার relay লাগে, সেটা আসল network-এ পরীক্ষা না করে বলা যাবে না। Design দুইটার জন্যই তৈরি।
- Ed25519 আর X25519 কোন library দিয়ে হবে, সেটা PC (Windows) আর phone (Android) code লেখার সময় ঠিক হবে। Windows-এর নিজের CNG আর Android Keystore-এ সব algorithm সমানভাবে পাওয়া যায় না, এটা code শুরুর আগে যাচাই করতে হবে।
- Mask-এর OCR অংশটা কতটা নির্ভুল হবে, সেটা আসল banking/password screen দিয়ে পরীক্ষা না করে বলা যাবে না। পরীক্ষার সময় আসল password ব্যবহার করা যাবে না, নকল screen বানিয়ে পরীক্ষা করতে হবে।
