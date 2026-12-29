// SPDX-License-Identifier: GPL-3.0-or-later
// Isolated HTTP fixture. No MongoDB connection, OAuth server or outbound calls.
import test from "node:test";
import assert from "node:assert/strict";
import { once } from "node:events";
import { createServer, request } from "node:http";
import { serveMcp } from "./mcp-tools.mjs";

const origin = "https://mobile.pressureone.app";
const secret = "PRIVATE-AUDIO";
const R1 = "11111111-1111-4111-8111-111111111111";
const project = (owner, slot, name) => ({ _id: owner + "/" + slot, owner, slot, name, revision: R1, internal: secret,
  master: { chain: [{ id: "utility", params: { gain: -1 }, bypass: false }], maximizer: { threshold: -6, ceiling: -1 } },
  tracks: [
    { name: "Drums", gain: 1, mute: false, solo: false, audio: secret, clips: [{ start: 1, offset: 0, length: 2, note: secret }] },
    { name: "Bass", gain: 0.5, mute: true, solo: false, audio: secret },
  ] });

async function fixture(t, overrides = {}) {
  const rows = new Map([project("alice", 0, "Alice song"), project("alice", 1, "Alice other"),
    project("bob", 0, "Bob song")].map(row => [row._id, row]));
  const state = { rows, writes: 0, reads: 0, activeChecks: 0, active: () => true };
  const match = filter => [...rows.values()].find(row => Object.entries(filter).every(([key, value]) => row[key] === value));
  // Ignore the projection on purpose, so the tests cover the module's own allowlist too.
  const projects = {
    async findOne(filter, options) {
      state.reads++;
      state.projection = options.projection;
      const row = match(filter);
      return row ? structuredClone(row) : null;
    },
    async updateOne(filter, { $set }) {
      const row = match(filter);
      if (!row) return { matchedCount: 0 };
      state.writes++;
      for (const [path, value] of Object.entries($set)) {
        const keys = path.split(".");
        const last = keys.pop();
        keys.reduce((target, key) => target[key], row)[last] = structuredClone(value);
      }
      return { matchedCount: 1 };
    },
    ...overrides.projects?.(state),
  };
  const grants = {
    reader: { owner: "alice", slot: 0, revision: R1, scopes: ["project:read"] },
    editor: { owner: "alice", slot: 0, revision: R1, scopes: ["project:read", "project:edit"] },
    bob: { owner: "bob", slot: 0, revision: R1, scopes: ["project:read", "project:edit"] },
    unscoped: { owner: "alice", slot: 0, revision: R1, scopes: [] },
    editOnly: { owner: "alice", slot: 0, revision: R1, scopes: ["project:edit"] },
    empty: { owner: "alice", slot: 5, revision: R1, scopes: ["project:read"] },
    ...overrides.grants,
  };
  const authorize = overrides.authorize || (async req => {
    const grant = grants[req.headers.authorization?.replace("Bearer ", "")];
    return grant ? { active: async () => { state.activeChecks++; return state.active(); }, ...grant } : null;
  });
  const server = createServer((req, res) => serveMcp(req, res, { origin, projects, authorize }));
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  t.after(() => { server.closeAllConnections(); server.close(); });
  state.url = "http://127.0.0.1:" + server.address().port;
  state.grants = grants;
  state.raw = (body, headers = {}, path = "/mcp", method = "POST") => fetch(state.url + path, { method,
    headers: { "content-type": "application/json", accept: "application/json, text/event-stream", ...headers },
    ...(method === "POST" ? { body: typeof body === "string" ? body : JSON.stringify(body) } : {}) });
  state.rpc = (token, method, params, headers) => state.raw({ jsonrpc: "2.0", id: 1, method, params },
    { authorization: "Bearer " + token, "mcp-protocol-version": "2025-11-25", ...headers });
  state.call = async (token, name, args) => {
    const response = await state.rpc(token, "tools/call", { name, arguments: args });
    const text = await response.text();
    assert.equal(text.includes(secret), false, "audio or internal field leaked");
    assert.equal(response.status, 200, text);
    const { result } = JSON.parse(text);
    assert.deepEqual(JSON.parse(result.content[0].text), result.structuredContent);
    return { ...result.structuredContent, isError: result.isError };
  };
  return state;
}

