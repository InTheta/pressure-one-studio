// SPDX-License-Identifier: GPL-3.0-or-later
// Offline end-to-end checks of the remote MCP: discovery, consent, tokens and tools, all over
// HTTP through accountServer. Every account, project and sound here is synthetic.
import test from "node:test";
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { request } from "node:http";
import { isolatedMongo } from "./mongo-fixture.mjs";
import { Socket } from "node:net";
import { accounts } from "./auth.mjs";
import { accountServer } from "./server.mjs";
import { encode } from "../site/mobile/wav.mjs";
import { assertSameAudioString, assertSameMix, assertSameTrack } from "./audio-assert.mjs";

const origin = "https://mobile.pressureone.app";
const claude = "https://claude.ai/api/mcp/auth_callback";
const codex = "http://127.0.0.1:32001/callback";

// Refuse every socket that would leave this machine, whichever client opens it.
const outbound = [];
const connect = Socket.prototype.connect;
Socket.prototype.connect = function(...args) {
  const options = Array.isArray(args[0]) ? args[0][0] : args[0];
  const host = typeof options === "object" ? options.host : args[1];
  if (!["127.0.0.1", "localhost", "::1"].includes(host)) {
    outbound.push(String(host));
    throw Error("External connection refused by test");
  }
  return connect.apply(this, args);
};
test.after(() => {
  Socket.prototype.connect = connect;
  assert.deepEqual(outbound, []);
});

// The part of a Mongo collection the service uses. An unknown operator fails loudly.
function collection() {
  const rows = new Map();
  const matches = (row, query) => Object.entries(query).every(([key, want]) => {
    if (key === "$or") return want.some(part => matches(row, part));
    if (key === "$and") return want.every(part => matches(row, part));
    const value = row[key];
    if (want === null || typeof want !== "object")
      return value === want || (Array.isArray(value) && value.includes(want));
    return Object.entries(want).every(([op, operand]) => {
      if (op === "$in") return operand.includes(value);
      if (op === "$exists") return (value !== undefined) === operand;
      throw Error("Unsupported query " + op);
    });
  });
  const copy = row => ({ ...row, tracks: row.tracks?.map(track => ({ ...track })) });
  const select = query => [...rows.values()].filter(row => matches(row, query));
  function path(target, key) {
    const parts = key.split("."), last = parts.pop();
    return [parts.reduce((at, part) => at[part], target), last];
  }
  return {
    rows,
    find(query) {
      const found = select(query).map(copy);
      const cursor = { sort: () => cursor, limit: () => cursor, project: () => cursor, toArray: async () => found };
      return cursor;
    },
    // Projections are not applied, so a leaked field shows up in the response checks.
    findOne: async query => { const row = select(query)[0]; return row ? copy(row) : null; },
    async insertOne(row) {
      if (rows.has(row._id)) throw Object.assign(Error("duplicate"), { code: 11000 });
      rows.set(row._id, copy(row));
    },
    async replaceOne(query, row) {
      const old = select(query)[0];
      if (old) rows.set(old._id, copy(row));
      return { matchedCount: +!!old, modifiedCount: +!!old };
    },
    async updateOne(query, update) {
      const row = select(query)[0];
      for (const [op, fields] of Object.entries(update)) {
        if (!["$set", "$unset"].includes(op)) throw Error("Unsupported update " + op);
        if (row) for (const [key, value] of Object.entries(fields)) {
          const [at, last] = path(row, key);
          if (op === "$set") at[last] = value; else delete at[last];
        }
      }
      return { matchedCount: +!!row, modifiedCount: +!!row };
    },
    async deleteOne(query) {
      const row = select(query)[0];
      if (row) rows.delete(row._id);
      return { deletedCount: +!!row };
    },
  };
}

// Distinct noise per track makes any fragment of leaked audio recognisable.
function sound(seed) {
  const samples = Float32Array.from({ length: 4800 }, () => {
    seed = (seed * 48271) % 2147483647;
    return seed / 2147483647 - 0.5;
  });
  return Buffer.from(encode({ sampleRate: 48000, length: samples.length, getChannelData: () => samples })).toString("base64");
}
const track = (name, seed) => ({ name, gain: 1, mute: false, solo: false, audio: sound(seed),
  clips: [{ start: 0, offset: 0, length: 0.05 }] });

