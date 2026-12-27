// SPDX-License-Identifier: GPL-3.0-or-later
import test from "node:test";
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { accounts } from "./auth.mjs";

test("verified signup, returning sign-in, replay rejection and revocation", async () => {
  const email = "artist@example.org";
  let code;
  const handle = accounts({
    secret: randomBytes(32).toString("hex"),
    deliver: async (to, otp) => { assert.equal(to, email); code = otp; },
    limit: async () => true,
  });
  for (let i = 0; i < 2; i++) {
    assert.deepEqual(await handle({ action: "request", email }), { ok: true });
    assert.match(code, /^\d{8}$/);
    const verify = { action: "verify", email, code };
    assert.equal((await handle({ ...verify, code: code === "00000000" ? "11111111" : "00000000" })).error, "code");
    const { token } = await handle(verify);
    assert.ok(token);
    assert.equal((await handle(verify)).error, "code");
    assert.deepEqual(await handle({ action: "status", token }), { email });
    assert.deepEqual(await handle({ action: "logout", token }), { ok: true });
    assert.equal((await handle({ action: "status", token })).error, "expired");
  }
});
test("throttled, invalid and unknown requests cannot send", async () => {
  const handle = accounts({ secret: randomBytes(32).toString("hex"), limit: async () => false, deliver: assert.fail });
  assert.equal((await handle({ action: "request", email: "a@example.org" })).error, "limit");
  assert.equal((await handle({ action: "request", email: "bad" })).error, "email");
  assert.equal((await handle({ action: "export" })).error, "invalid");
});
import { accountServer } from "./server.mjs";

test("HTTP boundary rejects browser requests and accepts only header credentials", async t => {
  const seen = [];
  const server = accountServer(async (request, ip) => { seen.push({request, ip}); return { ok: true }; });
  await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
  t.after(() => server.close());
  const submit = headers => fetch("http://127.0.0.1:" + server.address().port + "/v1/account", {
    method: "POST", headers: { "content-type": "application/json", ...headers },
    body: JSON.stringify({ action: "status", token: "ignored", project: "private" }),
  });
  const edge = { "cf-connecting-ip": "192.0.2.1" };
  assert.equal((await submit({})).status, 400);
  assert.equal((await submit({...edge, origin: "https://example.org"})).status, 400);
  const response = await submit({...edge, authorization: "Bearer opaque"});
  assert.equal(response.status, 200);
  assert.equal(response.headers.get("cache-control"), "no-store");
  assert.equal(seen.length, 1);
  assert.equal(seen[0].request.token, "opaque");
  assert.ok(!("project" in seen[0].request));
});

test("one code cannot establish two concurrent desktop sessions", async () => {
  let code;
  const email = "producer@example.org";
  const handle = accounts({
    secret: randomBytes(32).toString("hex"),
    deliver: async (_, otp) => { code = otp; },
    limit: async () => true,
  });
  await handle({ action: "request", email });
  const request = { action: "verify", email, code };
  const results = await Promise.all([handle(request), handle(request)]);
  assert.equal(results.filter(r => !!r.token).length, 1);
});

test("delivery failure returns no code and no session", async () => {
  const handle = accounts({
    secret: randomBytes(32).toString("hex"),
    deliver: async () => { throw Error("mailer unavailable"); },
    limit: async () => true,
  });
  const reply = await handle({ action: "request", email: "jam@example.org" });
  assert.deepEqual(reply, { error: "offline" });
});
