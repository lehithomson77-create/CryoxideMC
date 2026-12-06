import { test } from "node:test";
import assert from "node:assert/strict";
import { sign, verify, cleanServer } from "../src/worker.js";

test("session tokens check out, and tampered ones don't", async () => {
  const t = await sign("s3cret", { u: "a".repeat(32), n: "Steve", e: Math.floor(Date.now() / 1000) + 60 });
  assert.equal((await verify("s3cret", t)).n, "Steve");
  assert.equal(await verify("other", t), null);
  assert.equal(await verify("s3cret", t.slice(0, -2) + "xx"), null);
  const old = await sign("s3cret", { u: "a".repeat(32), n: "Steve", e: 1 });
  assert.equal(await verify("s3cret", old), null);
});

test("only joinable servers are shared", () => {
  assert.equal(cleanServer("Play.Example.com:25565"), "play.example.com:25565");
  assert.equal(cleanServer("localhost"), null);
  assert.equal(cleanServer("192.168.1.4"), null);
  assert.equal(cleanServer("10.0.0.2:25565"), null);
  assert.equal(cleanServer("evil server"), null);
});
