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
  // A newly opened callback tab can ask for the same library during cooldown.
  assert.deepEqual(await (await post("sunoLibrary")).json(),{songs});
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
  const second = call({ action: "sunoLibrary" });
  await started.promise;
  assert.equal((await call({ action: "logout" })).revoked, false);
  resume.resolve();
  assert.deepEqual(await read, { error: "suno" });
  assert.deepEqual(await second, { error: "suno" });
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
    prepend(item) { this.children=this.children.filter(c=>c!==item); this.children.unshift(item); item.parentElement=this; }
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

test("client offers one connect action with optional grants off, auto-loads latest songs on connect and open, and handles reconnect/errors", async t => {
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
  assert.deepEqual(dom.root.querySelectorAll("input").map(i => i.checked), [false]);
  assert.deepEqual(dom.root.querySelectorAll("button").map(b => b.textContent), ["Connect Suno"]);
  const connectBtn = dom.root.querySelector("button");
  const starting = connectBtn.onclick();
  connectBtn.onclick();
  await starting;
  assert.deepEqual(calls.filter(([a]) => a === "sunoStart"), [["sunoStart", { apiAccess: true }]]);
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

test("Suno reserves its popup in the click, keeps the fallback and recovers after a failed focus check", async t => {
  const dom = domFixture(), saved = globalThis.open;
  const start = Promise.withResolvers();
  let connected = false, fail = false, reads = 0, destination, marker;
  const popup = {
    opener: {}, document: {body:{}}, sessionStorage:{setItem:(k,v)=>{marker=[k,v];}},
    location:{replace:url=>{destination=url;}},
  };
  globalThis.open = () => popup;
  const suno = mountSuno(dom.root,async action=>{
    if (action === "sunoStart") return start.promise;
    if (action === "sunoStatus") {
      if (fail) throw Error();
      return {available:true, connected};
    }
    if (action === "sunoLibrary") {
      reads++;
      return {connected:true,songs:[{title:"Fixture song"}]};
    }
    throw Error(action);
  });
  t.after(()=>{suno.reset();dom.restore();if(saved)globalThis.open=saved;else delete globalThis.open;});
  await suno.load();
  const button = text=>dom.root.querySelectorAll("button").find(b=>b.textContent===text);
  const waiting=button("Connect Suno").onclick();
  assert.equal(popup.opener,null);
  assert.deepEqual(marker,["pressure-suno-popup","1"]);
  assert.equal(dom.root.dataset.state,"Connecting");
  assert.match(dom.root.textContent,/Opening Suno/);
  const url="https://studio-api-prod.suno.com/api/v2/external/oauth/authorize/?state=fixture";
  start.resolve({url});
  await waiting;
  assert.equal(destination,url);
  await button("Check connection").onclick();
  assert.equal(dom.root.querySelector("a").href,url);
  connected=true;
  await suno.refresh();
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(dom.root.querySelectorAll("li").length,1);
  fail=true;
  await suno.refresh();
  assert.equal(dom.root.querySelectorAll("li").length,1);
  fail=false;
  await suno.refresh();
  assert.equal(reads,1);
  assert.equal(dom.root.dataset.state,"Connected");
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

  t.mock.timers.enable({apis:["setTimeout"]});
  let returned;
  globalThis.location = { search, replace:url=>{returned=url;} };
  await import("../site/mobile/suno-callback.mjs?run=1");
  assert.equal(replaced, "/api/auth/callback/suno");
  assert.deepEqual(posted, [
    { action: "status" },
    { action: "sunoFinish", code: "abc", state: "xyz" },
  ]);
  assert.match(statusP.textContent, /Suno connected/);
  assert.equal(afterNode.textContent, "Open Pressure One here");
  assert.equal(refreshed, 1);
  t.mock.timers.tick(750);
  assert.equal(returned, "/#suno");

  globalThis.location = { search: "?error=access_denied" };
  await import("../site/mobile/suno-callback.mjs?run=2");
  assert.match(statusP.textContent, /not approved/);
});

import { mountSunoActions } from "../site/mobile/suno-actions.mjs";
import { clientMetadata } from "./suno.mjs";

const songId = "11111111-2222-3333-4444-555555555555";
const groupId = "99999999-2222-3333-4444-555555555555";
const creditScope = "api:v0 credits:spend library:read profile:read";

async function syntheticActions(options = {}) {
  const calls = [];
  const scope = options.download ? (options.readOnly ? "api:v0 download library:read profile:read" :
    "api:v0 credits:spend download library:read profile:read") : options.readOnly ? baseScope : creditScope;
  const schema = (name, ...keys) => ({ name, inputSchema: { type: "object",
    properties: Object.fromEntries(keys.map(key => [key, key === "mode" ? { enum:["two","twelve"] } : {type:"string"}])) } });
  const run = sunoSessions(origin, async (url, init) => {
    if (url.endsWith("/token/")) {
      assert.equal(init.body.get("client_id"),origin + (options.download ? (options.readOnly?"/suno-import-client.json":"/suno-studio-client.json") : options.readOnly ? "/suno-client.json" : "/suno-actions-client.json"));
      return Response.json({ ...token, scope: options.scope ?? scope });
    }
    if (url === "https://cdn1.suno.ai/fixture.mp3") {
      assert.equal(init.redirect,"error");
      assert.equal(init.headers,undefined);
      const frame = Buffer.alloc(417);
      frame.set([255,251,144,0]);
      return new Response(Buffer.concat([frame,frame]),{headers:{"content-length":"834"}});
    }
    const {method, id, params} = JSON.parse(init.body);
    const reply = result => Response.json({id,result});
    if (method === "initialize") return reply({protocolVersion:"2025-06-18"});
    if (method === "notifications/initialized") return new Response();
    if (method === "tools/list") return reply({tools:[
      schema("audio-download","id","format"), schema("account-usage"), schema("audio-costs"), schema("audio-retrieve","id"),
      schema("audio-stems-retrieve","id","group_id"), schema("audio-stems-create","id","mode","idempotency_key"),
      schema("audio-create","description",options.noKey ? "unused" : "idempotency_key",
        "lyrics","style","title","negative_style","controls","instrumental","voice_id",...(options.noModel ? [] : ["model"])),
      schema("sounds-create","description","key","loop","tempo","title","idempotency_key"),
      schema("speech-create","script","style","prompt","duration","backing_music","title","voice_id","idempotency_key"),
      schema("voices-list","collection","limit"),
    ]});
    calls.push(params);
    const success = structuredContent => reply({ structuredContent });
    switch (params.name) {
      case "audio-download": return success(options.downloadResult ?? {status:"ok",format:"mp3",url:"https://cdn1.suno.ai/fixture.mp3"});
      case "library-list": return success({items:[{id:songId, title:"Fixture"}]});
      case "audio-retrieve": return success({id:songId, title:"Fixture", status:"complete",
        duration_s:98, stem_group_ids:[groupId], audio_url:"private", metadata:{ model:options.noReport ? undefined : "M",lyrics:"private" }});
      case "audio-stems-retrieve": return success({status:"complete", stems:[
        {take:1,stem_type:"drums",audio_id:songId,song_url:"https://other.invalid/private"}]});
      case "voices-list": return success({voices:[{name:"Mine",id:"owned-voice",status:"ready"},
        {name:"Pending",id:"pending-voice",status:"processing"}]});
      case "account-usage": return success({features:options.features??["generate.simple","generate.stems"],
        ...(options.models ? {allowed_models:options.models} : {}), suno_account:{credits_remaining:options.balance ?? 50}});
      case "audio-costs": return success({sound:{default_cost:options.soundCost??3,model_specific_costs:options.priceOverrides??[]},
        two_stem_split:{default_cost:options.cost ?? 10,model_specific_costs:[]}});
      case "sounds-create": return success({clip_ids:[songId,groupId]});
      case "speech-create": return success({clip_id:songId});
      case "audio-create":
      case "audio-stems-create":
        if (options.lost) throw Error("private error");
        return success(params.name === "audio-create" ? {audio_ids:[songId]} : {group_id:groupId});
      default: throw Error("unexpected tool");
    }
  });
  const call = (action, fields={}, active=true) =>
    run("session","owner",expires,{action,...fields},async()=>active);
  const start = await call("sunoStart",{apiAccess:true,creditAccess:!options.readOnly,downloadAccess:!!options.download});
  const params = new URL(start.url).searchParams;
  assert.equal(params.get("scope"),scope);
  const result = await call("sunoFinish",{code:"fixture",state:params.get("state")});
  return { run, call, result, calls, writes:()=>calls.filter(c=>c.name.endsWith("create")) };
}

test("credit actions isolate grants and inspect existing groups without a paid call", async () => {
  assert.equal(clientMetadata(origin,true).scope,creditScope);
  for (const scope of [baseScope, creditScope+" download", creditScope+" offline_access"]) {
    assert.equal((await syntheticActions({scope})).result.error,"suno");
  }
  const {call,writes} = await syntheticActions({readOnly:true});
  assert.equal((await call("sunoReview",{description:"fixture"})).error,"suno");
  assert.equal((await call("sunoCapabilities")).generate,false);
  assert.equal((await call("sunoInfo",{id:songId})).issue,"unavailable");
  await call("sunoLibrary");
  const info = await call("sunoInfo",{id:songId});
  assert.deepEqual(info.groups,[groupId]);
  assert.equal(info.model,"M");
  const stems = await call("sunoStems",{id:songId,group:groupId});
  assert.equal(stems.stems[0].part,"drums");
  assert.doesNotMatch(JSON.stringify([info,stems]), /private/);
  assert.equal((await call("sunoStems",{id:songId,group:songId})).error,"suno");
  assert.equal(writes().length,0);
});

test("credit actions bind a single split to session, account, reviewed price and idempotency key", async () => {
  const options={};
  const {call,writes} = await syntheticActions(options);
  await call("sunoLibrary");
  const review = () => call("sunoReview",{id:songId,mode:"two"});
  const approve = ticket => ({ticket,approveCredits:true,rights:true});
  const quote = await review();
  assert.equal(quote.cost,10);
  assert.equal((await call("sunoCommit",{ticket:quote.ticket})).error,"suno");
  options.cost=20;
  assert.equal((await call("sunoCommit",approve(quote.ticket))).issue,"changed");
  assert.equal((await call("sunoCommit",approve((await review()).ticket),false)).issue,"changed");
  assert.equal(writes().length,0);
  const approved=approve((await review()).ticket);
  const submit=()=>call("sunoCommit",{...approved,mode:"twelve",id:groupId});
  const results=await Promise.all([submit(),submit()]);
  assert.equal(results[0].group,groupId);
  assert.deepEqual(await submit(),results[0]);
  assert.equal(writes().length,1);
  const args=writes()[0].arguments;
  assert.equal(args.mode,"two");
  assert.equal(args.id,songId);
  assert.match(args.idempotency_key,/^[a-f0-9-]{36}$/);
});

test("credit actions reject stale permissions, unquoted creation without acceptance and ambiguous retries", async () => {
  const options={noKey:true};
  const {call,writes}=await syntheticActions(options);
  assert.equal((await call("sunoCapabilities")).generate,false);
  options.noKey=false;
  const draft = {description:"Synthetic fixture",download:true,lyrics:"never send"};
  const quote=await call("sunoReview",draft);
  assert.equal(quote.cost,null);
  const approval={ticket:quote.ticket,rights:true,approveCredits:true};
  assert.equal((await call("sunoCommit",approval)).error,"suno");
  options.lost=true;
  approval.acceptUnquoted=true;
  assert.deepEqual(await call("sunoCommit",approval),{issue:"uncertain"});
  assert.deepEqual(await call("sunoCommit",approval),{issue:"uncertain"});
  assert.equal(writes().length,1);
  assert.deepEqual(Object.keys(writes()[0].arguments).sort(),["description","idempotency_key"]);
  options.balance=0;
  assert.equal((await call("sunoCapabilities")).generate,false);
});

test("credit actions UI requires distinct opt-in and both review checks", async t => {
  const dom=domFixture();
  t.after(()=>dom.restore());
  const button = label => dom.root.querySelectorAll("button").find(b => b.textContent === label);
  const starts=[];
  const suno=mountSuno(dom.root,async (action,fields)=>{
    if (action==="sunoStart") { starts.push(fields); throw Error("offline"); }
    return {available:true,connected:false};
  },()=>{},()=>{});
  await suno.load();
  // Each failed start returns to the form with every optional grant off again.
  for (const [download,credit] of [[false,false],[true,false],[false,true],[true,true]]) {
    const boxes=dom.root.querySelectorAll("input");
    assert.deepEqual(boxes.map(box=>box.checked),[false,false]);
    [boxes[0].checked,boxes[1].checked]=[download,credit];
    await button("Connect Suno").onclick();
    assert.deepEqual(starts.at(-1),{apiAccess:true,...(credit?{creditAccess:true}:{}),...(download?{downloadAccess:true}:{})});
  }
  assert.equal(starts.length,4);
  suno.reset();
  const {call,writes}=await syntheticActions();
  mountSunoActions(dom.root,call,{creditAccess:true});
  await button("Check available Suno tools").onclick();
  dom.root.querySelector("textarea").value="Fixture";
  await button("Review generation").onclick();
  const send=button("Generate once with Suno credits");
  await send.onclick();
  assert.equal(writes().length,0);
  for (const input of dom.root.querySelectorAll("input")) input.checked=true;
  await send.onclick();
  assert.equal(writes().length,1);
  assert.match(dom.root.textContent,/Submitted to Suno/);
});

test("credit actions mobile endpoint rechecks active owner before the one write", async t => {
  const {run,writes}=await syntheticActions();
  let valid=true;
  const handle=async ({token})=>valid && token==="session" ? {owner:"owner",expires} : {};
  const server=accountServer(handle,{},origin,run);
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  t.after(()=>server.close());
  const post=(action, fields={}, owner="owner")=>fetch("http://127.0.0.1:"+server.address().port+"/v1/mobile",{
    method:"POST", headers:{origin,"content-type":"application/json","cf-connecting-ip":"192.0.2.1",
      "x-pressure-owner":owner,cookie:"__Host-pressure-mobile=session"},body:JSON.stringify({action,...fields}),
  });
  assert.equal((await post("sunoCapabilities",{},"different")).status,401);
  assert.equal((await (await post("sunoCapabilities")).json()).generate,true);
  const script="a".repeat(3000);
  assert.equal((await post("sunoCapabilities",{script})).status,413);
  const spoken=await (await post("sunoReview",{operation:"speech",suno:{script}})).json();
  assert.equal(spoken.suno.script,script);
  const quote=await (await post("sunoReview",{description:"Synthetic fixture"})).json();
  assert.equal(quote.cost,null);
  const approve={ticket:quote.ticket,rights:true,approveCredits:true,acceptUnquoted:true};
  assert.equal((await post("sunoCommit",approve,"different")).status,401);
  assert.equal(writes().length,0);
  const result=await (await post("sunoCommit",approve)).json();
  assert.deepEqual(result.ids,[songId]);
  assert.equal(writes().length,1);
  valid=false;
  assert.equal((await post("sunoCommit",approve)).status,401);
});

test("Arrange imports require a listed ID and download scope, never confirm a charge",async()=>{
  const basic = await syntheticActions({readOnly:true});
  await basic.call("sunoLibrary");
  assert.equal((await basic.call("sunoImport",{id:songId})).issue,"permission");
  for (const downloadResult of [undefined,{status:"requires_credit"},{status:"ok",format:"mp3",url:"https://example.org/private"}]) {
    const {call,calls}=await syntheticActions({readOnly:true,download:true,downloadResult});
    assert.equal((await call("sunoImport",{id:songId})).issue,"permission");
    await call("sunoLibrary");
    const result=await call("sunoImport",{id:songId,confirm:true});
    if (!downloadResult) assert.equal(Buffer.from(result.audio,"base64").length,834);
    else if (downloadResult.status==="requires_credit") assert.equal(result.issue,"locked");
    else assert.equal(result.issue,"unavailable");
    assert.deepEqual(calls.filter(c=>c.name==="audio-download").map(c=>c.arguments),[{id:songId,format:"mp3"}]);
  }
});

test("custom Create sends reviewed fields, checks advanced controls and validates selected voices",async()=>{
  const options={features:["generate.custom","controls.advanced","voices"],download:true};
  const {call,writes}=await syntheticActions(options);
  const caps=await call("sunoCapabilities",{listVoices:true});
  assert.deepEqual(caps.ownVoices,[{id:"owned-voice",name:"Mine"}]);
  const suno={title:"Title",lyrics:"Verse",style:"Dub",negative_style:"Strings",voice_id:"owned-voice",
    controls:{style_influence:0,weirdness:1}};
  const review=patch=>call("sunoReview",{operation:"custom",suno:{...suno,...patch}});
  for (const patch of [{voice_id:"pending-voice"},{lyrics:""},{instrumental:true},{url:"bad"},
      {controls:{weirdness:1.1}},{controls:{arbitrary:0}},{lyrics:"a".repeat(5001)}])
    assert.equal((await review(patch)).issue,"unavailable");
  const first=await review();
  assert.deepEqual(first.suno,suno);
  assert.equal(first.cost,null);
  const approve=ticket=>call("sunoCommit",{ticket,rights:true,approveCredits:true,acceptUnquoted:true,lyrics:"ignore"});
  options.features=["generate.custom"];
  assert.equal((await approve(first.ticket)).issue,"unavailable");
  assert.equal(writes().length,0);
  options.features.push("controls.advanced","voices");
  const quote=await review();
  assert.deepEqual((await approve(quote.ticket)).ids,[songId]);
  assert.equal(writes().length,1);
  const {idempotency_key,...sent}=writes()[0].arguments;
  assert.deepEqual(sent,suno);
  assert.ok(idempotency_key);
  const audio=await call("sunoImport",{id:songId});
  assert.equal(Buffer.from(audio.audio,"base64").length,834);
});

test("sounds are priced as two takes and rechecked before submission",async()=>{
  const options={};
  const {call,writes}=await syntheticActions(options);
  const suno={description:"Train",key:"C#m",tempo:128,loop:true};
  const review=patch=>call("sunoReview",{operation:"sounds",suno:{...suno,...patch}});
  for(const patch of [{key:"B#"},{tempo:0},{tempo:301},{loop:1},{description:""}])
    assert.equal((await review(patch)).issue,"unavailable");
  const quote=await review();
  assert.equal(quote.cost,6);
  const commit=ticket=>call("sunoCommit",{ticket,rights:true,approveCredits:true});
  options.soundCost=5;
  assert.deepEqual(await commit(quote.ticket),{issue:"changed"});
  options.priceOverrides=[{model:"other",cost:1}];
  assert.equal((await review()).issue,"unavailable");
  options.priceOverrides=[];
  assert.equal(writes().length,0);
  const result=await commit((await review()).ticket);
  assert.deepEqual(result.ids,[songId,groupId]);
  assert.equal(writes()[0].name,"sounds-create");
  assert.equal(writes()[0].arguments.tempo,128);
});

test("reviewed speech supports a script or prompt, rejects incompatible fields, keeps the receipt",async()=>{
  const {call,writes}=await syntheticActions();
  const review=suno=>call("sunoReview",{operation:"speech",suno});
  for(const invalid of [{script:"foo",prompt:"bar"},{prompt:"hello",style:"quiet"},{duration:12,script:"x"},
    {prompt:"a".repeat(2888),backing_music:true},{voice_id:"bad",script:"ok"}])
    assert.equal((await review(invalid)).issue,"unavailable");
  const quote=await review({script:"hello",style:"dry",duration:15,backing_music:false});
  const approval={ticket:quote.ticket,rights:true,approveCredits:true,acceptUnquoted:true};
  const result=await call("sunoCommit",approval);
  assert.deepEqual(result.ids,[songId]);
  assert.deepEqual(await call("sunoCommit",approval),result);
  assert.equal(writes().length,1);
  assert.equal(writes()[0].name,"speech-create");
  assert.equal(writes()[0].arguments.backing_music,false);
});

test("Create draft opens review and finished takes expose only explicit Arrange import",async t=>{
  const dom=domFixture();
  t.after(()=>dom.restore());
  const {call,writes}=await syntheticActions({download:true});
  const imports=[];
  const review=mountSunoActions(dom.root,call,{creditAccess:true,downloadAccess:true,onImport:id=>imports.push(id)});
  const button=label=>dom.root.querySelectorAll("button").find(b=>b.textContent===label);
  await review({provider:"suno",operation:"sounds",suno:{description:"Synth",tempo:130,loop:false}});
  assert.match(dom.root.textContent,/6 song credits for both sounds/);
  assert.equal(writes().length,0);
  for (const input of dom.root.querySelectorAll("input")) input.checked=true;
  await button("Generate once with Suno credits").onclick();
  assert.equal(writes().length,1);
  await button("Check sound 1").onclick();
  assert.ok(button("Check sound 2"));
  assert.deepEqual(imports,[]);
  await button("Add to Arrange").onclick();
  assert.deepEqual(imports,[songId]);
});

test("Suno voice changes invalidate the visible quote and require fresh approval",async t=>{
  const dom=domFixture();
  t.after(()=>dom.restore());
  const {call,writes}=await syntheticActions({features:["voices"]});
  const review=mountSunoActions(dom.root,call,{creditAccess:true});
  await review({provider:"suno",operation:"speech",suno:{script:"Test",backing_music:false}});
  const voices=dom.root.querySelector("select");
  const prior=dom.root.querySelectorAll("input");
  prior.forEach(el=>el.checked=true);
  voices.value="owned-voice";
  await voices.onchange();
  const send=dom.root.querySelectorAll("button").find(b=>b.textContent==="Generate once with Suno credits");
  await send.onclick();
  assert.equal(writes().length,0);
  const current=dom.root.querySelectorAll("input");
  assert.notEqual(current[0],prior[0]);
  current.forEach(el=>el.checked=true);
  await send.onclick();
  assert.equal(writes()[0].arguments.voice_id,"owned-voice");
});

const sunoModels = ["v6-mini","v6","v6-wild","v6.1","v6.1-wild"];

test("song models come only from the account and tool schema, and reach the one reviewed request",async()=>{
  const options={features:["generate.simple","generate.custom"],models:[...sunoModels,"v6",7,"bad id"]};
  const {call,writes}=await syntheticActions(options);
  assert.deepEqual((await call("sunoCapabilities")).models,sunoModels);
  const drafts=model=>[{description:"Fixture",model},{operation:"custom",suno:{lyrics:"Verse",model}}];
  for (const model of ["v7","V6","",null,["v6"]]) for (const draft of drafts(model))
    assert.equal((await call("sunoReview",draft)).issue,"unavailable");
  const approve=ticket=>call("sunoCommit",{ticket,rights:true,approveCredits:true,acceptUnquoted:true,model:"v6-wild"});
  for (const [n,draft] of [...drafts("v6.1"),...drafts("v6")].entries()) {
    const quote=await call("sunoReview",draft);
    assert.equal(quote.suno?.model ?? quote.model,n<2?"v6.1":"v6");
    assert.equal(quote.cost,null);
    assert.equal((await call("sunoCommit",{ticket:quote.ticket,rights:true,approveCredits:true})).error,"suno");
    assert.equal((await approve(quote.ticket)).model,n<2?"v6.1":"v6");
    assert.equal(writes().length,n+1);
    assert.equal(writes()[n].arguments.model,n<2?"v6.1":"v6");
  }
  // Suno's default is an omitted argument, never a name chosen here.
  const plain=await syntheticActions(options);
  const quote=await plain.call("sunoReview",{operation:"custom",suno:{lyrics:"Verse"}});
  const receipt=await plain.call("sunoCommit",{ticket:quote.ticket,rights:true,approveCredits:true,acceptUnquoted:true});
  assert.deepEqual(receipt,{ids:[songId],moderationWarning:false});
  assert.equal(Object.hasOwn(plain.writes()[0].arguments,"model"),false);
});

test("a withdrawn model or an older ticket never generates",async()=>{
  const options={features:["generate.simple","generate.custom"],models:sunoModels};
  const {call,writes}=await syntheticActions(options);
  const approve=ticket=>call("sunoCommit",{ticket,rights:true,approveCredits:true,acceptUnquoted:true});
  for (const draft of [{description:"Fixture",model:"v6.1"},{operation:"custom",suno:{lyrics:"Verse",model:"v6.1"}}]) {
    options.models=sunoModels;
    const first=await call("sunoReview",draft);
    options.models=["v6"];
    assert.deepEqual(await approve(first.ticket),{issue:"changed"});
    options.models=sunoModels;
    options.noModel=true;
    assert.deepEqual((await call("sunoCapabilities")).models,[]);
    assert.equal((await call("sunoReview",draft)).issue,"unavailable");
    options.noModel=false;
    const old=await call("sunoReview",draft);
    await call("sunoReview",{description:"Fixture",model:"v6"});
    assert.equal((await approve(old.ticket)).error,"suno");
  }
  assert.equal(writes().length,0);
  options.models=undefined;
  const caps=await call("sunoCapabilities");
  assert.deepEqual([caps.models,caps.generate],[[],true]);
  const {call:readOnly}=await syntheticActions({readOnly:true,models:sunoModels});
  assert.deepEqual((await readOnly("sunoCapabilities")).models,[]);
});

test("changing the model in review needs fresh approval and the take shows Suno's own report",async t=>{
  const dom=domFixture();
  t.after(()=>dom.restore());
  const options={features:["generate.custom"],models:sunoModels};
  const {call,writes}=await syntheticActions(options);
  const review=mountSunoActions(dom.root,call,{creditAccess:true});
  const button=label=>dom.root.querySelectorAll("button").find(b=>b.textContent===label);
  const boxes=()=>dom.root.querySelectorAll("input");
  assert.deepEqual(await review.models(),sunoModels);
  await review({provider:"suno",mode:"custom",suno:{lyrics:"Verse",model:"v7"}});
  assert.match(dom.root.textContent,/v7 is not offered/);
  assert.equal(button("Generate once with Suno credits"),undefined);
  await button("Review with Suno default").onclick();
  assert.match(dom.root.textContent,/Model · Suno default/);
  boxes().forEach(box=>box.checked=true);
  const picker=dom.root.querySelector("select");
  assert.deepEqual(picker.children.map(o=>o.value),["",...sunoModels]);
  // A change made during another read must not leave the picker ahead of its ticket.
  const reading=review.models();
  picker.value="v6";
  assert.equal(picker.onchange(),undefined);
  assert.equal(picker.value,"");
  await reading;
  picker.value="v6.1";
  await picker.onchange();
  assert.match(dom.root.textContent,/Model · v6\.1/);
  assert.deepEqual(boxes().map(box=>box.checked),[false,false]);
  await button("Generate once with Suno credits").onclick();
  assert.equal(writes().length,0);
  boxes().forEach(box=>box.checked=true);
  await button("Generate once with Suno credits").onclick();
  assert.equal(writes().length,1);
  assert.equal(writes()[0].arguments.model,"v6.1");
  assert.match(dom.root.textContent,/Requested model · v6\.1/);
  await button("Check song 1").onclick();
  assert.match(dom.root.textContent,/Model reported by Suno · M/);
  options.noReport=true;
  await button("Refresh song details").onclick();
  assert.match(dom.root.textContent,/has not reported a model/);
  await assert.rejects(mountSunoActions(dom.root,call,{}).models(),/credit access/);
});

test("one Suno sign-in from consent to connected, with denial, failure, cancel and retry", {skip:!process.env.PLAYWRIGHT_MODULE}, async t => {
  const { chromium } = await import(process.env.PLAYWRIGHT_MODULE);
  const { fileURLToPath } = await import("node:url");
  const browser = await chromium.launch();
  t.after(() => browser.close());
  for (const viewport of [{width:390,height:844},{width:820,height:1180},{width:1440,height:900}]) {
    const context = await browser.newContext({serviceWorkers:"block",viewport});
    const calls = [], errors = [];
    let connected = false, pending = false, grant = {}, state = 0, startFails = false, finishFails = false;
    await context.route("**/*", async route => {
      const url = new URL(route.request().url());
      if (url.origin === "https://studio-api-prod.suno.com" && url.pathname === "/api/v2/external/oauth/authorize/")
        return route.fulfill({contentType:"text/html",body:"<p>Fixture approval</p>"});
      if (url.origin !== "https://example.test") return route.abort();
      if (route.request().method() === "POST") {
        const body = route.request().postDataJSON(), {action} = body;
        calls.push(body);
        if (action === "sunoStart") {
          if (startFails) return route.fulfill({status:400,json:{}});
          pending = true;
          grant = {...(body.creditAccess ? {creditAccess:true} : {}), ...(body.downloadAccess ? {downloadAccess:true} : {})};
          return route.fulfill({json:{url:"https://studio-api-prod.suno.com/api/v2/external/oauth/authorize/?state=s" + ++state,...grant}});
        }
        if (action === "sunoFinish") {
          if (finishFails || !pending || body.state !== "s" + state) return route.fulfill({status:400,json:{}});
          connected = true;
        }
        if (action === "sunoDisconnect") connected = pending = false;
        const data = {options:{create:true},status:{owner:"fixture",email:"fixture@example.test",expires:Date.now()+60000},list:[],
          sunoStatus:{available:true,connected,...(connected ? grant : {})},sunoFinish:{connected,...grant},
          sunoDisconnect:{connected:false,revoked:true},sunoLibrary:{songs:[{id:"song",title:"Last train"}],...grant}};
        return route.fulfill({json:data[action] ?? {}});
      }
      if (url.pathname === "/api/auth/callback/suno") return route.fulfill({contentType:"text/html",
        body:'<p></p><script type="module" src="/suno-callback.mjs"></script>'});
      const file = url.pathname.slice(1) || "index.html";
      if (!/^[\w.-]+\.(html|css|mjs|png)$/.test(file)) return route.fulfill({status:404});
      return route.fulfill({path:fileURLToPath(new URL("../site/mobile/" + file,import.meta.url))});
    });
    const p = await context.newPage();
    p.setDefaultTimeout(5000);
    p.on("pageerror", error => errors.push(error.message));
    await p.goto("https://example.test/#suno");
    const panel = p.locator("#suno"), cta = panel.getByRole("button",{name:/^Connect/});
    const starts = () => calls.filter(c => c.action === "sunoStart");
    const callback = query => "https://example.test/api/auth/callback/suno?" + query;
    async function begin() {
      const opening = context.waitForEvent("page");
      await cta.click();
      const tab = await opening;
      await tab.getByText("Fixture approval").waitFor();
      // Pending: the same request can be reopened, checked or canceled, never started twice.
      await panel.getByText(/Finish sign-in in the Suno tab/).waitFor();
      assert.equal(await cta.count(),0);
      assert.equal(await panel.getByRole("checkbox").count(),0);
      assert.match(await panel.getByRole("link").getAttribute("href"),new RegExp("state=s" + state + "$"));
      return tab;
    }
    async function ready(message) {
      await panel.getByText(message).waitFor();
      assert.equal(await cta.count(),1);
      assert.equal(await panel.getByRole("button").count(),1);
      assert.equal(await panel.getByRole("checkbox").count(),2);
      assert.equal(await panel.getByRole("checkbox",{checked:true}).count(),0);
    }
    await ready(/Connecting never spends credits/);
    assert.ok(await p.evaluate(() => document.documentElement.scrollWidth <= innerWidth));

    startFails = true;
    await cta.click();
    await ready(/Couldn’t open Suno sign-in/);
    startFails = false;

    await panel.getByRole("checkbox",{name:/credits:spend/}).check();
    let tab = await begin();
    assert.deepEqual(starts().at(-1),{action:"sunoStart",apiAccess:true,creditAccess:true});
    await panel.getByText(/every charge needs approval/).waitFor();
    // A refusal for some other request leaves this one alone.
    const stray = await context.newPage();
    await stray.goto(callback("error=access_denied&state=other"));
    await stray.getByText(/not approved/).waitFor();
    await stray.close();
    await panel.getByRole("button",{name:"Check connection"}).click();
    await panel.getByText(/Waiting for Suno/).waitFor();
    await tab.goto(callback("error=access_denied&state=s" + state));
    await ready(/Suno access was not approved/);
    await tab.close();

    finishFails = true;
    tab = await begin();
    await tab.goto(callback("code=fixture&state=s" + state));
    await ready(/sign-in did not finish/);
    await tab.close();
    finishFails = false;

    tab = await begin();
    await panel.getByRole("button",{name:"Cancel"}).click();
    await ready(/sign-in canceled/);
    await tab.goto(callback("code=fixture&state=s" + state));
    await tab.getByText(/Suno did not connect/).waitFor();
    await tab.close();
    await ready(/sign-in canceled/);

    tab = await begin();
    assert.deepEqual(starts().at(-1),{action:"sunoStart",apiAccess:true});
    const returned = tab.waitForEvent("close");
    await tab.goto(callback("code=fixture&state=s" + state)).catch(() => {});
    await returned;
    await panel.locator("li").waitFor();
    assert.equal(await cta.count(),0);
    assert.equal(await panel.getByRole("button",{name:"Disconnect Suno"}).count(),1);
    assert.equal(await p.locator("#library").getAttribute("title"),"Suno · Connected");
    await panel.getByRole("button",{name:"Disconnect Suno"}).click();
    await ready(/Connecting never spends credits/);
    assert.equal(starts().length,5);
    assert.equal(calls.some(c => ["sunoReview","sunoCommit","sunoImport"].includes(c.action)),false);
    assert.deepEqual(errors,[]);
    await context.close();
  }
});
