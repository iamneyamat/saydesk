# SayDesk — AI provider design

লেখা: ২০ ডিসেম্বর ২০২৬। এই doc-এর তথ্য ওই তারিখে Opensky আর Mikuda-র আসল GitHub repo/README পড়ে যাচাই করা। যেখানে README-তে সরাসরি পাইনি, সেখানে আলাদা করে লিখে দিয়েছি কোনটা অন্য source থেকে জানা, আর কোনটা এখনো যাচাই হয়নি।

মূল সিদ্ধান্তটা আগে বলে রাখি: **v0.1-এ আসল চলবে দুটো option — (ক) কোনো AI ছাড়া built-in command, আর (খ) user-এর নিজের Gemini free API key।** বাকিগুলো Settings-এ দেখানো গেলেও v0.1-এ চালু করা ঠিক হবে না। কেন, সেটা নিচে একটা একটা করে বলা আছে।

আরেকটা নিয়ম সব option-এর জন্যই খাটবে: API key থাকবে শুধু user-এর PC-তে। Phone app থেকে command যাবে relay হয়ে PC-তে, PC নিজে provider-কে call করবে। Key কখনো আমাদের server/relay-তে যাবে না, phone-এও রাখা হবে না।

## ১. Opensky যেভাবে connect করে (যাচাই করা)

Repo: https://github.com/saadkamal/opensky — License: **MIT** (repo-র license তথ্য আর README-র শেষের License অংশ দুটোতেই আছে)। README অনুযায়ী তখনকার version 0.9.4, macOS/Windows/Linux-এ চলে।

- **ChatGPT (subscription, API key ছাড়া):** README বলছে "Use ChatGPT" চাপলে sign in করতে হয়, আগে থেকে Codex ব্যবহার করলে সেই sign-in-ই কাজ করে, আর request গুলো plan-এর allowance থেকে কাটে। Codex না থাকলে Opensky নিজে OpenAI-এর sign-in program এনে দেয়। একটা জরুরি কথা README-তে পরিষ্কার লেখা আছে: request fail করলে app কখনো নিজে থেকে API billing-এ চলে যায় না।
  ভেতরে কীভাবে কাজ করে, সেটা README-তে বিস্তারিত নেই। Code পড়ে লেখা একটা বাইরের বিশ্লেষণ অনুযায়ী, Opensky নিজে OpenAI-কে সরাসরি call করে না; PC-তে `codex app-server --stdio` চালিয়ে Codex CLI-র ভেতর দিয়ে কথা বলে, আর model-কে শুধু একটা `desktop` নামের tool দেয়, shell/file-এর মতো বাকি tool বন্ধ রাখে। এই অংশটা আমি নিজে code খুলে যাচাই করিনি, তাই এটাকে "বাইরের source থেকে জানা" হিসেবেই ধরতে হবে।
- **Gemini Live (API key দিয়ে):** Google AI Studio থেকে নেওয়া নিজের API key বসাতে হয়। Live conversation চালু থাকলে voice আর screen একটানা Google-এর কাছে যায়, যতক্ষণ না Stop চাপা হয়। Live বন্ধ রাখলে text আর screenshot শুধু দরকারের সময় যায়। README-তে খরচের হিসাবও দেওয়া আছে — Live sharing যত বেশি সময় চালু থাকবে, খরচ তত বাড়বে।
- **Local (Ollama + Whisper):** দুইভাবে আছে। এক, "Keep it on this PC" option — একবার প্রায় 1.9 GB download হলে Qwen3-VL 2B model আর speech recognition দুটোই PC-তে চলে, internet ছাড়াও কাজ করে (Mac আর Windows-এ)। দুই, নিজের server connect করা — Ollama, LM Studio জাতীয় OpenAI-compatible server-এর address দিলে সেটা দিয়ে চলে। Mac/Windows-এ voice থেকে text PC-তেই হয়; Linux-এ Whisper নিজে যোগ করতে হয়।
- **কোনো AI ছাড়া:** account বা API key ছাড়াই built-in command চলে, যেমন `open downloads`, `scroll down`, `click`। Setup-এ "Decide later" চাপলেও এগুলো কাজ করে।

