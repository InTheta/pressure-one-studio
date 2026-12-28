// SPDX-License-Identifier: GPL-3.0-or-later
import test from "node:test";
import assert from "node:assert/strict";
import { randomBytes, generateKeyPairSync, sign } from "node:crypto";
import { once } from "node:events";
import { accounts } from "./auth.mjs";
import { accountServer } from "./server.mjs";

test("Google redirect, browser state binding and a verified provider response", async t => {
  const handle = accounts({
    secret: randomBytes(32).toString("hex"), limit: async () => true,
    google: { clientId: "fixture", clientSecret: "fixture" }, deliver: assert.fail,
  });
  const server = accountServer(handle, {});
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  t.after(() => server.close());
  const local = "http://127.0.0.1:" + server.address().port;
  const origin = "https://mobile.pressureone.app";
  const headers = { origin, "cf-connecting-ip": "192.0.2.1", "content-type": "application/json" };
  const post = (action, cookie = "") => fetch(local + "/v1/mobile", {
    method: "POST", headers: { ...headers, cookie }, body: JSON.stringify({ action }),
  });
  const { publicKey, privateKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
  const encoded = obj => Buffer.from(JSON.stringify(obj)).toString("base64url");
  const original = globalThis.fetch;
  let calls = 0;
  t.mock.method(globalThis, "fetch", async (input, init) => {
    const url = String(input.url || input);
    if (url.startsWith(local + "/")) return original(input, init);
    if (url === "https://www.googleapis.com/oauth2/v3/certs") {
      return Response.json({ keys: [{ ...publicKey.export({ format: "jwk" }), kid: "fixture", alg: "RS256" }] });
    }
    assert.equal(url, "https://oauth2.googleapis.com/token");
    calls++;
    const now = Math.floor(Date.now() / 1000);
    const claims = { iss: "https://accounts.google.com", sub: "123456", aud: "fixture", iat: now,
      exp: now + 600, name: "Artist", email: "artist@example.org", hd: "example.org", email_verified: true };
    const body = encoded({ alg: "RS256", kid: "fixture" }) + "." + encoded(claims);
    const id_token = body + "." + sign("sha256", Buffer.from(body), privateKey).toString("base64url");
    return Response.json({ id_token, token_type: "Bearer", access_token: "fixture", expires_in: 600 });
  });
  const start = await post("google");
  assert.equal(start.status, 200);
  const url = new URL((await start.json()).url);
  assert.equal(url.origin, "https://accounts.google.com");
  assert.equal(url.searchParams.get("redirect_uri"), origin + "/api/auth/callback/google");
  assert.equal(url.searchParams.get("code_challenge_method"), "S256");
  const cookie = start.headers.get("set-cookie").split(";")[0];
  assert.match(cookie, /^__Host-pressure-google-state=/);
  const callback = stateCookie => fetch(local + "/api/auth/callback/google?code=fixture&state=" +
    encodeURIComponent(url.searchParams.get("state")), { redirect: "manual", headers: { ...headers, cookie: stateCookie } });
  assert.equal((await callback("")).headers.get("location"), "/?login=failed");
  assert.equal(calls, 0);
  const result = await callback(cookie);
  assert.equal(result.headers.get("location"), "/?login=google");
  const landing = await fetch(local + result.headers.get("location"));
  assert.equal(landing.status, 200);
  assert.match(landing.headers.get("content-security-policy"), /connect-src 'self' https:\/\/openrouter\.ai/);
  assert.match(await landing.text(), /id="signin"/);
  assert.equal((await fetch(local + "/?login=failed")).status, 200);
  const session = result.headers.get("set-cookie").split(";")[0];
  assert.match(session, /^__Host-pressure-mobile=/);
  assert.equal((await (await post("status", session)).json()).email, "artist@example.org");
  assert.equal((await callback(cookie)).headers.get("location"), "/?login=failed");
  assert.equal(calls, 1);
});