const metadata = 'resource_metadata="' + origin + '/.well-known/oauth-protected-resource/mcp"';

test("missing, unknown and malformed grants receive the OAuth challenge", async t => {
  const broken = { active: async () => true };
  const f = await fixture(t, { grants: {
    slot: { owner: "alice", slot: 8, revision: R1, scopes: ["project:read"] },
    owner: { owner: { $ne: "" }, slot: 0, revision: R1, scopes: ["project:read"] },
    revision: { owner: "alice", slot: 0, revision: "", scopes: ["project:read"] },
    scopes: { owner: "alice", slot: 0, revision: R1, scopes: "project:read" },
    active: { owner: "alice", slot: 0, revision: R1, scopes: ["project:read"], active: true }, broken,
  } });
  const anonymous = await f.raw({ jsonrpc: "2.0", id: 1, method: "initialize" });
  assert.equal(anonymous.status, 401);
  assert.equal(anonymous.headers.get("www-authenticate"), `Bearer ${metadata}, scope="project:read"`);
  assert.equal((await f.raw("", {}, "/mcp", "GET")).status, 401);
  for (const token of ["nobody", "slot", "owner", "revision", "scopes", "active", "broken"]) {
    const response = await f.rpc(token, "tools/list");
    assert.equal(response.status, 401, token);
    assert.match(response.headers.get("www-authenticate"), /error="invalid_token"/);
  }
  assert.equal(f.reads, 0);
});

test("only POST to the exact path from an allowed origin is served", async t => {
  const f = await fixture(t);
  const auth = { authorization: "Bearer reader" };
  const ping = { jsonrpc: "2.0", id: 1, method: "ping" };
  for (const path of ["/mcp/", "/mcp?x=1", "/MCP"]) assert.equal((await f.raw(ping, auth, path)).status, 404);
  for (const method of ["GET", "DELETE"]) {
    const response = await f.raw("", auth, "/mcp", method);
    assert.equal(response.status, 405);
    assert.equal(response.headers.get("allow"), "POST");
  }
  assert.equal((await f.raw(ping, { ...auth, origin: "https://evil.example" })).status, 403);
  assert.equal((await f.raw(ping, { ...auth, origin: "null" })).status, 403);
  assert.equal((await f.raw(ping, { ...auth, origin })).status, 200);
  assert.equal((await f.raw(ping, { ...auth, "content-type": "text/plain" })).status, 415);
  assert.equal((await f.raw("x".repeat(70000), auth)).status, 413);
});

test("handshake clients initialize, ping, list and call without a session", async t => {
  const f = await fixture(t);
  const auth = { authorization: "Bearer reader" };
  const init = async protocolVersion => {
    const response = await f.raw({ jsonrpc: "2.0", id: "a", method: "initialize",
      params: { protocolVersion, capabilities: {}, clientInfo: { name: "test", version: "1" } } }, auth);
    assert.equal(response.headers.get("mcp-session-id"), null);
    return response.json();
  };
  const { id, result } = await init("2025-06-18");
  assert.equal(id, "a");
  assert.equal(result.protocolVersion, "2025-06-18");
  assert.deepEqual(result.capabilities, { tools: {} });
  assert.equal((await init("1999-01-01")).result.protocolVersion, "2025-11-25");
  assert.equal((await init("2026-07-28")).result.protocolVersion, "2025-11-25");

  const note = await f.raw({ jsonrpc: "2.0", method: "notifications/initialized" }, auth);
  assert.equal(note.status, 202);
  assert.equal(await note.text(), "");
  assert.deepEqual((await (await f.rpc("reader", "ping")).json()).result, {});
  const listed = (await (await f.rpc("reader", "tools/list")).json()).result;
  assert.deepEqual(Object.keys(listed), ["tools"]);
  const missing = await f.rpc("reader", "resources/list");
  assert.equal(missing.status, 200);
  assert.equal((await missing.json()).error.code, -32601);
  assert.equal((await (await f.rpc("reader", "tools/call", { name: "shell" })).json()).error.code, -32602);
  const old = await f.rpc("reader", "ping", undefined, { "mcp-protocol-version": "1999-01-01" });
  assert.equal(old.status, 400);
  assert.equal((await old.json()).error.code, -32022);
});