## ২. Mikuda যেভাবে connect করে (যাচাই করা)

Repo: https://github.com/ferdousmikdad/Mikuda — License: **MIT**। Rust-এ লেখা, Windows 10/11-এর জন্য beta। README নিজেই বলছে, প্রতিদিনের command আর Claude Code দিয়ে কাজ আসল computer-এ পরীক্ষা করা হয়েছে, বাকি অনেক অংশ বানানো হলেও যথেষ্ট পরীক্ষা হয়নি।

- **Built-in command (AI ছাড়া):** "Open calculator", "zip these", "set a timer" জাতীয় কাজ English আর Bangla দুই ভাষাতেই AI ছাড়া হয়। Voice থেকে text PC-তেই হয় Whisper দিয়ে। একটাই ব্যতিক্রম README-তে লেখা আছে: Bangla-র জন্য Sarvam বেছে নিলে voice Sarvam-এর কাছে যায়।
- **Claude:** Claude Code দিয়ে, অথবা নিজের API key দিয়ে। README বলছে Claude Code-ই সবচেয়ে বেশি পরীক্ষা করা।
- **ChatGPT:** Codex দিয়ে, মানে user-এর ChatGPT plan দিয়ে।
- **Gemini:** Gemini Live, নিজের key দিয়ে। Task চলার সময় Gemini Live video পায়।
- **Local model:** Settings থেকে এক click-এ download হয়, কিন্তু README বলছে এটা এখনো শুরুর দিকে (early)। **একটা সৎ কথা:** local model-এর পেছনে llama.cpp আছে কিনা, সেটা Mikuda-র README-তে আমি পাইনি। বাইরের একটা repo-বিশ্লেষণ site (RepoForAI) বলছে early llama.cpp path আছে। তাই llama.cpp-র কথাটা primary source থেকে যাচাই হয়নি বলে ধরতে হবে।
- এছাড়া OpenRouter, OpenAI, DeepSeek বা নিজের server-ও connect করা যায়, তবে README বলছে এগুলো নতুন আর শুরুর দিকে।
- আরেকটা কাজের জিনিস: `mikuda mcp` চালালে এটা MCP server হয়ে যায়, তখন Claude Code-এর মতো অন্য AI assistant Mikuda-র ভেতর দিয়ে screen দেখতে আর mouse/keyboard চালাতে পারে, একই permission নিয়ম মেনে।

দুই project-এর মিলটা খেয়াল করার মতো: দুটোই প্রথমে built-in command দিয়ে সহজ কাজ সারে, বড় কাজ গেলে তবেই AI provider-কে ডাকে। আমাদের design-ও এই পথেই যাবে।

## ৩. আমাদের Settings-এ provider option

Settings-এ পাঁচটা option থাকবে। প্রতিটার পাশে পরিষ্কার লেখা থাকবে এটা চালু আছে নাকি পরে আসবে। যেটা চলবে না, সেটা চালু আছে বলে দেখানো হবে না।

### (ক) কোনো AI না, শুধু built-in command — v0.1-এ চলবে

Bangla আর English command PC-র ভেতরেই বুঝে কাজ করবে, কোনো provider-কে call যাবে না। যেমন app/folder খোলা, scroll, type করা, key চাপা, volume কমানো-বাড়ানো জাতীয় নির্দিষ্ট কাজ।

কেন v0.1-এ এটা থাকতেই হবে: খরচ শূন্য, internet না থাকলেও চলে, screen-এর ছবি কোথাও যায় না, আর provider fail করলেও এই পথটা থাকে। সীমাটাও পরিষ্কার: যেই command তালিকায় নেই, সেটা এটা বুঝবে না। তখন app সোজা বলবে বুঝতে পারেনি, আন্দাজে কিছু করবে না।

### (খ) Gemini free API key (user-এর নিজের) — v0.1-এ চলবে, এটাই প্রধান AI পথ

