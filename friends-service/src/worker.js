// CryoxideMC friends service: who's online, which server they're on, friend
// requests and invites. Players sign in with their Minecraft account: the
// app sends its Minecraft access token once, this checks it with Mojang and
// hands back a session token of its own (signed, good for a day).
//
// Everything lives in one Durable Object ("the hub"): friend lists and
// requests are stored; presence and invites are kept in memory only (they
// don't matter after a restart), so a heartbeat costs no storage writes.

const DAY = 24 * 60 * 60;
const ONLINE_FOR = 150; // seconds since the last heartbeat
const INVITE_FOR = 10 * 60;
const MAX_FRIENDS = 200;

export default {
  async fetch(request, env) {
    try {
      return await route(request, env);
    } catch (e) {
      return json({ error: "Something went wrong on the friends service." }, 500);
    }
  },
};

async function route(request, env) {
  const url = new URL(request.url);
  if (request.method === "GET" && url.pathname === "/") {
    return json({ service: "cryoxidemc-friends", ok: true });
  }
  if (request.method !== "POST") return json({ error: "Not found" }, 404);
  if (!env.SESSION_SECRET) return json({ error: "The service isn't set up yet (SESSION_SECRET is missing)." }, 500);

  const auth = request.headers.get("Authorization") || "";
  const token = auth.startsWith("Bearer ") ? auth.slice(7) : "";
  if (!token) return json({ error: "Sign in first." }, 401);

  if (url.pathname === "/login") {
    // A Minecraft access token: ask Mojang whose it is.
    const r = await fetch("https://api.minecraftservices.com/minecraft/profile", {
      headers: { Authorization: `Bearer ${token}` },
    });
    if (r.status !== 200) return json({ error: "Minecraft didn't recognise that sign-in." }, 401);
    const profile = await r.json();
    if (!/^[0-9a-f]{32}$/.test(profile.id || "")) return json({ error: "No Minecraft profile on that account." }, 403);
    const session = await sign(env.SESSION_SECRET, { u: profile.id, n: profile.name, e: now() + DAY });
    await hub(env).fetch("https://hub/name", post({ uuid: profile.id, name: profile.name }));
    return json({ session, uuid: profile.id, name: profile.name });
  }

  const who = await verify(env.SESSION_SECRET, token);
  if (!who) return json({ error: "Session expired." }, 401);
  const body = await request.text();
  if (body.length > 4096) return json({ error: "Too big." }, 413);
  return hub(env).fetch(`https://hub${url.pathname}`, {
    method: "POST",
    headers: { "x-uuid": who.u, "x-name": who.n, "content-type": "application/json" },
    body: body || "{}",
  });
}

function hub(env) {
  return env.HUB.get(env.HUB.idFromName("hub"));
}

export class Hub {
  constructor(ctx, env) {
    this.ctx = ctx;
    this.env = env;
    this.presence = new Map(); // uuid -> {status, server, at}
    this.invites = new Map(); // uuid -> [{id, from, server, at}]
  }

  async fetch(request) {
    const path = new URL(request.url).pathname;
    const me = request.headers.get("x-uuid");
    const myName = request.headers.get("x-name");
    let body = {};
    try {
      body = await request.json();
    } catch (_) {}

    if (path === "/name") {
      if (/^[0-9a-f]{32}$/.test(body.uuid || "")) await this.ctx.storage.put(`n:${body.uuid}`, String(body.name || "").slice(0, 16));
      return json({ ok: true });
    }
    if (!me) return json({ error: "Sign in first." }, 401);

    switch (path) {
      case "/presence": {
        const status = ["menu", "server", "singleplayer"].includes(body.status) ? body.status : "menu";
        const server = status === "server" && body.share ? cleanServer(body.server) : null;
        this.presence.set(me, { status, server, at: now() });
        return json(await this.state(me));
      }
      case "/state":
        return json(await this.state(me));
      case "/friends/request": {
        const name = String(body.name || "").trim();
        if (!/^[A-Za-z0-9_]{3,16}$/.test(name)) return json({ error: "That isn't a Minecraft name." }, 400);
        const r = await fetch(`https://api.mojang.com/users/profiles/minecraft/${encodeURIComponent(name)}`);
        if (r.status !== 200) return json({ error: `No Minecraft player called ${name}.` }, 404);
        const p = await r.json();
        const them = p.id;
        if (them === me) return json({ error: "That's you!" }, 400);
        await this.ctx.storage.put(`n:${them}`, p.name);
        const mine = await this.list(`f:${me}`);
        if (mine.includes(them)) return json({ ...(await this.state(me)), message: `${p.name} is already your friend.` });
        if (mine.length >= MAX_FRIENDS) return json({ error: "That's a lot of friends! Remove some first." }, 400);
        // They already asked: that's a yes.
        const asked = await this.list(`r:${me}`);
        if (asked.includes(them)) {
          await this.befriend(me, them);
          return json({ ...(await this.state(me)), message: `You and ${p.name} are now friends.` });
        }
        const theirs = await this.list(`r:${them}`);
        if (!theirs.includes(me)) {
          theirs.push(me);
          await this.ctx.storage.put(`r:${them}`, theirs.slice(-50));
        }
        return json({ ...(await this.state(me)), message: `Sent ${p.name} a friend request. They'll see it next time they open CryoxideMC.` });
      }
      case "/friends/accept": {
        const them = body.uuid;
        const asked = await this.list(`r:${me}`);
        if (!asked.includes(them)) return json({ error: "That request isn't there any more." }, 404);
        await this.befriend(me, them);
        return json(await this.state(me));
      }
      case "/friends/decline": {
        const asked = await this.list(`r:${me}`);
        await this.ctx.storage.put(`r:${me}`, asked.filter((u) => u !== body.uuid));
        return json(await this.state(me));
      }
      case "/friends/remove": {
        const them = body.uuid;
        await this.ctx.storage.put(`f:${me}`, (await this.list(`f:${me}`)).filter((u) => u !== them));
        await this.ctx.storage.put(`f:${them}`, (await this.list(`f:${them}`)).filter((u) => u !== me));
        return json(await this.state(me));
      }
      case "/invite": {
        const them = body.uuid;
        const server = cleanServer(body.server);
        if (!server) return json({ error: "Join a server first, then invite friends to it." }, 400);
        if (!(await this.list(`f:${me}`)).includes(them)) return json({ error: "You can only invite friends." }, 403);
        const list = (this.invites.get(them) || []).filter((i) => i.from !== me && now() - i.at < INVITE_FOR);
        list.push({ id: crypto.randomUUID(), from: me, fromName: myName, server, at: now() });
        this.invites.set(them, list.slice(-20));
        return json({ ok: true, message: "Invite sent." });
      }
      case "/invites/clear": {
        const list = this.invites.get(me) || [];
        this.invites.set(me, body.id ? list.filter((i) => i.id !== body.id) : []);
        return json(await this.state(me));
      }
    }
    return json({ error: "Not found" }, 404);
  }