test("invalid JSON-RPC is rejected and notifications never run tools", async t => {
  const f = await fixture(t);
  const auth = { authorization: "Bearer editor" };
  const code = async body => {
    const response = await f.raw(body, auth);
    assert.equal(response.status, 400);
    return (await response.json()).error.code;
  };
  assert.equal(await code("{"), -32700);
  const ping = { jsonrpc: "2.0", id: 1, method: "ping" };
  for (const body of [[ping], null, { ...ping, jsonrpc: "1.0" }, { ...ping, id: null }, { ...ping, id: 1.5 },
    { ...ping, params: [] }, { jsonrpc: "2.0", id: 1, result: {} }]) assert.equal(await code(body), -32600);
  const silent = await f.raw({ jsonrpc: "2.0", method: "tools/call", params: { name: "project_set_mix",
    arguments: { revision: R1, changes: [{ track: 0, mute: true }] } } }, auth);
  assert.equal(silent.status, 202);
  assert.equal(f.reads + f.writes, 0);
});

test("the stateless revision checks its metadata and mirrored headers", async t => {
  const f = await fixture(t);
  const version = "2026-07-28";
  const _meta = { "io.modelcontextprotocol/protocolVersion": version, "io.modelcontextprotocol/clientCapabilities": {} };
  const send = async (method, params, headers = {}) => {
    const response = await f.rpc("reader", method, { _meta, ...params },
      { "mcp-protocol-version": version, "mcp-method": method, ...headers });
    return { status: response.status, ...await response.json() };
  };
  const { result: found } = await send("server/discover");
  assert.deepEqual(found.supportedVersions, ["2026-07-28", "2025-11-25", "2025-06-18"]);
  assert.equal(found.resultType, "complete");
  assert.equal(found.cacheScope, "private");
  assert.equal(found._meta["io.modelcontextprotocol/serverInfo"].name, "pressure-one-cloud");
  const { result: list } = await send("tools/list");
  assert.equal(list.ttlMs, 0);
  assert.equal(list.tools.length, 4);

  const call = { name: "project_summary" };
  assert.equal((await send("tools/call", call, { "mcp-name": call.name })).result.structuredContent.name, "Alice song");
  const encoded = "=?base64?" + Buffer.from(call.name).toString("base64") + "?=";
  assert.equal((await send("tools/call", call, { "mcp-name": encoded })).status, 200);
  for (const [method, params, headers, code] of [
    ["tools/call", call, {}, -32020],
    ["tools/call", call, { "mcp-name": "project_mix" }, -32020],
    ["tools/list", {}, { "mcp-method": "tools/call" }, -32020],
    ["tools/list", {}, { "mcp-protocol-version": "2025-11-25" }, -32020],
    ["tools/list", { _meta: undefined }, {}, -32602],
    ["tools/list", { _meta: { "io.modelcontextprotocol/protocolVersion": version } }, {}, -32602],
  ]) {
    const response = await send(method, params, headers);
    assert.deepEqual([response.status, response.error.code], [400, code]);
  }
  for (const method of ["initialize", "ping", "subscriptions/listen"]) {
    const response = await send(method);
    assert.deepEqual([response.status, response.error.code], [404, -32601]);
  }
});

test("reads return only allowlisted metadata", async t => {
  const f = await fixture(t);
  assert.deepEqual(await f.call("reader", "project_summary"), { revision: R1, name: "Alice song", slot: 0,
    tracks: [{ index: 0, name: "Drums" }, { index: 1, name: "Bass" }], canEdit: false, isError: false });
  assert.deepEqual((await f.call("reader", "project_arrangement", {})).tracks, [
    { index: 0, name: "Drums", clips: [{ start: 1, offset: 0, length: 2 }] }, { index: 1, name: "Bass", clips: null }]);
  assert.deepEqual((await f.call("reader", "project_mix")).tracks[1],
    { index: 1, name: "Bass", gain: 0.5, mute: true, solo: false });
  assert.deepEqual((await f.call("reader", "project_chain")).master, {
    chain: [{ id: "utility", params: { gain: -1 }, bypass: false }], maximizer: { threshold: -6, ceiling: -1 } });
  delete f.rows.get("alice/0").master;
  assert.equal((await f.call("reader", "project_chain")).master, null);
  // Audio is not even requested from storage.
  assert.equal(Object.keys(f.projection).some(key => /audio|^tracks$|owner/.test(key)), false);
  assert.equal((await f.call("reader", "project_mix", { owner: "bob" })).error, "invalid_arguments");
});