User Google AI Studio থেকে নিজের free API key এনে PC-র Settings-এ বসাবেন। Key PC-তেই থাকবে (Windows-এর নিজের credential জায়গায় রাখার design, যাতে plain text file-এ না থাকে), relay/server/phone কোথাও যাবে না।

v0.1-এ Gemini Live-এর একটানা stream ব্যবহার করা হবে না। তার বদলে দরকারের সময় একবার করে call যাবে: command-এর text, সঙ্গে দরকার হলে screen-এর একটা screenshot। কারণ তিনটা: free limit তাড়াতাড়ি শেষ হবে না, বানানো সহজ, আর screen একটানা বাইরে যাচ্ছে না বলে user-এর নিয়ন্ত্রণ বেশি থাকে। Live পরে আলাদা option হিসেবে আসতে পারে, user নিজে চালু করলে তবেই।

Free limit নিয়ে সৎ কথা: limit কত, সেটা model আর project অনুযায়ী বদলায়, Google নিজেও সংখ্যা বদলাতে পারে। বাইরের source গুলো বলছে limit key অনুযায়ী না, project অনুযায়ী ধরা হয়, আর free tier-এ পাঠানো content Google তাদের product ভালো করার কাজে ব্যবহার করতে পারে। এই দুটো কথা আমি Google-এর নিজের page থেকে যাচাই করিনি, তাই build শুরুর আগে user-এর নিজের AI Studio project-এ limit দেখে, আর free tier-এর শর্ত পড়ে, তারপর model ঠিক করতে হবে। কোনো নির্দিষ্ট সংখ্যা ধরে design করা ঠিক হবে না। Limit শেষ হলে app পরিষ্কার বলবে limit শেষ, built-in command তখনো চলবে।

আরেকটা কথা Settings-এই লিখে দিতে হবে: এই option চালু থাকলে command আর screenshot Google-এর কাছে যাবে।

### (গ) ChatGPT / Codex subscription — পরে, v0.1-এ না

Opensky দেখিয়ে দিয়েছে পথটা আছে: PC-তে Codex CLI বসিয়ে, user নিজে ChatGPT দিয়ে sign in করলে, API key ছাড়াই plan-এর allowance থেকে কাজ চলে। OpenAI-এর developer doc-এও Codex app-server দিয়ে ChatGPT plan ব্যবহারের কথা আছে।

তবু v0.1-এ না, কারণ: PC-তে আলাদা করে Codex CLI বসানো আর sign in করানো setup-কে ভারী করে, app-server-এর protocol বদলাতে পারে, plan-এর limit শেষ হলে কী হবে সেটা সামলাতে হবে, আর পরীক্ষা করার মতো ChatGPT plan হাতে না থাকলে এটা যাচাই করা যাবে না। Gemini পথটা আগে ঠিকঠাক চলুক, তারপর এটা দ্বিতীয় cloud option হিসেবে আসবে। তখনো নিয়ম একই: sign in হবে PC-তে, OpenAI-এর নিজের flow দিয়ে, আমাদের app user-এর password বা token নিজে রাখবে না।

### (ঘ) Claude — পরে, আর subscription login আমাদের app-এ বসানো হবে না

Claude-এর দুটো পথ আলাদা করে বুঝতে হবে:

