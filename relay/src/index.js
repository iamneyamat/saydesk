// Remote PC Agent — relay server (Cloudflare Worker + Durable Object)
//
// কাজ: phone (mobile data) আর বাসার PC (shared IP / CGNAT) — দুইজনই
// নিজে থেকে বাইরে connection খোলে এই Worker-এ, Worker দুইজনকে একই
// room-এ মিলিয়ে frame এপাশ-ওপাশ পৌঁছে দেয়। Router-এ port forward
// লাগে না, TURN লাগে না — live screen-এর JPEG frame-ও (base64 JSON)
// এই WebSocket দিয়েই যায়।
//
// Pairing code কখনো এই server-এ আসে না। Client-রা code থেকে হিসাব করে:
//   roomId   = SHA-256("rpca-relay-room-v1:" + code)     এর প্রথম 32 hex
//   verifier = SHA-256("rpca-relay-verifier-v1:" + code) পুরো 64 hex
//   proof    = HMAC-SHA256(key = verifier bytes,
//                          data = role + ":" + ts + ":" + nonce)
// Server-এ থাকে শুধু verifier। Room নম্বর জানা মানেই code জানা প্রায়,
// কারণ room code-এর hash থেকে তৈরি — তাই code লম্বা হতে হবে
// (PC-র GUI/setup থেকে অন্তত 20+ অক্ষরের এলোমেলো code)। ছোট code
// (যেমন 6 সংখ্যা) হলে অনুমান করে ঢোকার ঝুঁকি থাকে; নিচের rate limit
// সেই চেষ্টা ধীর করে, কিন্তু লম্বা code-ই আসল সুরক্ষা।
//
// সৎ সীমা: পুরনো app-এর frame end-to-end encrypt করা নয়। wss (TLS)
// রাস্তায় পড়া আটকায়, কিন্তু Worker নিজে frame-এর ভেতরটা দেখতে পারে
// (command, screen-এর ছবি সবই)। এটা লুকানো হচ্ছে না।
//
// নতুন phone app আর PC app নিজেদের মধ্যে encrypt করে (secure.rs)। তখন
// এখানে শুধু binary frame আসে, ভেতরটা এই server পড়তে পারে না। পুরনো
// app হলে frame আগের মতো খোলাই আসে।

const MAX_FRAME_BYTES = 4 * 1024 * 1024; // live screen frame base64 সহ
const MAX_QUEUE_FRAME_BYTES = 64 * 1024; // জমা রাখার মতো ছোট frame
const MAX_QUEUED = 20; // ঘুমন্ত PC-র জন্য জমা frame-এর সংখ্যা
const QUEUE_TTL_MS = 15 * 60 * 1000; // জমা command-এর মেয়াদ ১৫ মিনিট
const TURN_TTL_SECONDS = 3600; // ১ ঘণ্টা (পরে WebRTC হলে লাগবে)
const AUTH_WINDOW_MS = 2 * 60 * 1000; // proof-এর timestamp-এর মেয়াদ
// দুই app-ই ২০-২৫ সেকেন্ড পরপর ping দেয়। এতক্ষণ চুপ মানে socket মৃত,
// যদিও দেখতে খোলা (phone range-এর বাইরে, PC ঘুমিয়ে)।
const SILENT_SOCKET_MS = 70 * 1000;
const PING = '{"__relay":"ping"}';
const AUTH_TIMEOUT_MS = 30 * 1000; // connect করে auth না করলে কেটে দেওয়া

// Rate limit: একই room-এ একই IP থেকে বারবার ভুল auth হলে কিছুক্ষণ বন্ধ।
const AUTH_FAIL_LIMIT = 10;
const AUTH_FAIL_WINDOW_MS = 10 * 60 * 1000;
const AUTH_BLOCK_MS = 15 * 60 * 1000;
// এক socket থেকে প্রতি মিনিটে সর্বোচ্চ frame (live screen 10 fps = 600)।
const MSG_LIMIT_PER_MINUTE = 1800;

