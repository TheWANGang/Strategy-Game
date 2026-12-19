// Signaling server (docs/net/connect.md) as a Cloudflare Worker with one Durable Object.
//
// Same duties as apps/signaling: the first message must be Advertise; ListPeers gets the
// live room members; Dial, AcceptDial, RejectDial, IceCandidate, Finish and HandshakeError
// are forwarded to Envelope.to in the same room; anything else is dropped. Nothing about a
// handshake is stored.
//
// Sockets use the hibernation API: each socket's room, peer id and last advertisement live
// in its attachment, so the object can sleep between messages and stay within the free plan.

const PROTOCOL_VERSION = 1;
const MAX_PEERS = 8;
const PEER_TTL_MS = 60_000;
const MAX_FRAME_BYTES = 65_536;

// Envelope body field numbers (transport.proto).
const ADVERTISE = 10, ADVERTISE_OK = 11, ADVERTISE_REJECT = 12, LIST_PEERS = 13, PEER_LIST = 14;
const FORWARDED = new Set([15, 16, 17, 18, 19, 43]); // Dial … Finish, HandshakeError
const REJECT_DUPLICATE_PEER = 2, REJECT_ROOM_FULL = 1, REJECT_BAD_KEY = 3;

// ---- a minimal protobuf reader/writer for the few messages the server reads ----

function readVarint(buf, pos) {
  let v = 0n, shift = 0n;
  for (;;) {
    if (pos >= buf.length) throw new Error("truncated varint");
    const b = buf[pos++];
    v |= BigInt(b & 0x7f) << shift;
    if (!(b & 0x80)) return [v, pos];
    shift += 7n;
    if (shift > 63n) throw new Error("varint too long");
  }
}

// Fields of one message: [{ field, wire, value }], value is a BigInt or a Uint8Array.
function fields(buf) {
  const out = [];
  let pos = 0;
  while (pos < buf.length) {
    let key;
    [key, pos] = readVarint(buf, pos);
    const field = Number(key >> 3n), wire = Number(key & 7n);
    if (wire === 0) {
      let v;
      [v, pos] = readVarint(buf, pos);
      out.push({ field, wire, value: v });
    } else if (wire === 2) {
      let len;
      [len, pos] = readVarint(buf, pos);
      const end = pos + Number(len);
      if (end > buf.length) throw new Error("truncated field");
      out.push({ field, wire, value: buf.subarray(pos, end) });
      pos = end;
    } else if (wire === 1) {
      pos += 8;
      if (pos > buf.length) throw new Error("truncated field");
    } else if (wire === 5) {
      pos += 4;
      if (pos > buf.length) throw new Error("truncated field");
    } else {
      throw new Error("bad wire type");
    }
  }
  return out;
}

function writeVarint(out, v) {
  v = BigInt(v);
  while (v >= 0x80n) {
    out.push(Number(v & 0x7fn) | 0x80);
    v >>= 7n;
  }
  out.push(Number(v));
}

function writeBytes(out, field, bytes) {
  writeVarint(out, (field << 3) | 2);
  writeVarint(out, bytes.length);
  for (const b of bytes) out.push(b);
}

function writeUint(out, field, v) {
  writeVarint(out, field << 3);
  writeVarint(out, v);
}

const utf8 = new TextEncoder(), fromUtf8 = new TextDecoder();

function decodeEnvelope(buf) {
  const env = { version: 0, from: new Uint8Array(), to: new Uint8Array(), body: null, bodyField: 0 };
  for (const f of fields(buf)) {
    if (f.field === 1 && f.wire === 0) env.version = Number(f.value);
    else if (f.field === 2 && f.wire === 2) env.from = f.value;
    else if (f.field === 3 && f.wire === 2) env.to = f.value;
    else if (f.field >= 10 && f.wire === 2) { env.bodyField = f.field; env.body = f.value; }
  }
  return env;
}

// A server-originated envelope: empty `from`, the given `to` and body.
function encodeEnvelope(to, msgId, bodyField, body) {
  const out = [];
  writeUint(out, 1, PROTOCOL_VERSION);
  writeBytes(out, 3, to);
  writeUint(out, 4, msgId);
  writeBytes(out, bodyField, body);
  return new Uint8Array(out);
}

const hex = (b) => Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");
const sameBytes = (a, b) => a.length === b.length && a.every((x, i) => x === b[i]);

// ---- the room server ----

export class Rooms {
  constructor(ctx) {
    this.ctx = ctx;
  }

