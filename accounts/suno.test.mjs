// SPDX-License-Identifier: GPL-3.0-or-later
import test from "node:test";
import assert from "node:assert/strict";
import { once } from "node:events";
import { createHash } from "node:crypto";
import { accountServer } from "./server.mjs";
import { sunoSessions } from "./suno.mjs";

const origin = "https://mobile.pressureone.app";
const token = { expires_in: 300, token_type: "Bearer", scope: "library:read", access_token: "fixture-only" };
const expires = Date.now() + 600000;
test("authenticated mobile PKCE, read-only MCP, sanitization, revocation", async t => {
  let exchanges = 0, revokes = 0, challenge;
  const suno = sunoSessions(origin, async (url, init) => {
    assert.equal(init.redirect, "error");
    if (url.endsWith("/token/")) {
      exchanges++;
      assert.equal(init.body.get("code"), "test-code");
      assert.equal(init.body.get("client_id"), origin + "/suno-client.json");
      assert.equal(createHash("sha256").update(init.body.get("code_verifier")).digest("base64url"), challenge);
      return Response.json(token);
    }
    if (url.endsWith("/revoke_token/")) {
      revokes++;
      assert.equal(init.body.get("token"), token.access_token);
      return new Response();
    }
    assert.equal(url, "https://api.suno.com/mcp");
    assert.equal(init.headers.authorization, "Bearer fixture-only");
    const rpc = JSON.parse(init.body);
    if (rpc.method === "initialize") return Response.json({ id: 1, result: { protocolVersion: "2025-06-18" } },
      { headers: { "mcp-session-id": "fixture-id" } });
    assert.equal(init.headers["mcp-session-id"], "fixture-id");
    if (rpc.method === "notifications/initialized") return new Response(null, { status: 202 });
    assert.equal(rpc.method, "tools/call");
    assert.deepEqual(rpc.params, { name: "library-list", arguments: { limit: 10 } });
    const result = { structuredContent: { items: [
      { title: "Example", song_url: "https://suno.com/song/song-1", audio_url: "private",
        metadata: { style: "  Dub  ", duration: 61.5, lyrics: "private" } },
      { title: "Other", song_url: "https://suno.com/song/song-2?token=secret", duration: 999999, metadata: { style: [] } },
    ] } };
    return new Response("event: message\ndata: " + JSON.stringify({ id: 2, result }) + "\n\n",
      { headers: { "content-type": "text/event-stream" } });
  });
  const handle = async ({ token }) => token ? { owner: "owner", expires } : {};
  const server = accountServer(handle, {}, origin, suno);
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  t.after(() => server.close());
  const local = "http://127.0.0.1:" + server.address().port;
  const post = (action, fields = {}, session = "one", owner = "owner") => fetch(local + "/v1/mobile", {
    method: "POST", headers: { origin, "content-type": "application/json", "cf-connecting-ip": "192.0.2.1",
      "x-pressure-owner": owner, cookie: "__Host-pressure-mobile=" + session },
    body: JSON.stringify({ action, ...fields }),
  });
  const metadata = await (await fetch(local + "/suno-client.json")).json();
  assert.equal(metadata.scope, "api:v0 library:read");
  assert.equal(metadata.token_endpoint_auth_method, "none");
  for (const path of ["/suno.mjs", "/suno-callback.mjs", "/api/auth/callback/suno?code=private"]) {
    const response = await fetch(local + path);
    assert.equal(response.status, 200);
    assert.equal(response.headers.get("cache-control"), "no-store");
    assert.doesNotMatch(await response.text(), /code=private/);
  }
  assert.equal((await post("sunoStart", {}, "")).status, 401);
  assert.equal((await post("sunoStart", {}, "one", "other")).status, 401);
  const url = new URL((await (await post("sunoStart")).json()).url);
  assert.equal(url.searchParams.get("redirect_uri"), metadata.redirect_uris[0]);
  assert.equal(url.searchParams.get("scope"), "library:read");
  assert.equal(url.searchParams.get("code_challenge_method"), "S256");
  challenge = url.searchParams.get("code_challenge");
  const fields = { code: "test-code", state: url.searchParams.get("state") };
  assert.equal((await post("sunoFinish", fields, "two")).status, 400);
  assert.equal((await post("sunoFinish", { ...fields, state: "wrong" })).status, 400);
  assert.deepEqual(await (await post("sunoFinish", fields)).json(), { connected: true });
  assert.equal((await post("sunoFinish", fields)).status, 400);
  assert.equal(exchanges, 1);
  assert.equal((await post("sunoGenerate", { accept_cost: true, credits: 1 })).status, 400);
  assert.equal((await post("sunoLibrary", {}, "two")).status, 400);
  assert.deepEqual(await (await post("sunoLibrary")).json(), { songs: [
    { title: "Example", style: "Dub", duration: 61.5, url: "https://suno.com/song/song-1" }, { title: "Other", style: null, duration: null, url: null },
  ] });
  assert.deepEqual(await (await post("sunoDisconnect")).json(), { connected: false, revoked: true });
  assert.equal(revokes, 1);
  assert.equal((await post("sunoLibrary")).status, 400);
});