export default {
  async fetch(request, env) {
    const url = new URL(request.url);

    if (url.pathname === "/health") {
      return json({ ok: true, service: "remote-pc-agent-relay" });
    }

    //   GET  /agent?room=<id>   PC agent-এর WebSocket
    //   GET  /phone?room=<id>   phone app-এর WebSocket
    //   GET  /ws?room=<id>&role=pc|phone   (পুরনো নাম, একই কাজ)
    //   POST /register?room=<id>  PC প্রথমবার verifier নিবন্ধন করে
    //   POST /purge?room=<id>     pairing বাতিল, room মুছে ফেলা
    //   POST /turn-credentials    পরে WebRTC হলে; এখন দরকার নেই
    const roomId =
      url.searchParams.get("room") || request.headers.get("x-room") || "";
    if (!/^[A-Za-z0-9_-]{16,128}$/.test(roomId)) {
      return json({ error: "bad_room" }, 400);
    }

    const id = env.PAIR_ROOM.idFromName(roomId);
    const stub = env.PAIR_ROOM.get(id);
    return stub.fetch(request);
  },
};

export class PairRoom {
  constructor(ctx, env) {
    this.ctx = ctx;
    this.env = env;
    // Rate limit-এর হিসাব memory-তে; object ঘুমিয়ে গেলে হিসাব মুছে যায়,
    // সেটা মেনে নেওয়া হয়েছে (auth fail-এর হিসাব storage-এ থাকে, নিচে)।
    this.msgWindows = new Map(); // ws -> { start, count }
    // Ping-এর জবাব Cloudflare নিজেই দেয়, object-কে জাগাতে হয় না।
    // শেষ ping-এর সময়টাও মনে রাখে, সেটা দিয়ে মৃত socket চেনা যায়।
    if (ctx.setWebSocketAutoResponse && globalThis.WebSocketRequestResponsePair) {
      ctx.setWebSocketAutoResponse(
        new WebSocketRequestResponsePair(PING, '{"__relay":"pong"}')
      );
    }
  }

  async fetch(request) {
    const url = new URL(request.url);

    if (url.pathname === "/register" && request.method === "POST") {
      return this.register(request);
    }
    if (url.pathname === "/purge" && request.method === "POST") {
      return this.purge(request);
    }
    if (url.pathname === "/turn-credentials" && request.method === "POST") {
      return this.turnCredentials(request);
    }
    if (url.pathname === "/agent") {
      return this.websocket(request, "pc");
    }
    if (url.pathname === "/phone") {
      return this.websocket(request, "phone");
    }
    if (url.pathname === "/ws") {
      const role = url.searchParams.get("role");
      if (role !== "pc" && role !== "phone") {
        return json({ error: "bad_role" }, 400);
      }
      return this.websocket(request, role);
    }
    return json({ error: "not_found" }, 404);
  }

  // PC প্রথমবার verifier নিবন্ধন করে। একই verifier আবার এলে ঠিক আছে
  // (PC restart হলে আবার register ডাকবে)। অন্য verifier এলে ফিরিয়ে
  // দেওয়া হয় — বদলাতে হলে আগে purge, তারপর নতুন code/room।
  // Body: { verifier, ts, proof } যেখানে
  // proof = HMAC-SHA256(verifier, "register:" + ts)।
  async register(request) {
    const body = await readJson(request);
    const verifier = body && body.verifier;
    if (typeof verifier !== "string" || !/^[0-9a-f]{64}$/.test(verifier)) {
      return json({ error: "bad_verifier" }, 400);
    }
    const ts = Number(body.ts);
    if (!Number.isFinite(ts) || Math.abs(Date.now() - ts) > AUTH_WINDOW_MS) {
      return json({ error: "stale_proof" }, 401);
    }
    const expected = await hmacHex(verifier, `register:${ts}`);
    if (!timingSafeEqual(expected, String(body.proof || "").toLowerCase())) {
      return json({ error: "unauthorized" }, 401);
    }
    const existing = await this.ctx.storage.get("verifier");
    if (existing && existing !== verifier) {
      return json({ error: "already_registered" }, 409);
    }
    if (!existing) {
      await this.ctx.storage.put("verifier", verifier);
    }
    return json({ ok: true });
  }

