// Relay Worker-এর আচরণ পরীক্ষা, আসল Cloudflare ছাড়াই।
// Durable Object-এর জায়গায় ছোট্ট নকল (mock) বসিয়ে PairRoom চালানো হয়।
// চালানো:  node --test relay/test/relay.test.mjs
//
// এটা প্রমাণ করে: auth proof, frame forwarding, জমা command, rate limit,
// control frame ঠেকানো। এটা প্রমাণ করে না: আসল Cloudflare-এ deploy
// চলবে কিনা — সেটা deploy করে আসল phone/PC দিয়ে দেখতে হবে।

import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash, createHmac } from "node:crypto";
import worker, { PairRoom } from "../src/index.js";

const CODE = "test-pairing-code-0123456789abcdef";
const sha256 = (s) => createHash("sha256").update(s).digest("hex");
const roomId = sha256("rpca-relay-room-v1:" + CODE).slice(0, 32);
const verifier = sha256("rpca-relay-verifier-v1:" + CODE);
const proof = (data) =>
  createHmac("sha256", Buffer.from(verifier, "hex")).update(data).digest("hex");

class MockSocket {
  constructor() {
    this.sent = [];
    this.closed = null;
    this.attachment = null;
    this.tags = [];
  }
  send(data) {
    this.sent.push(data);
  }
  close(code, reason) {
    this.closed = { code, reason };
  }
  serializeAttachment(value) {
    this.attachment = value;
  }
  deserializeAttachment() {
    return this.attachment;
  }
  json() {
    return this.sent.map((s) => {
      try {
        return JSON.parse(s);
      } catch {
        return s;
      }
    });
  }
}

function makeRoom() {
  const storage = new Map();
  const sockets = [];
  const ctx = {
    storage: {
      async get(key) {
        return storage.get(key);
      },
      async put(key, value) {
        storage.set(key, value);
      },
      async delete(key) {
        storage.delete(key);
      },
      async deleteAll() {
        storage.clear();
      },
    },
    acceptWebSocket(ws, tags) {
      ws.tags = tags;
      sockets.push(ws);
    },
    getWebSockets(tag) {
      return sockets.filter(
        (ws) => !ws.closed && (!tag || ws.tags.includes(tag))
      );
    },
  };
  return { room: new PairRoom(ctx, {}), storage, sockets, ctx };
}

async function register(room) {
  const ts = Date.now();
  const res = await room.fetch(
    new Request(`https://relay/register?room=${roomId}`, {
      method: "POST",
      body: JSON.stringify({ verifier, ts, proof: proof(`register:${ts}`) }),
    })
  );
  assert.equal(res.status, 200);
}

// WebSocketPair Cloudflare-এর জিনিস; test-এ নকল বসানো হয়।

// 101 status Cloudflare-এর জিনিস (Node-এর Response 101 নেয় না);
// test-এ নকল বসানো হয়।
const RealResponse = globalThis.Response;
globalThis.Response = class extends RealResponse {
  constructor(body, init = {}) {
    if (init.status === 101) {
      super(null, { status: 200 });
      Object.defineProperty(this, "status", { value: 101 });
      this.webSocket = init.webSocket;
    } else {
      super(body, init);
    }
  }
};

function installWebSocketPair() {
  globalThis.WebSocketPair = class {
    constructor() {
      this[0] = new MockSocket();
      this[1] = new MockSocket();
    }
  };
}

async function connect(room, role, ip = "1.2.3.4") {
  installWebSocketPair();
  const res = await room.fetch(
    new Request(`https://relay/${role === "pc" ? "agent" : "phone"}?room=${roomId}`, {
      headers: { Upgrade: "websocket", "CF-Connecting-IP": ip },
    })
  );
  assert.equal(res.status, 101);
  const server = room.ctxSockets.at(-1);
  const challenge = JSON.parse(server.sent[0]);
  assert.equal(challenge.__relay, "challenge");
  return { server, nonce: challenge.nonce };
}

async function auth(room, server, role, nonce) {
  const ts = Date.now();
  await room.webSocketMessage(
    server,
    JSON.stringify({ type: "auth", ts, proof: proof(`${role}:${ts}:${nonce}`) })
  );
  const messages = server.json();
  assert.ok(
    messages.some((m) => m.__relay === "authed"),
    `expected authed, got ${JSON.stringify(messages)}`
  );
}

function roomWithSockets() {
  const made = makeRoom();
  made.room.ctxSockets = made.sockets;
  return made;
}

