// SPDX-License-Identifier: GPL-3.0-or-later
import test from "node:test";
import assert from "node:assert/strict";
import { once } from "node:events";
import { createHash } from "node:crypto";
import { accountServer } from "./server.mjs";
import { sunoSessions } from "./suno.mjs";
import { mountSuno } from "../site/mobile/suno.mjs";

const origin = "https://mobile.pressureone.app";
const baseScope = "api:v0 library:read profile:read";
const token = { expires_in: 300, token_type: "Bearer", scope: baseScope, access_token: "fixture-only", refresh_token: "ignored" };
const expires = Date.now() + 600000;

test("authenticated mobile PKCE, read-only MCP, 10-song sanitization, revocation", async t => {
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
    const items = [
      { title: "Example", song_url: "https://suno.com/song/song-1", audio_url: "private",
        metadata: { style: "  Dub  ", duration: 61.5, lyrics: "private" } },
      { title: "Other", song_url: "https://suno.com/song/song-2?token=secret", duration: 999999, metadata: { style: [] } },
      ...Array.from({ length: 9 }, (_, i) => ({
        title: "Track " + (i + 3),
        song_url: "https://suno.com/song/song-" + (i + 3),
        duration_s: 120 + i,
        metadata: { style: "house" },
      })),
    ];
    return new Response("event: message\ndata: " + JSON.stringify({ id: 2, result: { structuredContent: { items } } }) + "\n\n",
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
  assert.equal(metadata.scope, baseScope);
  assert.deepEqual(metadata.grant_types, ["authorization_code"]);
  assert.equal(metadata.token_endpoint_auth_method, "none");
  for (const path of ["/suno.mjs", "/suno-callback.mjs", "/api/auth/callback/suno?code=private"]) {
    const response = await fetch(local + path);
    assert.equal(response.status, 200);
    assert.equal(response.headers.get("cache-control"), "no-store");
    assert.doesNotMatch(await response.text(), /code=private/);
  }
  assert.equal((await post("sunoStart", { apiAccess: true }, "")).status, 401);
  assert.equal((await post("sunoStart", { apiAccess: true }, "one", "other")).status, 401);
  assert.equal((await post("sunoStart", {})).status, 400);
  const url = new URL((await (await post("sunoStart", { apiAccess: true })).json()).url);
  assert.equal(url.searchParams.get("redirect_uri"), metadata.redirect_uris[0]);
  assert.equal(url.searchParams.get("scope"), baseScope);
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
  const { songs } = await (await post("sunoLibrary")).json();
  assert.equal(songs.length, 10);
  assert.deepEqual(songs.slice(0, 2), [
    { title: "Example", style: "Dub", duration: 61.5, url: "https://suno.com/song/song-1" },
    { title: "Other", style: null, duration: null, url: null },
  ]);
  assert.deepEqual(await (await post("sunoDisconnect")).json(), { connected: false, revoked: true });
  assert.equal(revokes, 1);
  assert.equal((await post("sunoLibrary")).status, 400);
});

test("overbroad grant and provider failure leave the session disconnected", async () => {
  for (const response of [
    Response.json({ ...token, scope: "api:v0 library:read profile:read credits:spend" }),
    Response.json({ ...token, scope: "library:read" }),
    Response.json({ ...token, scope: "api:v0 library:read" }),
    Response.json({ ...token, scope: "api:v0 library:read visuals" }),
    new Response(null, { status: 503 }),
  ]) {
    const run = sunoSessions(origin, async () => response);
    const call = fields => run("session", "user", expires, fields);
    const state = new URL((await call({ action: "sunoStart", apiAccess: true })).url).searchParams.get("state");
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
  const state = new URL((await call({ action: "sunoStart", apiAccess: true })).url).searchParams.get("state");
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
      : new Response("sensitive response", { status }));
    const call = fields => run("session", "user", expires, fields);
    const state = new URL((await call({ action: "sunoStart", apiAccess: true })).url).searchParams.get("state");
    await call({ action: "sunoFinish", state, code: "code" });
    assert.deepEqual(await call({ action: "sunoLibrary" }), status === 401
      ? { connected: false, issue: "reconnect", stage: "initialize" }
      : { connected: true, issue: "provider", stage: "initialize", status });
    assert.equal((await call({ action: "sunoStatus" })).connected, status !== 401);
  }
});