  // Pairing বাতিল: যাচাই করে room-এর সবকিছু মুছে ফেলা, চলতি socket কেটে দেওয়া।
  async purge(request) {
    if (!(await this.verifyProof(request))) {
      return json({ error: "unauthorized" }, 401);
    }
    for (const ws of this.ctx.getWebSockets()) {
      try {
        ws.close(4001, "pairing_revoked");
      } catch (_) {}
    }
    await this.ctx.storage.deleteAll();
    return json({ ok: true });
  }

  // ছোট মেয়াদের TURN credential। এই version-এ relay WebSocket দিয়েই
  // সব যায় বলে TURN লাগে না; পরে WebRTC এলে এই পথ কাজে লাগবে।
  // TURN key শুধু Worker secret-এ থাকে, client পায় মেয়াদি username/password।
  async turnCredentials(request) {
    if (!(await this.verifyProof(request))) {
      return json({ error: "unauthorized" }, 401);
    }
    if (!this.env.TURN_KEY_ID || !this.env.TURN_KEY_API_TOKEN) {
      return json(
        {
          error: "turn_not_configured",
          iceServers: [{ urls: ["stun:stun.cloudflare.com:3478"] }],
        },
        501
      );
    }
    const res = await fetch(
      `https://rtc.live.cloudflare.com/v1/turn/keys/${this.env.TURN_KEY_ID}/credentials/generate-ice-servers`,
      {
        method: "POST",
        headers: {
          Authorization: `Bearer ${this.env.TURN_KEY_API_TOKEN}`,
          "Content-Type": "application/json",
        },
        body: JSON.stringify({ ttl: TURN_TTL_SECONDS }),
      }
    );
    if (!res.ok) {
      return json({ error: "turn_upstream_failed", status: res.status }, 502);
    }
    const data = await res.json();
    return json({ iceServers: data.iceServers, ttl: TURN_TTL_SECONDS });
  }

  async websocket(request, role) {
    if (request.headers.get("Upgrade") !== "websocket") {
      return json({ error: "expected_websocket" }, 426);
    }
    const verifier = await this.ctx.storage.get("verifier");
    if (!verifier) {
      // PC এখনো register করেনি মানে হয় PC কখনো চালু হয়নি, নয়তো
      // code মেলেনি (ভুল code = অন্য room)। দুটোই phone-কে জানানো হয়।
      return json({ error: "room_not_registered" }, 404);
    }
    const ip = request.headers.get("CF-Connecting-IP") || "unknown";
    if (await this.isAuthBlocked(ip)) {
      return json({ error: "rate_limited" }, 429);
    }

    const pair = new WebSocketPair();
    const client = pair[0];
    const server = pair[1];

    // Hibernation API: socket খোলা থাকলেও object ঘুমিয়ে থাকতে পারে,
    // তাতে Free plan-এর duration সীমা বাঁচে।
    this.ctx.acceptWebSocket(server, [role]);
    const nonce = randomHex(32);
    server.serializeAttachment({
      role,
      authed: false,
      nonce,
      ip,
      connectedAt: Date.now(),
    });
    // Control message-এ "__relay" থাকে, app-এর নিজের message-এ থাকে না।
    // তাই client বুঝতে পারে কোনটা relay-র খবর, কোনটা অপর দিকের frame।
    server.send(
      JSON.stringify({ __relay: "challenge", nonce, role })
    );
    return new Response(null, { status: 101, webSocket: client });
  }

