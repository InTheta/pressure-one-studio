// SPDX-License-Identifier: GPL-3.0-or-later
import test from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { Readable } from "node:stream";
import { createMcpOAuth } from "./mcp-oauth.mjs";

const origin = "https://mobile.pressureone.app";
const resource = origin + "/mcp";
const redirect_uri = "http://127.0.0.1:32817/callback";
const cookie = "__Host-pressure-mobile=synthetic-session";
const digest = text => createHash("sha256").update(text).digest("base64url");
const verifier = "a".repeat(64);

async function fixture() {
  const row = { _id: "owner/2", slot: 2, revision: "first", name: "<Demo>" };
  const projects = {
    find: () => ({ sort: () => ({ toArray: async () => [{ ...row }] }) }),
    findOne: async ({ owner, _id }) => owner === "owner" && row._id === _id ? row : null,
  };
  const handle = async ({ token }) => token === "synthetic-session" ?
    { owner: "owner", expires: Date.now() + 86400000 } : {};
  const oauth = createMcpOAuth({ origin, projects, handle });
  async function send(url, fields, headers = {}) {
    const json = url === "/oauth/register";
    const req = Readable.from(fields ? [json ? JSON.stringify(fields) : String(new URLSearchParams(fields))] : []);
    Object.assign(req, { url, method: fields ? "POST" : "GET", headers: {
      "content-type": json ? "application/json" : "application/x-www-form-urlencoded",
      "x-forwarded-host": "other.invalid", ...headers,
    } });
    const res = {
      headers: {},
      setHeader(name, value) { this.headers[name.toLowerCase()] = value; },
      writeHead(status, values) { this.status = status; Object.assign(this.headers, values); return this; },
      end(text) { this.text = text; },
    };
    assert.equal(await oauth.route(req, res, "127.0.0.1"), true);
    return res;
  }
  const register = uri => send("/oauth/register", { redirect_uris: [uri] });
  const { client_id } = JSON.parse((await register(redirect_uri)).text);
  const url = "/oauth/authorize?" + new URLSearchParams({ client_id, redirect_uri, response_type: "code",
    code_challenge_method: "S256", code_challenge: digest(verifier), resource, state: "one&two" });
  async function form() {
    const page = await send(url, null, { cookie });
    assert.match(page.text, /&lt;Demo&gt;/);
    assert.ok(!page.text.includes("synthetic-session"));
    return { csrf: page.text.match(/name="csrf" value="([^"]+)"/)[1], slot: 2, decision: "allow" };
  }
  const consent = fields => send("/oauth/consent", fields, { origin, cookie });
  async function code() {
    const response = await consent(await form());
    const target = new URL(response.headers.location);
    assert.equal(target.searchParams.get("iss"), origin);
    assert.equal(target.searchParams.get("state"), "one&two");
    return target.searchParams.get("code");
  }
  const redeem = code => send("/oauth/token", { client_id, redirect_uri, code, resource,
    grant_type: "authorization_code", code_verifier: verifier });
  const authorize = token => oauth.authorize({ headers: { authorization: "Bearer " + token } });
  return { row, send, register, url, form, consent, code, redeem, authorize };
}

test("registration pins exact callbacks and discovery ignores forwarded host", async () => {
  const { register, send } = await fixture();
  const meta = JSON.parse((await send("/.well-known/oauth-authorization-server")).text);
  assert.equal(meta.issuer, origin);
  assert.equal(meta.authorization_response_iss_parameter_supported, true);
  assert.equal((await register(redirect_uri + "/" + digest(resource).slice(0, 12))).status, 201);
  for (const uri of [redirect_uri + "/wrong", redirect_uri + "?x", redirect_uri + "#",
    "http://localhost:80/callback", "https://claude.ai@other.invalid/api/mcp/auth_callback"])
    assert.equal((await register(uri)).status, 400);
});

test("strict cookie continuation, explicit denial, session and revision binding", async () => {
  const { url, send, form, consent, row } = await fixture();
  const first = await send(url);
  assert.match(first.text, /Continue/);
  assert.ok(!first.text.includes("Demo"));
  assert.equal((await send(url + "&state=again")).status, 400);
  const fields = await form();
  assert.equal((await send("/oauth/consent", fields, { origin: "null", cookie })).status, 403);
  const denied = await consent({ ...fields, decision: "deny" });
  assert.equal(new URL(denied.headers.location).searchParams.get("error"), "access_denied");
  assert.equal((await consent(fields)).status, 403);
  const stale = await form();
  row.revision = "second";
  row.mcpLineage = ["first"];
  assert.equal((await consent(stale)).status, 409);
});

test("only one concurrent exchange wins and retained active checks observe revocation", async () => {
  const { code, redeem, authorize, row, send } = await fixture();
  const value = await code();
  const results = await Promise.all([redeem(value), redeem(value)]);
  assert.deepEqual(results.map(r => r.status).sort(), [200, 400]);
  const { access_token } = JSON.parse(results.find(r => r.status === 200).text);
  const grant = await authorize(access_token);
  assert.deepEqual(grant.scopes, ["project:read"]);
  row.revision = "second";
  row.mcpLineage = ["first"];
  assert.equal(await grant.active(), true);
  await send("/oauth/revoke", { token: access_token });
  assert.equal(await grant.active(), false);
});

test("a verified replay after redemption also revokes the issued bearer", async () => {
  const { code, redeem, authorize } = await fixture();
  const value = await code();
  const first = await redeem(value);
  assert.equal(first.status, 200);
  const { access_token } = JSON.parse(first.text);
  const grant = await authorize(access_token);
  assert.ok(await grant.active());
  assert.equal((await redeem(value)).status, 400);
  assert.equal(await grant.active(), false);
  assert.equal(await authorize(access_token), null);
});

test("form, authorization code and bearer all expire independently", async t => {
  t.mock.timers.enable({ apis: ["Date"], now: 1700000000000 });
  const { form, consent, code, redeem, authorize } = await fixture();
  const expired = await form();
  t.mock.timers.tick(300001);
  assert.equal((await consent(expired)).status, 403);
  const stale = await code();
  t.mock.timers.tick(60001);
  assert.equal((await redeem(stale)).status, 400);
  const token = JSON.parse((await redeem(await code())).text).access_token;
  const grant = await authorize(token);
  t.mock.timers.tick(3600001);
  assert.equal(await grant.active(), false);
  assert.equal(await authorize(token), null);
});