- **API key দিয়ে:** user নিজের Anthropic API key বসালে সেটা দিয়ে চলবে। এটা পরিষ্কার পথ, কিন্তু খরচ শূন্য থাকে না, তাই এটা default হবে না। পরে option হিসেবে আসতে পারে, যার key তার খরচ — Settings-এ সেটা লিখে দিতে হবে।
- **Claude subscription (Pro/Max) দিয়ে:** Anthropic-এর নিজের legal page বলছে, যারা product বানায় তাদের API key ব্যবহার করা উচিত; তৃতীয় পক্ষের app-এ claude.ai login দেওয়া, বা user-এর plan-এর credential দিয়ে request চালানো, Anthropic অনুমতি দেয় না। আবার একই page এটাও বলছে, user নিজে Anthropic-এর অপরিবর্তিত Claude Code binary-তে নিজের subscription দিয়ে sign in করলে সেটা আটকানো হচ্ছে না।

  Mikuda Claude Code দিয়ে চালায়, কিন্তু সেটা দেখে ধরে নেওয়া যাবে না যে আমাদের public app-এর জন্যও এটা ঠিক আছে। তাই design হলো: আমাদের app-এর ভেতরে "Claude দিয়ে login করুন" জাতীয় কিছু থাকবে না, user-এর Claude credential আমরা নেব না, রাখবও না। পরে যদি আসে, তাহলে শুধু এইভাবে: user নিজে PC-তে Claude Code বসিয়ে নিজে sign in করে রাখলে, আমাদের app সেটা আছে কিনা দেখে তার ভেতর দিয়ে কাজ করাতে পারে কিনা — সেটা তখন Anthropic-এর শর্ত আবার পড়ে, দরকার হলে তাদের কাছে জিজ্ঞেস করে, তারপর সিদ্ধান্ত। নিজের ব্যক্তিগত ব্যবহার আর সবার জন্য ছাড়া app — এই দুটোর নিয়ম এক নাও হতে পারে।

### (ঙ) Local model — পরে

PC-তেই model চালালে খরচ শূন্য আর screen বাইরে যায় না, এটা ভালো দিক। কিন্তু model download বড় (Opensky-র local option-এই প্রায় 1.9 GB), PC-র RAM/GPU অনুযায়ী গতি আর মান বদলায়, Bangla command ছোট model কতটা বুঝবে সেটা পরীক্ষা ছাড়া বলা যাবে না, আর voice-এর জন্য Whisper আলাদা করে বসাতে হয়। Ollama দিয়ে যাওয়া হবে নাকি llama.cpp দিয়ে, সেটাও তখনকার পরীক্ষা দেখে ঠিক হবে। v0.1-এ এটা বানাতে গেলে আসল কাজটাই পিছিয়ে যাবে, তাই পরে।

### সারসংক্ষেপ

| Option | v0.1 | কারণ |
|---|---|---|
| (ক) Built-in command | চলবে | খরচ শূন্য, offline চলে, provider fail করলেও থাকে |
| (খ) Gemini free API key | চলবে | খরচ শূন্য, key PC-তে থাকে, একবারের call-এ limit কম খরচ হয় |
| (গ) ChatGPT/Codex subscription | পরে | Codex CLI বসানো + sign in + protocol, পরীক্ষা ছাড়া ছাড়া যাবে না |
| (ঘ) Claude | পরে | API key-তে খরচ আছে; subscription login app-এ বসানো Anthropic-এর শর্তে আটকায় |
| (ঙ) Local model | পরে | বড় download, PC-র শক্তি অনুযায়ী ফল বদলায়, Bangla মান পরীক্ষা বাকি |

## ৪. Muse-র সঙ্গে সরাসরি connect করা যাবে কিনা

User-এর প্রশ্নটা ছিল, Muse-কে সরাসরি এই app-এর AI হিসেবে connect করা যায় কিনা। সৎ উত্তর: **phone app-এর ভেতরে Muse subscription login বসিয়ে চালানোর কোনো যাচাই করা পথ আমি পাইনি।** Muse হলো Meta-র personal agent; এর doc-এ তৃতীয় পক্ষের app-এর জন্য API key বা login দিয়ে Muse চালানোর কথা নেই।

যা যা পাওয়া গেছে, আলাদা করে বলছি:

- **উল্টো দিকের connection সম্ভব হতে পারে:** Muse নিজে বাইরের service-এর সঙ্গে connect করতে পারে custom connector/MCP দিয়ে। মানে ভবিষ্যতে আমাদের relay-র জন্য MCP server বানালে, user Muse-কে বললে Muse সেই পথে PC-তে command পাঠাতে পারবে, permission মেনে। এটা "app-এর ভেতরে Muse" না, এটা "Muse থেকে আমাদের app-কে ডাকা"। v0.1-এর কাজ না, পরে ভাবা যাবে।
- **Meta Model API:** Muse-র পেছনের model family API দিয়ে পাওয়া যায় বলে doc-এ আছে, কিন্তু সেটা টাকা দিয়ে কিনতে হয়। খরচ শূন্য রাখার শর্তের সঙ্গে এটা মেলে না, তাই v0.1-এ না।
- বাইরে কিছু তৃতীয় পক্ষের service Muse account দিয়ে চালানোর দাবি করে, সেগুলো Meta-র নিজের পথ না, টাকাও লাগে, account-এর credential অন্যের হাতে যাওয়ার ঝুঁকিও থাকে। ওই পথে যাওয়া হবে না।