test("health আর bad room", async () => {
  const env = { PAIR_ROOM: { idFromName: () => ({}), get: () => ({}) } };
  const health = await worker.fetch(new Request("https://relay/health"), env);
  assert.equal(health.status, 200);
  const bad = await worker.fetch(new Request("https://relay/agent?room=x"), env);
  assert.equal(bad.status, 400);
});

test("register ছাড়া connect হয় না, register-এর পর হয়", async () => {
  const { room } = roomWithSockets();
  installWebSocketPair();
  const res = await room.fetch(
    new Request(`https://relay/phone?room=${roomId}`, {
      headers: { Upgrade: "websocket" },
    })
  );
  assert.equal(res.status, 404);
  await register(room);
  await register(room); // একই verifier আবার: ঠিক আছে
});

test("ভুল verifier দিয়ে register আটকায়", async () => {
  const { room } = roomWithSockets();
  await register(room);
  const other = sha256("other");
  const ts = Date.now();
  const badProof = createHmac("sha256", Buffer.from(other, "hex"))
    .update(`register:${ts}`)
    .digest("hex");
  const res = await room.fetch(
    new Request(`https://relay/register?room=${roomId}`, {
      method: "POST",
      body: JSON.stringify({ verifier: other, ts, proof: badProof }),
    })
  );
  assert.equal(res.status, 409);
});

test("phone আর PC frame এপাশ-ওপাশ যায়, বড় frame-ও", async () => {
  const { room } = roomWithSockets();
  await register(room);
  const pc = await connect(room, "pc");
  await auth(room, pc.server, "pc", pc.nonce);
  const phone = await connect(room, "phone");
  await auth(room, phone.server, "phone", phone.nonce);

  // PC phone-এর আসার খবর পেয়েছে
  assert.ok(pc.server.json().some((m) => m.__relay === "peer_online"));

  const command = JSON.stringify({ type: "command", id: "1", text: "chrome খোলো" });
  await room.webSocketMessage(phone.server, command);
  assert.ok(pc.server.sent.includes(command));

  const frame = JSON.stringify({
    type: "frame",
    format: "jpeg",
    data: "A".repeat(300 * 1024),
  });
  await room.webSocketMessage(pc.server, frame);
  assert.ok(phone.server.sent.includes(frame));

  // Binary frame হুবহু যায়
  const binary = new Uint8Array([1, 2, 3]).buffer;
  await room.webSocketMessage(pc.server, binary);
  assert.ok(phone.server.sent.includes(binary));
});

test("ভুল proof হলে connection কেটে যায়", async () => {
  const { room } = roomWithSockets();
  await register(room);
  const phone = await connect(room, "phone");
  const ts = Date.now();
  await room.webSocketMessage(
    phone.server,
    JSON.stringify({ type: "auth", ts, proof: "0".repeat(64) })
  );
  assert.equal(phone.server.closed.code, 4004);
});

test("পুরনো proof আবার চালানো যায় না (nonce বদলে যায়)", async () => {
  const { room } = roomWithSockets();
  await register(room);
  const first = await connect(room, "phone");
  const ts = Date.now();
  const captured = JSON.stringify({
    type: "auth",
    ts,
    proof: proof(`phone:${ts}:${first.nonce}`),
  });
  await room.webSocketMessage(first.server, captured);
  assert.ok(first.server.json().some((m) => m.__relay === "authed"));

  const second = await connect(room, "phone");
  await room.webSocketMessage(second.server, captured);
  assert.equal(second.server.closed.code, 4004);
});

test("PC offline থাকলে command জমা থাকে, PC এলে পৌঁছে যায়", async () => {
  const { room } = roomWithSockets();
  await register(room);
  const phone = await connect(room, "phone");
  await auth(room, phone.server, "phone", phone.nonce);

  const hello = JSON.stringify({ type: "hello", role: "phone" });
  const command = JSON.stringify({ type: "command", id: "9", text: "sleep দাও" });
  const click = JSON.stringify({ type: "action", action: "click", x: 0.5, y: 0.5 });
  await room.webSocketMessage(phone.server, hello);
  await room.webSocketMessage(phone.server, command);
  await room.webSocketMessage(phone.server, click);
  // click জমা থাকে না, peer_offline খবর আসে
  assert.ok(phone.server.json().some((m) => m.__relay === "queued"));
  assert.ok(phone.server.json().some((m) => m.__relay === "peer_offline"));

  const pc = await connect(room, "pc");
  await auth(room, pc.server, "pc", pc.nonce);
  assert.ok(pc.server.sent.includes(hello));
  assert.ok(pc.server.sent.includes(command));
  assert.ok(!pc.server.sent.includes(click));
});