test("overbroad grant and provider failure leave the session disconnected", async () => {
  for (const response of [Response.json({ ...token, scope: "library:read credits:spend" }), new Response(null, { status: 503 })]) {
    const run = sunoSessions(origin, async () => response);
    const call = fields => run("session", "user", expires, fields);
    const state = new URL((await call({ action: "sunoStart" })).url).searchParams.get("state");
    assert.equal((await call({ action: "sunoFinish", state, code: "code" })).error, "suno");
    assert.equal((await call({ action: "sunoStatus" })).connected, false);
  }
});

test("logout discards a late library response even when revocation fails", async () => {
  const started = Promise.withResolvers(), resume = Promise.withResolvers();
  const run = sunoSessions(origin, async (url, init) => {
    if (url.endsWith("/token/")) return Response.json(token);
    if (url.endsWith("/revoke_token/")) throw Error();
    const rpc = JSON.parse(init.body);
    if (rpc.id === 1) return Response.json({ id: 1, result: { protocolVersion: "2025-06-18" } });
    if (!rpc.id) return new Response();
    started.resolve();
    await resume.promise;
    return Response.json({ id: 2, result: { structuredContent: { items: [{ title: "Private" }] } } });
  });
  const call = fields => run("session", "user", expires, fields);
  const state = new URL((await call({ action: "sunoStart" })).url).searchParams.get("state");
  assert.equal((await call({ action: "sunoFinish", state, code: "code" })).connected, true);
  const read = call({ action: "sunoLibrary" });
  await started.promise;
  assert.equal((await call({ action: "logout" })).revoked, false);
  resume.resolve();
  assert.deepEqual(await read, { error: "suno" });
});

test("library distinguishes rejected grants from transient failures without disclosing bodies", async () => {
  for (const status of [401, 503]) {
    const run = sunoSessions(origin, async url => url.endsWith("/token/") ? Response.json(token)
      : new Response("sensitive response", {status}));
    const call = fields => run("session", "user", expires, fields);
    const state = new URL((await call({action:"sunoStart"})).url).searchParams.get("state");
    await call({action:"sunoFinish", state, code:"code"});
    assert.deepEqual(await call({action:"sunoLibrary"}), status === 401
      ? {connected:false, issue:"reconnect", stage:"initialize"}
      : {connected:true, issue:"provider", stage:"initialize", status});
    assert.equal((await call({action:"sunoStatus"})).connected, status !== 401);
  }
});

test("API access requires explicit opt-in and never admits extra scopes", async () => {
  for (const [apiAccess, granted, accepted] of [
    [true, "library:read api:v0", true], [true, "api:v0 library:read download", false],
    [false, "api:v0 library:read", false], ["true", "api:v0 library:read", false],
  ]) {
    const run = sunoSessions(origin, async () => Response.json({...token,scope:granted}));
    const call = fields => run("session","user",expires,fields);
    const url = new URL((await call({action:"sunoStart",apiAccess})).url);
    assert.equal(url.searchParams.get("scope"), apiAccess === true ? "api:v0 library:read" : "library:read");
    const result = await call({action:"sunoFinish",state:url.searchParams.get("state"),code:"fixture"});
    assert.equal(!!result.connected,accepted);
  }
});