## ৫. Opensky/Mikuda থেকে code নিলে নিয়ম

দুটো repo-ই MIT license-এর। MIT মানে code নেওয়া, বদলানো, নিজের product-এ ব্যবহার করা যায়, শর্ত মূলত একটাই: **আসল copyright notice আর license-এর লেখাটা সঙ্গে রাখতে হবে।**

আমাদের নিয়ম হবে:

- শুধু ধারণা নিলে (যেমন built-in command আগে, AI পরে — এই সাজানোটা) code copy হয় না, তবু README-তে দুই project-এর নাম আর link দিয়ে কৃতজ্ঞতা জানানো হবে। এটা ভদ্রতা, license-এর বাধ্যবাধকতা না।
- কোনো file বা code-এর অংশ সরাসরি নিলে: ওই file-এ আসল copyright line রাখতে হবে, project-এর `THIRD-PARTY-NOTICES.md`-তে কোন project থেকে, কোন license-এ নেওয়া হয়েছে লিখতে হবে, আর MIT license-এর পুরো লেখাটা সঙ্গে দিতে হবে। Code বদলালে সেটাও ওখানে লিখে রাখতে হবে।
- MIT license-এ কোনো warranty থাকে না — code ভাঙলে দায় আমাদেরই। তাই নেওয়া code নিজেদের পরীক্ষা ছাড়া ছাড়া হবে না।
- Model, voice file, আর provider গুলোর নিজের শর্ত আলাদা। Repo MIT হলেই তার ভেতরের সবকিছু MIT হয়ে যায় না; যেটা নেওয়া হবে, সেটার নিজের license আলাদা করে দেখতে হবে।

## ৬. Build শুরুর আগে যা যাচাই বাকি

- User-এর নিজের Google AI Studio project-এ কোন model free tier-এ আছে আর limit কত — নিজের চোখে দেখে তারপর model ঠিক করা।
- Free tier-এ পাঠানো screenshot/content নিয়ে Google-এর শর্ত নিজে পড়া।
- Bangla built-in command-এর প্রথম তালিকা: কোন কোন command v0.1-এ থাকবে, user নিজে ঠিক করে দিলে ভালো হয়।
- Gemini একবারের call-এ screenshot দেখে ঠিক জায়গায় click-এর নির্দেশ দিতে পারে কিনা, ছোট পরীক্ষা করে দেখা। এটা না চললে design বদলাতে হবে, আন্দাজে এগোনো যাবে না।

## Source

- Opensky repo ও README: https://github.com/saadkamal/opensky
- Mikuda repo ও README: https://github.com/ferdousmikdad/Mikuda
- Opensky-র Codex app-server পদ্ধতি নিয়ে বাইরের বিশ্লেষণ: https://sysnote.net/news/opensky-the-open-source-skydive-clone-reaches-chatgpt-through-codex-app-server-a
- Mikuda নিয়ে বাইরের বিশ্লেষণ (llama.cpp-র কথাটা এখান থেকে, README থেকে যাচাই হয়নি): https://repoforai.com/repo/ferdousmikdad/Mikuda
- Anthropic-এর Claude Code legal page: https://code.claude.com/docs/en/legal-and-compliance
- OpenAI-এর Codex app-server ও ChatGPT plan নিয়ে developer doc: https://developers.openai.com/siwc/token-sharing-open-source/codex-app-server
- Gemini free tier নিয়ে বাইরের লেখা (Google-এর নিজের page থেকে যাচাই বাকি): https://deftrouter.com/blog/gemini-api-free-tier