let db, sequence = 0;
if (process.env.MONGOD) {
  let close;
  test.before(async () => {
    ({ db } = await isolatedMongo({ after: fn => { close = fn; } }));
  });
  test.after(async () => { await close?.(); });
}

async function studio(t) {
  const codes = new Map(), projects = db ? db.collection("projects" + ++sequence) : collection();
  const handle = accounts({ secret: randomBytes(32).toString("hex"), limit: async () => true,
    deliver: async (email, code) => { codes.set(email, code); } });
  const server = accountServer(handle, projects, origin, undefined, undefined, undefined, undefined, { mcp: true });
  await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
  t.after(() => new Promise(resolve => { server.close(resolve); server.closeAllConnections(); }));

  // node:http, not fetch, so Host and Sec-Fetch-* are what the ingress would forward.
  function http(url, { method = "GET", headers = {}, body } = {}) {
    const target = new URL(url, origin);
    assert.equal(target.origin, origin, "stays on the service: " + target);
    return new Promise((resolve, reject) => {
      const req = request({ host: "127.0.0.1", port: server.address().port, method, agent: false,
        path: target.pathname + target.search,
        headers: { host: new URL(origin).host, "cf-connecting-ip": "192.0.2.1", ...headers,
          ...(body === undefined ? {} : { "content-length": Buffer.byteLength(body) }) } }, res => {
        const chunks = [];
        res.on("error", reject);
        res.on("data", part => chunks.push(part));
        res.on("end", () => {
          const text = Buffer.concat(chunks).toString();
          resolve({ status: res.statusCode, headers: res.headers, text, json: () => JSON.parse(text) });
        });
      });
      req.setTimeout(10000, () => req.destroy(Error("No response from " + target.pathname)));
      req.on("error", reject);
      req.end(body);
    });
  }

  async function signIn(email) {
    const session = { email, cookie: "", owner: "" };
    session.mobile = (body, save = "") => http("/v1/mobile" + save, { method: "POST", body: JSON.stringify(body),
      headers: { "content-type": "application/json", origin, cookie: session.cookie, "x-pressure-owner": session.owner } });
    session.save = async (slot, name, tracks, revision = "") => {
      const reply = await session.mobile({ action: "save", slot, revision, name, tracks }, "/save");
      assert.equal(reply.status, 200);
      return reply.json().revision;
    };
    session.load = async slot => (await session.mobile({ action: "load", slot })).json();
    assert.equal((await session.mobile({ action: "request", email })).status, 200);
    const verified = await session.mobile({ action: "verify", email, code: codes.get(email) });
    assert.equal(verified.status, 200);
    session.cookie = verified.headers["set-cookie"][0].split(";")[0];
    session.owner = (await session.mobile({ action: "status" })).json().owner;
    assert.ok(session.owner);
    return session;
  }
  return { http, signIn, projects };
}

test("harness: synthetic sessions own separate projects and nothing leaves the machine", async t => {
  const { signIn, projects } = await studio(t);
  const a = await signIn("one@example.org"), b = await signIn("two@example.org");
  assert.notEqual(a.owner, b.owner);
  const revision = await a.save(0, "Alpha", [track("Kick", 11)]);
  await b.save(0, "Beta", [track("Pad", 22)]);
  assert.equal(db ? await projects.countDocuments() : projects.rows.size, 2);
  const mine = await a.load(0);
  assert.deepEqual([mine.name, mine.revision], ["Alpha", revision]);
  assertSameAudioString(mine.tracks[0].audio, sound(11), "loaded track audio");
  assert.equal((await b.load(0)).name, "Beta");
  await a.mobile({ action: "logout" });
  assert.equal((await a.mobile({ action: "list" })).status, 401);
  assert.throws(() => new Socket().connect({ host: "203.0.113.1", port: 443 }), /refused by test/);
  assert.deepEqual(outbound.splice(0), ["203.0.113.1"]);
});