  async list(key) {
    return (await this.ctx.storage.get(key)) || [];
  }

  async befriend(a, b) {
    for (const [x, y] of [[a, b], [b, a]]) {
      const f = await this.list(`f:${x}`);
      if (!f.includes(y)) f.push(y);
      await this.ctx.storage.put(`f:${x}`, f);
      await this.ctx.storage.put(`r:${x}`, (await this.list(`r:${x}`)).filter((u) => u !== y));
    }
  }

  async state(me) {
    const ids = await this.list(`f:${me}`);
    const askers = await this.list(`r:${me}`);
    const names = await this.ctx.storage.get([...ids, ...askers].map((u) => `n:${u}`));
    const name = (u) => names.get(`n:${u}`) || u.slice(0, 8);
    const friends = ids.map((u) => {
      const p = this.presence.get(u);
      const online = !!p && now() - p.at < ONLINE_FOR;
      return {
        uuid: u,
        name: name(u),
        online,
        status: online ? p.status : "offline",
        server: online ? p.server : null,
      };
    });
    friends.sort((x, y) => Number(y.online) - Number(x.online) || x.name.localeCompare(y.name));
    const invites = (this.invites.get(me) || [])
      .filter((i) => now() - i.at < INVITE_FOR)
      .map((i) => ({ id: i.id, from: i.from, name: i.fromName, server: i.server }));
    return { friends, requests: askers.map((u) => ({ uuid: u, name: name(u) })), invites };
  }
}

// "host" or "host:port" for a server people can join; nothing local.
function cleanServer(s) {
  s = String(s || "").trim().toLowerCase();
  if (!/^[a-z0-9.-]{1,253}(:[0-9]{1,5})?$/.test(s)) return null;
  const host = s.split(":")[0];
  if (host === "localhost" || /^(127|10|192\.168|169\.254)\./.test(host) || /^172\.(1[6-9]|2[0-9]|3[01])\./.test(host)) return null;
  return s;
}

function now() {
  return Math.floor(Date.now() / 1000);
}

function post(body) {
  return { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) };
}

function json(value, status = 200) {
  return new Response(JSON.stringify(value), { status, headers: { "content-type": "application/json" } });
}

function b64url(bytes) {
  let s = btoa(String.fromCharCode(...new Uint8Array(bytes)));
  return s.replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

function unb64url(s) {
  s = s.replace(/-/g, "+").replace(/_/g, "/");
  return Uint8Array.from(atob(s), (c) => c.charCodeAt(0));
}

async function key(secret) {
  return crypto.subtle.importKey("raw", new TextEncoder().encode(secret), { name: "HMAC", hash: "SHA-256" }, false, ["sign", "verify"]);
}

export async function sign(secret, claims) {
  const payload = b64url(new TextEncoder().encode(JSON.stringify(claims)));
  const sig = await crypto.subtle.sign("HMAC", await key(secret), new TextEncoder().encode(payload));
  return `${payload}.${b64url(sig)}`;
}

export async function verify(secret, token) {
  const [payload, sig] = token.split(".");
  if (!payload || !sig) return null;
  let ok = false;
  try {
    ok = await crypto.subtle.verify("HMAC", await key(secret), unb64url(sig), new TextEncoder().encode(payload));
  } catch (_) {
    return null;
  }
  if (!ok) return null;
  const claims = JSON.parse(new TextDecoder().decode(unb64url(payload)));
  return claims.e > now() ? claims : null;
}

export { cleanServer };