  async webSocketMessage(ws, message) {
    const state = ws.deserializeAttachment() || {};
    const isText = typeof message === "string";
    const size = isText ? message.length : message.byteLength;
    if (size > MAX_FRAME_BYTES) {
      ws.close(4003, "frame_too_large");
      return;
    }

    // Auth না হওয়া পর্যন্ত শুধু auth message-ই মানা হবে, আর সেটা
    // connect করার ৩০ সেকেন্ডের মধ্যে আসতে হবে।
    if (!state.authed) {
      if (Date.now() - (state.connectedAt || 0) > AUTH_TIMEOUT_MS) {
        ws.close(4004, "auth_timeout");
        return;
      }
      let msg = null;
      if (isText) {
        try {
          msg = JSON.parse(message);
        } catch (_) {}
      }
      const ok = msg && msg.type === "auth" &&
        (await this.checkProof(state.role, msg, state.nonce));
      if (!ok) {
        await this.noteAuthFailure(state.ip || "unknown");
        ws.close(4004, "auth_failed");
        return;
      }
      state.authed = true;
      state.nonce = null; // nonce একবারই ব্যবহার হবে
      ws.serializeAttachment(state);
      // এক room-এ একজন PC, একজন phone। পুরনো socket কাটা হয় নতুনটার
      // proof মেলার পরে, আগে নয়: proof ছাড়া কেউ যেন চালু connection
      // ভাঙতে না পারে।
      for (const old of this.ctx.getWebSockets(state.role)) {
        if (old !== ws) this.drop(old, 4002, "replaced");
      }
      await this.clearAuthFailures(state.ip || "unknown");
      ws.send(JSON.stringify({ __relay: "authed", role: state.role }));
      const peerRole = state.role === "pc" ? "phone" : "pc";
      this.dropSilent(peerRole);
      const peerOnline = this.notifyPeer(peerRole, {
        __relay: "peer_online",
        role: state.role,
      });
      ws.send(
        JSON.stringify({ __relay: "peer_status", online: peerOnline })
      );
      // PC জেগে উঠলে জমা থাকা frame গুলো পৌঁছে দেওয়া হয়,
      // মেয়াদ শেষ হয়ে গেলে ফেলে দেওয়া হয়।
      if (state.role === "pc") {
        const queued = (await this.ctx.storage.get("queued")) || [];
        if (queued.length > 0) {
          await this.ctx.storage.delete("queued");
          const now = Date.now();
          for (const item of queued) {
            if (item.expires > now) {
              try {
                ws.send(item.frame);
              } catch (_) {}
            }
          }
        }
      }
      return;
    }

    if (!this.withinMessageLimit(ws)) {
      ws.close(4005, "rate_limited");
      return;
    }

    // Relay-র নিজের keepalive: client {"__relay":"ping"} পাঠালে
    // অপর দিকে না পাঠিয়ে এখান থেকেই জবাব দেওয়া হয়।
    // Client নিজে থেকে "__relay" ওয়ালা অন্য কিছু পাঠালে সেটা ফেলে
    // দেওয়া হয়, যাতে এক দিক অন্য দিককে relay সেজে ঠকাতে না পারে।
    let parsedFrame = null;
    if (isText && message.startsWith('{"__relay"')) {
      // বড় frame হলেও এই পরীক্ষা চলবে: control সেজে পাঠানো frame
      // কখনোই অপর দিকে যাবে না।
      if (size <= MAX_QUEUE_FRAME_BYTES) {
        try {
          parsedFrame = JSON.parse(message);
        } catch (_) {}
        if (parsedFrame && parsedFrame.__relay === "ping") {
          ws.send(JSON.stringify({ __relay: "pong", ts: Date.now() }));
        }
      }
      return;
    }
    if (isText && size <= MAX_QUEUE_FRAME_BYTES) {
      try {
        parsedFrame = JSON.parse(message);
      } catch (_) {}
      if (parsedFrame && typeof parsedFrame === "object" && "__relay" in parsedFrame) {
        if (parsedFrame.__relay === "ping") {
          ws.send(JSON.stringify({ __relay: "pong", ts: Date.now() }));
        }
        return;
      }
      // পুরনো signaling ধরনের message (offer/answer/ice/bye/
      // queued_command) এখন আর আলাদা করে চেনা হয় না — সেগুলোও
      // সাধারণ frame হিসেবেই অপর দিকে যাবে।
    }

    const peerRole = state.role === "pc" ? "phone" : "pc";
    this.dropSilent(peerRole);
    const delivered = this.forwardToPeer(peerRole, message);
    if (delivered) return;

    // অপর দিক offline। Phone থেকে আসা ছোট command/hello জমা রাখা হয়,
    // PC জেগে connect করলেই পেয়ে যাবে। Live screen চালু করা, click,
    // stream জাতীয় পুরনো হয়ে যাওয়া frame জমা রাখা হয় না — অনেক পরে
    // হঠাৎ click হয়ে যাওয়া বিপজ্জনক। PC থেকে phone-এর দিকে frame
    // (screen-এর ছবি) জমা রাখার মানে নেই, ফেলে দেওয়া হয়।
    if (
      state.role === "phone" &&
      isText &&
      size <= MAX_QUEUE_FRAME_BYTES &&
      parsedFrame &&
      (parsedFrame.type === "command" || parsedFrame.type === "hello")
    ) {
      const queued = (await this.ctx.storage.get("queued")) || [];
      const now = Date.now();
      // Phone একই command আবার পাঠালে (একই id) একটাই জমা থাকে।
      const fresh = queued.filter(
        (item) =>
          item.expires > now &&
          !(parsedFrame.id && item.id === parsedFrame.id)
      );
      fresh.push({
        id: parsedFrame.id || null,
        frame: message,
        expires: now + QUEUE_TTL_MS,
      });
      while (fresh.length > MAX_QUEUED) fresh.shift();
      await this.ctx.storage.put("queued", fresh);
      ws.send(
        JSON.stringify({ __relay: "queued", count: fresh.length })
      );
    } else {
      ws.send(JSON.stringify({ __relay: "peer_offline", role: peerRole }));
    }
  }