test("explicit informed opt-in admits base grant with or without visuals and rejects extras", async () => {
  for (const [apiAccess, granted, accepted] of [
    [true, "profile:read library:read api:v0", true],
    [true, "api:v0 library:read profile:read visuals", true],
    [true, "api:v0 library:read profile:read download", false],
    [true, "api:v0 library:read profile:read visuals download", false],
    [true, "library:read", false],
    [true, "", false],
    [true, 123, false],
    [false, baseScope, false],
    ["true", baseScope, false],
    [undefined, baseScope, false],
  ]) {
    const run = sunoSessions(origin, async () => Response.json({ ...token, scope: granted }));
    const call = fields => run("session", "user", expires, fields);
    const start = await call({ action: "sunoStart", apiAccess });
    if (apiAccess !== true) {
      assert.equal(start.error, "suno");
      continue;
    }
    const url = new URL(start.url);
    assert.equal(url.searchParams.get("scope"), baseScope);
    const result = await call({ action: "sunoFinish", state: url.searchParams.get("state"), code: "fixture" });
    assert.equal(!!result.connected, accepted);
  }
});

function domFixture() {
  const channels = new Map();
  class Element {
    constructor(tag) {
      this.tagName = tag.toUpperCase();
      this.children = [];
      this.dataset = {};
      this.attributes = {};
      this.style = { cssText: "" };
      this.hidden = false;
      this.disabled = false;
      this.checked = false;
      this.parentElement = null;
      this._text = "";
    }
    get textContent() {
      return this._text + this.children.map(c => typeof c === "string" ? c : c.textContent).join("");
    }
    set textContent(v) { this._text = String(v); this.children = []; }
    setAttribute(k, v) { this.attributes[k] = String(v); }
    getAttribute(k) { return this.attributes[k]; }
    append(...items) {
      for (const item of items) {
        if (item && typeof item === "object") item.parentElement = this;
        this.children.push(item);
      }
    }
    replaceChildren(...items) { this.children = []; this.append(...items); }
    focus() { this.focused = true; }
    querySelector(sel) { return this.querySelectorAll(sel)[0] ?? null; }
    querySelectorAll(sel) {
      const out = [];
      const visit = node => {
        for (const child of node.children) {
          if (typeof child !== "object") continue;
          if (child.tagName.toLowerCase() === sel.toLowerCase()) out.push(child);
          visit(child);
        }
      };
      visit(this);
      return out;
    }
  }
  const nav = new Element("button");
  const navLabel = new Element("span");
  navLabel.textContent = "Suno";
  nav.append(navLabel);
  const container = new Element("section");
  container.hidden = true;
  const root = new Element("div");
  container.append(root);
  const observers = [];
  class FakeMutationObserver {
    constructor(cb) { this.cb = cb; observers.push(this); }
    observe() {}
  }
  class FakeBroadcastChannel {
    constructor(name) {
      this.name = name;
      if (!channels.has(name)) channels.set(name, new Set());
      channels.get(name).add(this);
    }
    postMessage(data) {
      for (const peer of channels.get(this.name) || []) {
        if (peer !== this) peer.onmessage?.({ data });
      }
    }
    close() { channels.get(this.name)?.delete(this); }
  }
  const previous = {
    document: globalThis.document,
    BroadcastChannel: globalThis.BroadcastChannel,
    MutationObserver: globalThis.MutationObserver,
  };
  globalThis.document = {
    getElementById: id => id === "library" ? nav : null,
    createElement: tag => new Element(tag),
  };
  globalThis.BroadcastChannel = FakeBroadcastChannel;
  globalThis.MutationObserver = FakeMutationObserver;
  return {
    root, container, nav, observers, FakeBroadcastChannel,
    restore() { Object.assign(globalThis, previous); },
  };
}