const basic = "project:read", both = "project:read project:edit";
const s256 = verifier => createHash("sha256").update(verifier).digest("base64url");
const unescape = text => text.replace(/&(amp|quot|lt|gt|#39|#x27);/g, (_, name) =>
  ({ amp: "&", quot: '"', lt: "<", gt: ">", "#39": "'", "#x27": "'" })[name]);
const attributes = tag => Object.fromEntries([...tag.matchAll(/([\w-]+)(?:=(?:"([^"]*)"|'([^']*)'|([^\s>]+)))?/g)]
  .slice(1).map(([, name, a, b, c]) => [name.toLowerCase(), unescape(a ?? b ?? c ?? "")]));

// A client and a browser that know only the /mcp address; everything else comes from discovery.
async function remote(t) {
  const service = await studio(t), { http } = service;
  const challenge = await http("/mcp", { method: "POST", body: "{}", headers: {
    "content-type": "application/json", accept: "application/json, text/event-stream" } });
  assert.equal(challenge.status, 401);
  const resourceUrl = challenge.headers["www-authenticate"]?.match(/^Bearer .*resource_metadata="([^"]+)"/)?.[1];
  assert.equal(resourceUrl, origin + "/.well-known/oauth-protected-resource/mcp");
  const resource = (await http(resourceUrl)).json();
  const [issuer] = resource.authorization_servers;
  const meta = (await http(issuer.replace(/\/$/, "") + "/.well-known/oauth-authorization-server")).json();
  const form = (url, fields) => http(url, { method: "POST", body: new URLSearchParams(fields).toString(),
    headers: { "content-type": "application/x-www-form-urlencoded" } });

  async function register(redirect = claude) {
    return http(meta.registration_endpoint, { method: "POST", headers: { "content-type": "application/json" },
      body: JSON.stringify({ client_name: "Synthetic client", redirect_uris: [redirect],
        token_endpoint_auth_method: "none", grant_types: ["authorization_code"], response_types: ["code"] }) });
  }
  async function begin(scope = basic, changes = {}, redirect = claude) {
    const registered = await register(redirect);
    assert.ok([200, 201].includes(registered.status), registered.text);
    const flow = { verifier: randomBytes(32).toString("base64url"), state: randomBytes(12).toString("hex"),
      client: registered.json().client_id, redirect };
    flow.query = { response_type: "code", client_id: flow.client, redirect_uri: redirect, scope, state: flow.state,
      code_challenge: s256(flow.verifier), code_challenge_method: "S256", resource: resource.resource, ...changes };
    flow.url = meta.authorization_endpoint + "?" + new URLSearchParams(flow.query);
    return flow;
  }
  async function visit(session, url) {
    const shown = await http(url, { headers: { "sec-fetch-site": "same-origin", cookie: session.cookie } });
    // Under no-referrer a browser sends "Origin: null" even with a same-origin form post.
    session.formOrigin = shown.headers["referrer-policy"] === "no-referrer" ? "null" : origin;
    return shown;
  }
  // The strict session cookie is absent when a client opens the page and present inside the site.
  async function page(session, flow) {
    const arrival = await http(flow.url, { headers: { "sec-fetch-site": "cross-site", "sec-fetch-mode": "navigate" } });
    assert.equal(arrival.status, 200, arrival.text);
    assert.doesNotMatch(arrival.text, /name="csrf"/);
    const link = [...arrival.text.matchAll(/<a\b[^>]*>/g)].map(([tag]) => attributes(tag).href)
      .find(href => href && new URL(href, flow.url).pathname === "/oauth/authorize");
    assert.ok(link, "a signed-in browser needs a same-site way forward");
    return visit(session, new URL(link, flow.url));
  }
  const hidden = (text, name) => [...text.matchAll(/<input\b[^>]*>/g)].map(([tag]) => attributes(tag))
    .find(input => input.name === name)?.value;
  const submit = (session, path, fields, headers = {}) => http(path, { method: "POST",
    body: new URLSearchParams(fields).toString(), headers: { "content-type": "application/x-www-form-urlencoded",
      origin: session.formOrigin ?? origin, "sec-fetch-site": "same-origin", cookie: session.cookie, ...headers } });
  const location = reply => reply.headers.location ? new URL(reply.headers.location) : undefined;

  async function consent(session, flow, fields = {}) {
    const shown = await page(session, flow);
    assert.equal(shown.status, 200, shown.text);
    const csrf = hidden(shown.text, "csrf");
    assert.ok(csrf);
    const reply = await submit(session, "/oauth/consent", { csrf, slot: 0, decision: "allow", ...fields });
    return { shown, csrf, reply, target: location(reply), code: location(reply)?.searchParams.get("code") };
  }
  const exchange = (flow, code, changes = {}) => form(meta.token_endpoint, { grant_type: "authorization_code",
    client_id: flow.client, code, code_verifier: flow.verifier, redirect_uri: flow.redirect,
    resource: resource.resource, ...changes });
  async function connected(session, { edit = false, slot = 0, redirect } = {}) {
    const flow = await begin(edit ? both : basic, {}, redirect);
    const { code, reply } = await consent(session, flow, { slot, ...(edit ? { edit: 1 } : {}) });
    assert.ok(code, reply.status + " " + reply.text);
    const issued = await exchange(flow, code);
    assert.equal(issued.status, 200, issued.text);
    return { flow, code, tokens: issued.json(), ...client(issued.json().access_token) };
  }

  function client(token) {
    let id = 0;
    const seen = [];
    async function send(message, headers = {}) {
      const reply = await http("/mcp", { method: "POST", body: JSON.stringify(message), headers: {
        "content-type": "application/json", accept: "application/json, text/event-stream",
        "mcp-protocol-version": "2025-06-18", authorization: "Bearer " + token, ...headers } });
      seen.push(JSON.stringify(reply.headers) + reply.text);
      return reply;
    }
    const call = async (method, params = {}) => {
      const sent = ++id, reply = await send({ jsonrpc: "2.0", id: sent, method, params });
      assert.equal(reply.status, 200, reply.text);
      const body = reply.headers["content-type"].startsWith("text/event-stream")
        ? JSON.parse(reply.text.match(/^data: ?(.*)$/m)[1]) : reply.json();
      assert.equal(body.jsonrpc, "2.0");
      assert.equal(body.id, sent);
      return body;
    };
    return { token, seen, send, call,
      tool: (name, args = {}) => call("tools/call", { name, arguments: args }),
      tools: async () => (await call("tools/list")).result.tools };
  }
  return { ...service, resource, issuer, meta, form, register, begin, page, visit, hidden, submit, location,
    consent, exchange, connected, client };
}

const failed = body => !!body.error || body.result?.isError === true;
const writes = tool => tool.annotations?.readOnlyHint !== true;
test("discovery names one server, S256 and the two scopes, and /mcp takes no other credential", async t => {
  const { http, signIn, resource, issuer, meta, client, register } = await remote(t);
  assert.equal(resource.resource, origin + "/mcp");
  assert.equal(issuer, origin);
  assert.equal(meta.issuer, issuer);
  assert.deepEqual([...resource.scopes_supported].sort(), ["project:edit", "project:read"]);
  assert.deepEqual(meta.code_challenge_methods_supported, ["S256"]);
  assert.deepEqual(meta.response_types_supported, ["code"]);
  for (const key of ["authorization_endpoint", "token_endpoint", "registration_endpoint", "revocation_endpoint"])
    assert.equal(new URL(meta[key]).origin, origin, key);
  const user = await signIn("one@example.org");
  await user.save(0, "Alpha", [track("Kick", 11)]);
  const session = user.cookie.slice(user.cookie.indexOf("=") + 1);
  for (const token of ["", "wrong", session, decodeURIComponent(session)]) {
    const reply = await client(token).send({ jsonrpc: "2.0", id: 1, method: "tools/list" }, { cookie: user.cookie });
    assert.equal(reply.status, 401);
    assert.match(reply.headers["www-authenticate"], /resource_metadata=/);
  }
  // A Host header from the network must not move the advertised addresses.
  const moved = await http("/.well-known/oauth-protected-resource/mcp", { headers: {
    host: "evil.example", "x-forwarded-host": "evil.example", "x-forwarded-proto": "http" } });
  assert.doesNotMatch(moved.text, /evil\.example/);
  for (const redirect of ["https://evil.example/callback", "http://claude.ai/api/mcp/auth_callback",
    "https://claude.ai.evil.example/api/mcp/auth_callback", "http://127.0.0.1.evil.example/callback",
    "javascript:alert(1)", claude + "#fragment"]) {
    const reply = await register(redirect);
    assert.equal(reply.status, 400, redirect);
  }
});

test("consent needs the signed-in owner, a same-site form and an exact client", async t => {
  const { signIn, begin, page, consent, submit, hidden, http, location } = await remote(t);
  const a = await signIn("one@example.org"), b = await signIn("two@example.org");
  await a.save(0, "Alpha <b>&\"", [track("Kick", 11)]);
  await b.save(0, "Beta", [track("Pad", 22)]);
  await b.save(1, "Beta two", [track("Pad", 33)]);
  const flow = await begin(both);
  const shown = await page(a, flow);
  const policy = shown.headers["content-security-policy"];
  assert.match(policy, /frame-ancestors 'none'/);
  // Chrome applies form-action to the redirect after a form post as well.
  const targets = policy.match(/form-action ([^;]+)/)?.[1] ?? "";
  assert.match(targets, /'self'/);
  assert.ok(targets.includes(new URL(claude).origin), "form-action must allow the client callback: " + targets);
  assert.equal(shown.headers["cache-control"], "no-store");
  assert.ok(shown.text.includes("Alpha &lt;b&gt;&amp;"));
  assert.doesNotMatch(shown.text, /Alpha <b>|Beta/);
  assert.ok(!shown.text.includes(a.cookie.split("=")[1]));

  const csrf = hidden(shown.text, "csrf"), fields = { csrf, slot: 0, decision: "allow" };
  const refused = async (reply, why) => {
    assert.equal(reply.status, 403, why);
    assert.equal(location(reply), undefined, why);
  };
  await refused(await submit(a, "/oauth/consent", fields, { origin: "https://evil.example", "sec-fetch-site": "cross-site" }), "origin");
  await refused(await submit({ cookie: "" }, "/oauth/consent", fields), "signed out");
  await refused(await submit(b, "/oauth/consent", fields), "another session");
  await refused(await submit(a, "/oauth/consent", { ...fields, csrf: "" }), "no csrf");
  const third = await consent(a, await begin(both), { slot: 1 });
  assert.equal(third.code ?? null, null, "a slot the owner does not have");
  const used = await consent(a, await begin());
  assert.ok(used.code, "a browser can approve: " + used.reply.status);
  await refused(await submit(a, "/oauth/consent", { csrf: used.csrf, slot: 0, decision: "allow" }), "used form");
  const denied = await consent(a, await begin(), { decision: "deny" });
  assert.equal(denied.code ?? null, null);

  for (const [changes, why] of [[{ code_challenge_method: "plain" }, "plain"], [{ code_challenge: "" }, "no PKCE"],
    [{ resource: "https://evil.example/mcp" }, "resource"], [{ response_type: "token" }, "implicit"],
    [{ redirect_uri: "https://evil.example/" }, "redirect"], [{ client_id: "unknown" }, "client"]]) {
    const bad = await begin(basic, changes);
    const reply = await http(bad.url, { headers: { cookie: a.cookie, "sec-fetch-site": "same-origin" } });
    assert.equal(hidden(reply.text, "csrf"), undefined, why);
    assert.equal(location(reply)?.searchParams.get("code") ?? null, null, why);
    if (["redirect", "client"].includes(why)) assert.equal(location(reply), undefined, why);
  }
});

test("a code works once, for its own client, verifier and redirect", async t => {
  const { signIn, begin, consent, exchange, connected, client, issuer } = await remote(t);
  const user = await signIn("one@example.org");
  await user.save(0, "Alpha", [track("Kick", 11)]);
  for (const redirect of [claude, codex]) {
    const flow = await begin(basic, {}, redirect), { target, code, reply } = await consent(user, flow);
    assert.equal(reply.status, 303);
    assert.equal(target.origin + target.pathname, redirect);
    assert.equal(target.searchParams.get("state"), flow.state);
    if (target.searchParams.has("iss")) assert.equal(target.searchParams.get("iss"), issuer);
    assert.ok(code);
  }
  const other = await begin();
  for (const changes of [{ code_verifier: randomBytes(32).toString("base64url") }, { code_verifier: "" },
    { redirect_uri: codex }, { client_id: other.client }, { resource: "https://evil.example/mcp" }]) {
    const flow = await begin(), { code } = await consent(user, flow);
    const reply = await exchange(flow, code, changes);
    assert.equal(reply.status, 400, JSON.stringify(changes));
    assert.equal(reply.json().access_token, undefined);
  }
  const flow = await begin(), { code } = await consent(user, flow);
  const race = await Promise.all([exchange(flow, code), exchange(flow, code)]);
  assert.deepEqual(race.map(reply => reply.status).sort(), [200, 400]);
  const issued = race.find(reply => reply.status === 200), tokens = issued.json();
  assert.equal(issued.headers["cache-control"], "no-store");
  assert.equal(tokens.token_type.toLowerCase(), "bearer");
  assert.ok(tokens.expires_in > 0 && tokens.expires_in <= 86400);
  assert.equal(tokens.scope, basic);
  assert.equal((await exchange(flow, code)).status, 400);
  // Asking for edit is not enough: the person has to tick it.
  const asked = await begin(both), plain = await consent(user, asked);
  assert.equal((await exchange(asked, plain.code)).json().scope, basic);
  // Ticking it cannot widen a request that never asked.
  const narrow = await begin(basic), widened = await consent(user, narrow, { edit: 1 });
  if (widened.code) assert.equal((await exchange(narrow, widened.code)).json().scope, basic);
  assert.ok((await client((await connected(user)).token).tools()).length);
});

test("a read grant initializes, lists and reads one project without audio or credentials", async t => {
  const { signIn, connected, projects } = await remote(t);
  const a = await signIn("one@example.org"), b = await signIn("two@example.org");
  const revision = await a.save(0, "Alpha", [track("Kick", 11), track("Bass", 12)]);
  await a.save(1, "Alpha other", [track("Hidden", 13)]);
  await b.save(0, "Beta", [track("Pad", 22)]);
  const mcp = await connected(a);
  const hello = (await mcp.call("initialize", { protocolVersion: "2025-06-18", capabilities: {},
    clientInfo: { name: "synthetic", version: "1" } })).result;
  assert.equal(hello.protocolVersion, "2025-06-18");
  assert.ok(hello.capabilities.tools && hello.serverInfo.name);
  const ready = await mcp.send({ jsonrpc: "2.0", method: "notifications/initialized" });
  assert.deepEqual([ready.status, ready.text], [202, ""]);
  assert.ok((await mcp.call("ping")).result);

  const tools = await mcp.tools();
  assert.ok(tools.length);
  for (const tool of tools) {
    assert.equal(tool.inputSchema.type, "object", tool.name);
    assert.doesNotMatch(tool.name, /delete|shell|exec|file|download|audio|render|generate|purchase/i);
  }
  let read = "";
  for (const tool of tools.filter(tool => !writes(tool))) {
    const body = await mcp.tool(tool.name);
    assert.ok(!failed(body), tool.name + " " + JSON.stringify(body));
    read += JSON.stringify(body.result);
  }
  for (const expected of ["Alpha", "Kick", "Bass"]) assert.ok(read.includes(expected), expected);
  // The editor is hidden from a read grant, and naming it anyway is refused.
  assert.deepEqual(tools.filter(writes), []);
  const forbidden = await mcp.send({ jsonrpc: "2.0", id: 1, method: "tools/call", params: {
    name: "project_set_mix", arguments: { revision, changes: [{ track: 0, gain: 0.5 }] } } });
  assert.equal(forbidden.status, 403);
  assert.match(forbidden.headers["www-authenticate"], /error="insufficient_scope".*project:edit/);
  assert.equal((await a.load(0)).revision, revision, "a read grant changes nothing");

  assert.ok(failed(await mcp.tool("no_such_tool")));
  assert.ok((await mcp.call("no/such/method").catch(() => ({ error: true }))).error);
  const foreign = await mcp.send({ jsonrpc: "2.0", id: 1, method: "tools/list" }, { origin: "https://evil.example" });
  assert.equal(foreign.status, 403);
  const malformed = await mcp.send(null);
  assert.ok(malformed.status >= 400 && malformed.status < 500);

  const secrets = [mcp.token, mcp.tokens.refresh_token, mcp.code, a.email, b.email, a.owner, b.owner,
    a.cookie.split("=")[1], "Hidden", "Alpha other", "Beta", "Pad",
    ...[11, 12, 13, 22].map(seed => sound(seed).slice(400, 440))].filter(Boolean);
  for (const reply of mcp.seen) for (const secret of secrets)
    assert.ok(!reply.includes(secret), "leaked " + secret.slice(0, 12));
  assert.equal(db ? await projects.countDocuments() : projects.rows.size, 3);
});

test("an edit grant changes only the mix, survives its own edits and rejects stale revisions", async t => {
  const { signIn, connected } = await remote(t);
  const a = await signIn("one@example.org"), b = await signIn("two@example.org");
  const first = await a.save(0, "Alpha", [track("Kick", 11), track("Bass", 12)]);
  await a.save(1, "Alpha other", [track("Other", 13)]);
  await b.save(0, "Beta", [track("Pad", 22)]);
  const before = await a.load(0), others = [await a.load(1), await b.load(0)];
  const mcp = await connected(a, { edit: true });
  assert.equal(mcp.tokens.scope.split(" ").sort().join(" "), "project:edit project:read");
  const editors = (await mcp.tools()).filter(writes);
  assert.deepEqual(editors.map(tool => tool.name), ["project_set_mix"]);
  const edit = (revision, change, extra = {}) => mcp.tool("project_set_mix",
    { revision, changes: [{ track: 0, ...change }], ...extra });

  for (const gain of [-1, 1.6, "0.5", null]) assert.ok(failed(await edit(first, { gain })), String(gain));
  for (const extra of [{ owner: b.owner }, { slot: 1 }]) assert.ok(failed(await edit(first, { gain: 0.5 }, extra)));
  assert.ok(failed(await edit(first, { audio: sound(99) })));
  assertSameMix(await a.load(0), before, "rejected edit keeps mix");

  const changed = await edit(first, { gain: 0.5 });
  assert.ok(!failed(changed), JSON.stringify(changed));
  const after = await a.load(0);
  assert.notEqual(after.revision, first);
  const expectedTracks = before.tracks.map((row, i) => i ? row : { ...row, gain: 0.5 });
  assert.equal(after.tracks.length, expectedTracks.length);
  for (let i = 0; i < expectedTracks.length; i++) assertSameTrack(after.tracks[i], expectedTracks[i], "after.tracks[" + i + "]");
  assert.equal(after.name, before.name);
  assert.ok(failed(await edit(first, { gain: 0.7 })), "stale revision");
  assert.equal((await a.load(0)).tracks[0].gain, 0.5);

  // The grant follows its own edit, and only one of two racing edits lands.
  const race = await Promise.all([edit(after.revision, { gain: 0.6 }), edit(after.revision, { gain: 0.8 })]);
  assert.equal(race.filter(body => !failed(body)).length, 1);
  assertSameMix(await a.load(1), others[0], "other slot");
  assertSameMix(await b.load(0), others[1], "other owner");
  assert.ok(!mcp.seen.some(reply => reply.includes(sound(11).slice(400, 440)) || reply.includes(mcp.token)));
});

test("revocation, disconnect, sign-out and replacing the project each end access", async t => {
  const { signIn, connected, form, meta, visit, hidden, submit } = await remote(t);
  const a = await signIn("one@example.org"), b = await signIn("two@example.org");
  let revision = await a.save(0, "Alpha", [track("Kick", 11)]);
  await b.save(0, "Beta", [track("Pad", 22)]);
  const alive = async mcp => (await mcp.send({ jsonrpc: "2.0", id: 1, method: "tools/list" })).status;
  const bystander = await connected(b);

  const revoked = await connected(a), kept = await connected(a);
  assert.equal(await alive(revoked), 200);
  const revoke = () => form(meta.revocation_endpoint, { token: revoked.token, client_id: revoked.flow.client });
  assert.equal((await revoke()).status, 200);
  assert.equal((await revoke()).status, 200, "revoking twice is not an error");
  assert.equal(await alive(revoked), 401);
  assert.equal(await alive(kept), 200);

  const grants = await visit(a, "/oauth/grants");
  assert.equal(grants.status, 200);
  assert.ok(!grants.text.includes(kept.token) && !grants.text.includes("Beta"));
  const fields = { csrf: hidden(grants.text, "csrf"), grant: hidden(grants.text, "grant") };
  assert.ok(fields.csrf && fields.grant);
  assert.ok((await submit(a, "/oauth/disconnect", fields, { origin: "https://evil.example" })).status >= 400);
  const theirs = await visit(b, "/oauth/grants");
  await submit(b, "/oauth/disconnect", { csrf: hidden(theirs.text, "csrf"), grant: fields.grant });
  assert.equal(await alive(kept), 200, "one account cannot disconnect another's client");
  assert.ok((await submit(a, "/oauth/disconnect", fields)).status < 400);
  assert.equal(await alive(kept), 401);

  const replaced = await connected(a, { edit: true });
  revision = await a.save(0, "Alpha", [track("Snare", 14)], revision);
  assert.equal(await alive(replaced), 401);

  const deleted = await connected(a);
  assert.equal((await a.mobile({ action: "delete", slot: 0, revision })).status, 200);
  assert.equal(await alive(deleted), 401);
  await a.save(0, "Alpha", [track("Kick", 11)]);
  assert.equal(await alive(deleted), 401, "a new project in the slot is not the approved one");

  const signedOut = await connected(a);
  assert.equal(await alive(signedOut), 200);
  await a.mobile({ action: "logout" });
  assert.equal(await alive(signedOut), 401);
  assert.equal(await alive(bystander), 200);
});