  async webSocketClose(ws) {
    this.msgWindows.delete(ws);
    const state = ws.deserializeAttachment() || {};
    // নতুন socket এসে এটাকে সরিয়ে দিলে ওই দিক offline হয়নি।
    const stillHere = this.ctx.getWebSockets(state.role).some((other) => {
      const s = other === ws ? {} : other.deserializeAttachment() || {};
      return s.authed && !s.dropped;
    });
    if (state.authed && !state.dropped && !stillHere) {
      this.notifyPeer(state.role === "pc" ? "phone" : "pc", {
        __relay: "peer_offline",
        role: state.role,
      });
    }
  }

  async webSocketError(ws) {
    await this.webSocketClose(ws);
    try {
      ws.close(1011, "error");
    } catch (_) {}
  }

  // Socket বাদ দেওয়া। Close-এর খবর পরে এলেও "offline" আর জানানো হয় না।
  drop(ws, code, reason) {
    const state = ws.deserializeAttachment() || {};
    state.dropped = true;
    ws.serializeAttachment(state);
    try {
      ws.close(code, reason);
    } catch (_) {}
  }

  // অনেকক্ষণ ping না দেওয়া socket-এ পাঠালে command হারিয়ে যায়, তাই আগে
  // বাদ দেওয়া হয়; তখন command জমা থাকে, "পৌঁছেছে" ধরা হয় না।
  dropSilent(role) {
    if (!this.ctx.getWebSocketAutoResponseTimestamp) return;
    for (const ws of this.ctx.getWebSockets(role)) {
      const state = ws.deserializeAttachment() || {};
      if (!state.authed || state.dropped) continue;
      const ping = this.ctx.getWebSocketAutoResponseTimestamp(ws);
      const seen = Math.max(ping ? ping.getTime() : 0, state.connectedAt || 0);
      if (Date.now() - seen > SILENT_SOCKET_MS) this.drop(ws, 4006, "silent");
    }
  }

  // Frame হুবহু অপর দিকে পাঠানো (text হোক বা binary)।
  forwardToPeer(role, message) {
    let delivered = false;
    for (const ws of this.ctx.getWebSockets(role)) {
      const state = ws.deserializeAttachment() || {};
      if (!state.authed || state.dropped) continue;
      try {
        ws.send(message);
        delivered = true;
      } catch (_) {}
    }
    return delivered;
  }

  notifyPeer(role, obj) {
    return this.forwardToPeer(role, JSON.stringify(obj));
  }

  withinMessageLimit(ws) {
    const now = Date.now();
    let window = this.msgWindows.get(ws);
    if (!window || now - window.start >= 60 * 1000) {
      window = { start: now, count: 0 };
      this.msgWindows.set(ws, window);
    }
    window.count += 1;
    return window.count <= MSG_LIMIT_PER_MINUTE;
  }