test("client relay সেজে control frame পাঠাতে পারে না", async () => {
  const { room } = roomWithSockets();
  await register(room);
  const pc = await connect(room, "pc");
  await auth(room, pc.server, "pc", pc.nonce);
  const phone = await connect(room, "phone");
  await auth(room, phone.server, "phone", phone.nonce);
  const before = pc.server.sent.length;
  await room.webSocketMessage(
    phone.server,
    JSON.stringify({ __relay: "peer_offline", role: "pc" })
  );
  assert.equal(pc.server.sent.length, before);
  // keepalive ping-এর জবাব relay নিজে দেয়, PC-তে যায় না
  await room.webSocketMessage(phone.server, JSON.stringify({ __relay: "ping" }));
  assert.ok(phone.server.json().some((m) => m.__relay === "pong"));
  assert.equal(pc.server.sent.length, before);
});

test("phone আবার connect করলে PC 'phone চলে গেছে' শোনে না", async () => {
  const { room } = roomWithSockets();
  await register(room);
  const pc = await connect(room, "pc");
  await auth(room, pc.server, "pc", pc.nonce);
  const old = await connect(room, "phone");
  await auth(room, old.server, "phone", old.nonce);

  // Proof ছাড়া নতুন socket চালু phone-কে সরাতে পারে না
  const fresh = await connect(room, "phone");
  assert.equal(old.server.closed, null);
  await auth(room, fresh.server, "phone", fresh.nonce);
  assert.equal(old.server.closed.code, 4002);

  // পুরনো socket-এর close খবর দেরিতে আসে
  await room.webSocketClose(old.server);
  assert.ok(!pc.server.json().some((m) => m.__relay === "peer_offline"));

  // আসল phone গেলে খবর ঠিকই যায়
  fresh.server.closed = { code: 1006 };
  await room.webSocketClose(fresh.server);
  assert.ok(pc.server.json().some((m) => m.__relay === "peer_offline"));
});

test("মৃত PC socket-এ command হারায় না, জমা থাকে", async () => {
  const { room, ctx } = roomWithSockets();
  const lastPing = new Map();
  ctx.getWebSocketAutoResponseTimestamp = (ws) => lastPing.get(ws) || null;
  await register(room);
  const pc = await connect(room, "pc");
  await auth(room, pc.server, "pc", pc.nonce);
  const phone = await connect(room, "phone");
  await auth(room, phone.server, "phone", phone.nonce);

  // PC ঘুমিয়ে গেছে: socket খোলা, কিন্তু ২ মিনিট কোনো ping নেই
  const state = pc.server.deserializeAttachment();
  pc.server.serializeAttachment({ ...state, connectedAt: Date.now() - 600_000 });
  lastPing.set(pc.server, new Date(Date.now() - 120_000));
  const command = JSON.stringify({ type: "command", id: "a1", sealed: "00" });
  await room.webSocketMessage(phone.server, command);
  await room.webSocketMessage(phone.server, command); // phone আবার পাঠাল
  assert.ok(!pc.server.sent.includes(command));
  assert.ok(phone.server.json().some((m) => m.__relay === "queued"));

  const back = await connect(room, "pc");
  await auth(room, back.server, "pc", back.nonce);
  assert.equal(back.server.sent.filter((m) => m === command).length, 1);
});

test("বারবার ভুল auth হলে IP কিছুক্ষণ বন্ধ থাকে", async () => {
  const { room } = roomWithSockets();
  await register(room);
  for (let i = 0; i < 10; i++) {
    const attempt = await connect(room, "phone", "9.9.9.9");
    await room.webSocketMessage(
      attempt.server,
      JSON.stringify({ type: "auth", ts: Date.now(), proof: "0".repeat(64) })
    );
  }
  installWebSocketPair();
  const res = await room.fetch(
    new Request(`https://relay/phone?room=${roomId}`, {
      headers: { Upgrade: "websocket", "CF-Connecting-IP": "9.9.9.9" },
    })
  );
  assert.equal(res.status, 429);
  // অন্য IP আটকায় না
  const ok = await connect(room, "phone", "8.8.8.8");
  await auth(room, ok.server, "phone", ok.nonce);
});