test("a grant reaches only its own owner and slot", async t => {
  const f = await fixture(t);
  assert.equal((await f.call("reader", "project_summary")).name, "Alice song");
  assert.equal((await f.call("bob", "project_summary")).name, "Bob song");
  assert.equal((await f.call("empty", "project_summary")).error, "grant_stale");
  const others = [structuredClone(f.rows.get("alice/0")), structuredClone(f.rows.get("alice/1"))];
  assert.equal((await f.call("bob", "project_set_mix", { revision: R1, changes: [{ track: 0, gain: 0 }] })).isError, false);
  assert.deepEqual([f.rows.get("alice/0"), f.rows.get("alice/1")], others);
  // A mismatched owner on the stored row is refused even with the right id.
  f.rows.get("alice/0").owner = "bob";
  assert.equal((await f.call("reader", "project_summary")).error, "grant_stale");
});

test("scopes limit the listed and callable tools", async t => {
  const f = await fixture(t);
  const names = async token => (await (await f.rpc(token, "tools/list")).json()).result.tools.map(tool => tool.name);
  const read = ["project_summary", "project_arrangement", "project_mix", "project_chain"];
  assert.deepEqual(await names("reader"), read);
  assert.deepEqual(await names("editor"), [...read, "project_set_mix"]);
  assert.deepEqual(await names("unscoped"), []);
  assert.deepEqual(await names("editOnly"), []);
  for (const [token, name, scope] of [["reader", "project_set_mix", "project:read project:edit"],
    ["unscoped", "project_mix", "project:read"], ["editOnly", "project_set_mix", "project:read project:edit"]]) {
    const response = await f.rpc(token, "tools/call", { name, arguments: { revision: R1, changes: [{ track: 0, mute: true }] } });
    assert.equal(response.status, 403);
    assert.equal(response.headers.get("www-authenticate"), `Bearer ${metadata}, error="insufficient_scope", scope="${scope}"`);
  }
  assert.equal(f.reads + f.writes, 0);
});

test("a mix edit is atomic, can be undone and keeps its grant", async t => {
  const f = await fixture(t);
  const before = structuredClone(f.rows.get("alice/0"));
  const edit = await f.call("editor", "project_set_mix", { revision: R1,
    changes: [{ track: 0, gain: 0.25, solo: true }, { track: 1, mute: false }] });
  assert.notEqual(edit.revision, R1);
  const row = f.rows.get("alice/0");
  assert.deepEqual(row.tracks, [{ ...before.tracks[0], gain: 0.25, solo: true }, { ...before.tracks[1], mute: false }]);
  assert.deepEqual(edit.undo, { revision: edit.revision,
    changes: [{ track: 0, gain: 1, solo: false }, { track: 1, mute: true }] });
  // Repeating the same call cannot apply twice.
  assert.equal((await f.call("editor", "project_set_mix", { revision: R1, changes: [{ track: 0, gain: 0 }] })).error, "revision_conflict");
  assert.equal(f.writes, 1);
  assert.equal((await f.call("editor", "project_set_mix", edit.undo)).isError, false);
  assert.deepEqual(f.rows.get("alice/0").tracks, before.tracks);
  assert.equal((await f.call("reader", "project_summary")).isError, false);
});

test("lineage stays bounded without losing the grant in use", async t => {
  const f = await fixture(t);
  let revision = R1;
  for (let i = 0; i < 70; i++)
    ({ revision } = await f.call("editor", "project_set_mix", { revision, changes: [{ track: 0, mute: i % 2 === 0 }] }));
  assert.equal(f.writes, 70);
  assert.equal(f.rows.get("alice/0").mcpLineage.length, 64);
});

test("a replaced or deleted project ends old grants", async t => {
  const f = await fixture(t);
  const { revision } = await f.call("editor", "project_set_mix", { revision: R1, changes: [{ track: 0, mute: true }] });
  // The browser save replaces the document, without the lineage field.
  const { mcpLineage, ...replacement } = f.rows.get("alice/0");
  assert.deepEqual(mcpLineage, [R1]);
  f.rows.set("alice/0", { ...replacement, name: "New song", revision: "new" });
  for (const args of [{ revision, changes: [{ track: 0, mute: false }] }, { revision: "new", changes: [{ track: 0, mute: false }] }])
    assert.equal((await f.call("editor", "project_set_mix", args)).error, "grant_stale");
  assert.equal((await f.call("reader", "project_summary")).error, "grant_stale");
  f.rows.delete("alice/0");
  assert.equal((await f.call("reader", "project_summary")).error, "grant_stale");
  assert.equal(f.writes, 1);
});