  // ---- auth fail rate limit (storage-এ, যাতে ঘুম ভাঙলেও হিসাব থাকে) ----

  async authFailRecord(ip) {
    const key = `authfail:${await sha256Hex(ip)}`;
    const record = await this.ctx.storage.get(key);
    return { key, record };
  }

  async isAuthBlocked(ip) {
    const { record } = await this.authFailRecord(ip);
    return !!(record && record.blockedUntil > Date.now());
  }

  async noteAuthFailure(ip) {
    const { key, record } = await this.authFailRecord(ip);
    const now = Date.now();
    const fresh =
      record && now - record.windowStart < AUTH_FAIL_WINDOW_MS
        ? record
        : { count: 0, windowStart: now, blockedUntil: 0 };
    fresh.count += 1;
    if (fresh.count >= AUTH_FAIL_LIMIT) {
      fresh.blockedUntil = now + AUTH_BLOCK_MS;
      fresh.count = 0;
      fresh.windowStart = now;
    }
    await this.ctx.storage.put(key, fresh);
  }

  async clearAuthFailures(ip) {
    const { key } = await this.authFailRecord(ip);
    await this.ctx.storage.delete(key);
  }

  // HTTP request-এর proof যাচাই (header: x-role, x-ts, x-proof)
  // proof = HMAC-SHA256(verifier, role + ":" + ts)
  async verifyProof(request) {
    const role = request.headers.get("x-role");
    const ts = Number(request.headers.get("x-ts"));
    const proof = request.headers.get("x-proof") || "";
    if (role !== "pc" && role !== "phone") return false;
    if (!Number.isFinite(ts) || Math.abs(Date.now() - ts) > AUTH_WINDOW_MS) {
      return false;
    }
    const verifier = await this.ctx.storage.get("verifier");
    if (!verifier) return false;
    const expected = await hmacHex(verifier, `${role}:${ts}`);
    return timingSafeEqual(expected, proof.toLowerCase());
  }

  // WebSocket auth proof যাচাই।
  // proof = HMAC-SHA256(verifier, role + ":" + ts + ":" + nonce)
  // Nonce server প্রতিবার নতুন বানায়, তাই পুরনো proof আবার চালানো যায় না।
  async checkProof(role, msg, nonce) {
    if (role !== "pc" && role !== "phone") return false;
    if (!msg || typeof msg.proof !== "string" || !nonce) return false;
    const ts = Number(msg.ts);
    if (!Number.isFinite(ts) || Math.abs(Date.now() - ts) > AUTH_WINDOW_MS) {
      return false;
    }
    const verifier = await this.ctx.storage.get("verifier");
    if (!verifier) return false;
    const expected = await hmacHex(verifier, `${role}:${ts}:${nonce}`);
    return timingSafeEqual(expected, msg.proof.toLowerCase());
  }
}

async function sha256Hex(text) {
  const digest = await crypto.subtle.digest(
    "SHA-256",
    new TextEncoder().encode(text)
  );
  return bytesToHex(new Uint8Array(digest));
}

async function hmacHex(keyHex, data) {
  const keyBytes = hexToBytes(keyHex);
  const key = await crypto.subtle.importKey(
    "raw",
    keyBytes,
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"]
  );
  const sig = await crypto.subtle.sign(
    "HMAC",
    key,
    new TextEncoder().encode(data)
  );
  return bytesToHex(new Uint8Array(sig));
}

function hexToBytes(hex) {
  const out = new Uint8Array(hex.length / 2);
  for (let i = 0; i < out.length; i++) {
    out[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  }
  return out;
}

function bytesToHex(bytes) {
  return [...bytes].map((b) => b.toString(16).padStart(2, "0")).join("");
}

function randomHex(nBytes) {
  const buf = new Uint8Array(nBytes);
  crypto.getRandomValues(buf);
  return bytesToHex(buf);
}

function timingSafeEqual(a, b) {
  if (a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return diff === 0;
}

async function readJson(request) {
  try {
    return await request.json();
  } catch (_) {
    return null;
  }
}

function json(obj, status = 200) {
  return new Response(JSON.stringify(obj), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}