test("client requires informed opt-in, auto-loads latest songs on connect and open, and handles reconnect/errors", async t => {
  const dom = domFixture();
  t.after(() => dom.restore());
  const calls = [];
  let connected = false, libraryResult = { songs: [{ title: "First", style: "dub", duration: 90, url: "https://suno.com/song/a" }] };
  const suno = mountSuno(dom.root, async (action, fields) => {
    calls.push([action, fields]);
    if (action === "sunoStatus") return { available: true, connected };
    if (action === "sunoStart") return { url: "https://studio-api-prod.suno.com/authorize?x=1" };
    if (action === "sunoLibrary") return libraryResult;
    if (action === "sunoDisconnect") { connected = false; return { connected: false, revoked: true }; }
    throw Error("unexpected");
  }, () => {});
  await suno.load();
  const text = () => dom.root.textContent;
  assert.match(text(), /api:v0, library:read, and profile:read/);
  assert.match(text(), /visuals/);
  const checkbox = dom.root.querySelector("input");
  assert.equal(checkbox.checked, false);
  const connectBtn = dom.root.querySelectorAll("button").find(b => b.textContent === "Connect Suno");
  connectBtn.onclick();
  assert.equal(calls.some(([a]) => a === "sunoStart"), false);
  assert.match(dom.root.querySelector("p").textContent, /Confirm the Suno access notice/);
  checkbox.checked = true;
  await connectBtn.onclick();
  assert.deepEqual(calls.at(-1), ["sunoStart", { apiAccess: true }]);
  assert.equal(dom.root.dataset.state, "Waiting");

  // Simulate callback tab completing OAuth and broadcasting refresh.
  connected = true;
  const peer = new dom.FakeBroadcastChannel("pressure-suno");
  peer.postMessage("refresh");
  await new Promise(r => setTimeout(r, 10));
  assert.equal(dom.root.dataset.state, "Connected");
  assert.equal(calls.some(([a]) => a === "sunoLibrary"), true);
  assert.equal(dom.root.querySelectorAll("li").length, 1);
  assert.ok(dom.root.querySelectorAll("button").some(b => b.textContent === "Show latest songs"));

  // Manual refresh within 6s cooldown warns without hitting server.
  const libraryCallsBefore = calls.filter(([a]) => a === "sunoLibrary").length;
  dom.root.querySelectorAll("button").find(b => b.textContent === "Show latest songs").onclick();
  assert.equal(calls.filter(([a]) => a === "sunoLibrary").length, libraryCallsBefore);
  assert.match(dom.root.querySelector("p").textContent, /Wait a few seconds/);

  // Reconnect error (401) transitions to Disconnected with clear message.
  suno.reset();
  const dom2 = domFixture();
  t.after(() => dom2.restore());
  libraryResult = { connected: false, issue: "reconnect", stage: "initialize" };
  const suno2 = mountSuno(dom2.root, async action => {
    if (action === "sunoStatus") return { available: true, connected: true };
    if (action === "sunoLibrary") return libraryResult;
    return {};
  }, () => {});
  t.after(() => suno2.reset());
  await suno2.load();
  await new Promise(r => setTimeout(r, 10));
  assert.equal(dom2.root.dataset.state, "Disconnected");
  assert.match(dom2.root.querySelector("p").textContent, /Reconnect to browse songs/);
  assert.equal(dom2.root.querySelectorAll("li").length, 0);

  // Opening connected library when not yet loaded triggers auto-fetch.
  const dom3 = domFixture();
  t.after(() => dom3.restore());
  let autoFetched = 0;
  libraryResult = { connected: true, issue: "provider", status: 503 };
  const suno3 = mountSuno(dom3.root, async action => {
    if (action === "sunoStatus") return { available: true, connected: true };
    if (action === "sunoLibrary") { autoFetched++; return libraryResult; }
    return {};
  }, () => {});
  t.after(() => suno3.reset());
  await suno3.load();
  await new Promise(r => setTimeout(r, 10));
  assert.equal(dom3.root.dataset.state, "Connected");
  assert.match(dom3.root.querySelector("p").textContent, /unavailable \(503\)/);
  assert.equal(autoFetched, 1);
});

test("suno-callback exchanges code and broadcasts refresh, and handles access_denied cleanly", async t => {
  const dom = domFixture();
  t.after(() => dom.restore());
  const statusP = document.createElement("p");
  let afterNode = null;
  statusP.after = node => { afterNode = node; };
  const posted = [];
  let search = "?code=abc&state=xyz";
  const previous = {
    location: globalThis.location,
    history: globalThis.history,
    fetch: globalThis.fetch,
    document: globalThis.document,
  };
  t.after(() => Object.assign(globalThis, previous));
  let replaced = null;
  globalThis.history = { replaceState: (_a, _b, url) => { replaced = url; } };
  globalThis.document = { ...previous.document, querySelector: () => statusP };
  globalThis.fetch = async (_url, init) => {
    const body = JSON.parse(init.body);
    posted.push(body);
    if (body.action === "status") return Response.json({ owner: "owner-1" });
    if (body.action === "sunoFinish") return Response.json({ connected: true });
    return new Response(null, { status: 400 });
  };
  let refreshed = 0;
  const listener = new dom.FakeBroadcastChannel("pressure-suno");
  listener.onmessage = msg => { if (msg.data === "refresh") refreshed++; };

  globalThis.location = { search };
  await import("../site/mobile/suno-callback.mjs?run=1");
  assert.equal(replaced, "/api/auth/callback/suno");
  assert.deepEqual(posted, [
    { action: "status" },
    { action: "sunoFinish", code: "abc", state: "xyz" },
  ]);
  assert.match(statusP.textContent, /Suno connected/);
  assert.equal(afterNode.textContent, "Open Pressure One here");
  assert.equal(refreshed, 1);

  globalThis.location = { search: "?error=access_denied" };
  await import("../site/mobile/suno-callback.mjs?run=2");
  assert.match(statusP.textContent, /not approved/);
});