test("a save racing the edit wins", async t => {
  const f = await fixture(t);
  f.active = () => { f.rows.get("alice/0").revision = "raced"; return true; };
  assert.equal((await f.call("editor", "project_set_mix", { revision: R1, changes: [{ track: 0, gain: 0 }] })).error, "revision_conflict");
  assert.equal(f.writes, 0);
  assert.equal(f.rows.get("alice/0").tracks[0].gain, 1);
});

test("edit arguments are strict", async t => {
  const f = await fixture(t);
  const ok = { track: 0, mute: true };
  for (const args of [undefined, null, [], {}, { revision: R1 }, { changes: [ok] }, { revision: "", changes: [ok] },
    { revision: { $ne: "" }, changes: [ok] }, { revision: R1, changes: [ok], slot: 1 }, { revision: R1, changes: [] },
    { revision: R1, changes: Array(9).fill(ok) }, { revision: R1, changes: [ok, ok] }, { revision: R1, changes: [null] },
    ...[{ track: 0 }, { mute: true }, { track: -1, mute: true }, { track: 2, mute: true }, { track: 8, mute: true },
      { track: "0", mute: true }, { track: 0, gain: 1.51 }, { track: 0, gain: -0.1 }, { track: 0, gain: "1" },
      { track: 0, gain: null }, { track: 0, mute: 1 }, { track: 0, solo: "true" }, { track: 0, pan: 0 },
      { track: 0, mute: true, audio: "" }, { track: 0, "gain.x": 1 }].map(change => ({ revision: R1, changes: [change] }))])
    assert.equal((await f.call("editor", "project_set_mix", args)).error, "invalid_arguments", JSON.stringify(args));
  assert.equal(f.writes, 0);
});

test("access revoked during a request withholds data and blocks the write", async t => {
  const f = await fixture(t);
  for (const active of [false, undefined, 1]) {
    f.active = () => active;
    for (const [name, args] of [["project_mix"], ["project_set_mix", { revision: R1, changes: [{ track: 0, mute: true }] }]]) {
      const response = await f.rpc("editor", "tools/call", { name, arguments: args });
      const text = await response.text();
      assert.equal(response.status, 401);
      assert.match(response.headers.get("www-authenticate"), /error="invalid_token"/);
      assert.equal(/Drums|Alice/.test(text), false);
    }
  }
  assert.equal(f.activeChecks, 6);
  assert.equal(f.writes, 0);
});

test("a disconnect before the write cancels it", async t => {
  const f = await fixture(t);
  let checked, release;
  const waiting = new Promise(resolve => { checked = resolve; });
  f.active = () => { checked(); return new Promise(resolve => { release = resolve; }); };
  const req = request(f.url + "/mcp", { method: "POST", headers: { "content-type": "application/json", authorization: "Bearer editor" } });
  req.on("error", () => {});
  req.end(JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call",
    params: { name: "project_set_mix", arguments: { revision: R1, changes: [{ track: 0, mute: true }] } } }));
  await waiting;
  req.destroy();
  await new Promise(resolve => setTimeout(resolve, 50));
  release(true);
  await new Promise(resolve => setTimeout(resolve, 20));
  assert.equal(f.writes, 0);
});

test("outages stay generic and an uncertain write is never called a failure", async t => {
  const down = () => { throw Error("mongodb://" + secret); };
  const auth = await fixture(t, { authorize: down });
  const read = await fixture(t, { projects: () => ({ findOne: down }) });
  for (const f of [auth, read]) {
    const response = await f.rpc("reader", "tools/call", { name: "project_mix" });
    assert.equal(response.status, 503);
    assert.equal((await response.text()).includes(secret), false);
  }
  const write = await fixture(t, { projects: () => ({ updateOne: down }) });
  assert.equal((await write.call("editor", "project_set_mix", { revision: R1, changes: [{ track: 0, mute: true }] })).error, "outcome_unknown");
});