  async fetch(request) {
    if (request.headers.get("Upgrade") !== "websocket") {
      return new Response("signaling: connect with a WebSocket\n", { status: 426 });
    }
    const [client, server] = Object.values(new WebSocketPair());
    this.ctx.acceptWebSocket(server);
    server.serializeAttachment({ room: null, peer: null, seen: 0, msgId: 1 });
    return new Response(null, { status: 101, webSocket: client });
  }

  // Live sockets advertised in `room`, other than `except`.
  members(room, except) {
    const now = Date.now();
    return this.ctx.getWebSockets().filter((ws) => {
      if (ws === except) return false;
      const a = ws.deserializeAttachment();
      return a && a.room === room && now - a.seen < PEER_TTL_MS;
    });
  }

  send(ws, bodyField, body) {
    const a = ws.deserializeAttachment();
    const to = a.peer ? Uint8Array.from(a.peer.match(/../g).map((h) => parseInt(h, 16))) : new Uint8Array();
    ws.send(encodeEnvelope(to, a.msgId, bodyField, body));
    a.msgId += 1;
    ws.serializeAttachment(a);
  }

  reject(ws, peer, reason) {
    const a = ws.deserializeAttachment();
    a.peer = hex(peer);
    ws.serializeAttachment(a);
    const out = [];
    writeUint(out, 1, reason);
    this.send(ws, ADVERTISE_REJECT, new Uint8Array(out));
    ws.close(1008, "advertise rejected");
  }

  async webSocketMessage(ws, message) {
    if (typeof message === "string" || message.byteLength > MAX_FRAME_BYTES) {
      ws.close(1003, "binary envelopes only");
      return;
    }
    let env;
    try {
      env = decodeEnvelope(new Uint8Array(message));
    } catch {
      ws.close(1007, "bad envelope");
      return;
    }
    if (env.version !== PROTOCOL_VERSION || !env.body) {
      ws.close(1007, "bad envelope");
      return;
    }
    const a = ws.deserializeAttachment();
    const live = a.room !== null && Date.now() - a.seen < PEER_TTL_MS;

    if (env.bodyField === ADVERTISE) {
      let room = "", peer = new Uint8Array(), key = new Uint8Array();
      for (const f of fields(env.body)) {
        if (f.field === 1 && f.wire === 2) room = fromUtf8.decode(f.value);
        else if (f.field === 2 && f.wire === 2) peer = f.value;
        else if (f.field === 3 && f.wire === 2) key = f.value;
      }
      if (live) {
        // A refresh from an admitted socket.
        if (room === a.room && hex(peer) === a.peer) {
          a.seen = Date.now();
          ws.serializeAttachment(a);
        }
        return;
      }
      if (peer.length !== 32 || !sameBytes(peer, key) || !sameBytes(env.from, peer)) {
        return this.reject(ws, peer, REJECT_BAD_KEY);
      }
      const others = this.members(room, ws);
      if (others.some((o) => o.deserializeAttachment().peer === hex(peer))) {
        return this.reject(ws, peer, REJECT_DUPLICATE_PEER);
      }
      if (others.length >= MAX_PEERS) {
        return this.reject(ws, peer, REJECT_ROOM_FULL);
      }
      Object.assign(a, { room, peer: hex(peer), seen: Date.now() });
      ws.serializeAttachment(a);
      const out = [];
      writeBytes(out, 1, utf8.encode(room));
      this.send(ws, ADVERTISE_OK, new Uint8Array(out));
      return;
    }

    if (!live) {
      // Not admitted (or expired): only Advertise is accepted.
      if (a.room === null) ws.close(1008, "advertise first");
      return;
    }
    if (hex(env.from) !== a.peer) return;

    if (env.bodyField === LIST_PEERS) {
      const out = [];
      for (const o of this.members(a.room, ws)) {
        const id = Uint8Array.from(o.deserializeAttachment().peer.match(/../g).map((h) => parseInt(h, 16)));
        const info = [];
        writeBytes(info, 1, id);
        writeBytes(info, 2, id);
        writeBytes(out, 1, info);
      }
      this.send(ws, PEER_LIST, new Uint8Array(out));
      return;
    }
    if (FORWARDED.has(env.bodyField)) {
      const to = hex(env.to);
      const dest = this.members(a.room, ws).find((o) => o.deserializeAttachment().peer === to);
      if (dest) dest.send(message);
    }
    // Anything else from a client is dropped.
  }

  async webSocketClose(ws) {
    try {
      ws.close();
    } catch {}
  }

  async webSocketError(ws) {
    try {
      ws.close();
    } catch {}
  }
}

export default {
  async fetch(request, env) {
    // One object holds every room: tables are small and few.
    const stub = env.ROOMS.get(env.ROOMS.idFromName("all"));
    return stub.fetch(request);
  },
};
