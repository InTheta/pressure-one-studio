// SPDX-License-Identifier: GPL-3.0-or-later
import test from "node:test";
import assert from "node:assert/strict";
import { randomBytes, createHash } from "node:crypto";
import { once } from "node:events";
import { spawn } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { request } from "node:http";
import { createServer } from "node:net";
import { MongoClient, ObjectId } from "mongodb";
import { mongodbAdapter } from "@better-auth/mongo-adapter";
import { accounts } from "./auth.mjs";
import { accountServer } from "./server.mjs";
import { desktopStorage } from "./desktop.mjs";
import { assertSameBytes } from "./audio-assert.mjs";

async function port() {
  const server = createServer().listen(0, "127.0.0.1");
  await once(server, "listening");
  const number = server.address().port;
  await new Promise(resolve => server.close(resolve));
  return number;
}
test("native cloud copies are private, immutable and verified", { skip: !process.env.MONGOD }, async t => {
  const dbpath = await mkdtemp(join(tmpdir(), "pressure-test-"));
  const dbport = await port();
  const child = spawn(process.env.MONGOD, ["--dbpath", dbpath, "--bind_ip", "127.0.0.1",
    "--port", String(dbport), "--logpath", join(dbpath, "test.log")], { windowsHide: true });
  const exited = once(child, "exit");
  const uri = "mongodb://127.0.0.1:" + dbport;
  const mongo = new MongoClient(uri, { serverSelectionTimeoutMS: 60000 });
  t.after(async () => {
    await mongo.close();
    // A failed initial connection leaves its client closed. Use a fresh client
    // and check the temporary directory before stopping this fixture.
    if (child.exitCode === null && child.signalCode === null) {
      const admin = new MongoClient(uri, { serverSelectionTimeoutMS: 30000 });
      try {
        const db = admin.db("admin");
        const opts = await db.command({ getCmdLineOpts: 1 });
        assert.equal(opts.parsed.storage.dbPath, dbpath);
        await db.command({ shutdown: 1 }).catch(() => {});
      } finally {
        await admin.close();
      }
    }
    await exited;
    await rm(dbpath, { recursive: true, force: true });
  });
  await mongo.connect();
  const db = mongo.db("fixture");
  const codes = new Map();
  const handle = accounts({ database: mongodbAdapter(db, { transaction: false }),
    secret: randomBytes(32).toString("hex"), limit: async () => true,
    deliver: async (email, code) => codes.set(email, code) });
  const server = accountServer(handle, undefined, undefined, undefined, await desktopStorage(db));
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  t.after(() => server.close());
  const base = "http://127.0.0.1:" + server.address().port + "/v1/";
  const edge = { "cf-connecting-ip": "192.0.2.1" };
  async function account(body, token) {
    const response = await fetch(base + "account", {
      method: "POST", headers: { ...edge, "content-type": "application/json",
        ...(token && { authorization: "Bearer " + token }) }, body: JSON.stringify(body),
    });
    return response.json();
  }
  async function login(email) {
    await account({ action: "request", email });
    const { token } = await account({ action: "verify", email, code: codes.get(email) });
    assert.ok(token);
    return { ...edge, authorization: "Bearer " + token };
  }
  const alice = await login("first@example.org");
  const bob = await login("second@example.org");
  const list = headers => fetch(base + "desktop/projects", { headers });
  assert.equal((await list(edge)).status, 401);
  assert.equal((await list({ ...alice, cookie: "session=x" })).status, 400);
  assert.equal((await list({ ...alice, origin: "https://mobile.pressureone.app" })).status, 400);
  assert.equal((await list({ ...alice, authorization: "Bearer fake" })).status, 401);

  const name = "Étude 01";
  const body = randomBytes(700000);
  const sha256 = createHash("sha256").update(body).digest("hex");
  const save = (extra = {}) => fetch(base + "desktop/save", {
    method: "POST", body, headers: { ...alice, "content-type": "application/octet-stream",
      "x-project-name": Buffer.from(name).toString("base64"), "x-project-sha256": sha256, ...extra },
  });
  const oversized = request(base + "desktop/save", { method: "POST", headers: {
    ...alice, "content-type": "application/octet-stream", "content-length": 256 * 1024 * 1024 + 1,
    "x-project-name": Buffer.from(name).toString("base64"), "x-project-sha256": sha256,
  } });
  const rejected = once(oversized, "response");
  oversized.flushHeaders();
  const [response] = await rejected;
  oversized.destroy();
  assert.equal(response.statusCode, 413);
  assert.equal((await save({ "x-project-name": "L2E=" })).status, 400);
  assert.equal((await save({ "x-project-sha256": "0".repeat(64) })).status, 422);
  assert.equal(await db.collection("desktopArchives.chunks").countDocuments(), 0);
  assert.equal(await db.collection("desktopArchives.files").countDocuments(), 0);
  const first = await save();
  assert.equal(first.status, 201);
  const { project } = await first.json();
  assert.match(project.id, /^[0-9a-f]{24}$/);
  assert.equal(project.name, name);
  assert.equal(project.bytes, body.length);
  assert.equal(project.sha256, sha256);
  const second = (await (await save()).json()).project;
  assert.notEqual(second.id, project.id);
  const saved = await (await list(alice)).json(), other = await (await list(bob)).json();
  assert.deepEqual(saved.projects, [second, project]);
  assert.deepEqual(other.projects, []);
  assert.equal(saved.quota.usedBytes, 2 * body.length);
  assert.equal(saved.quota.pendingBytes, 0);
  assert.equal(other.quota.usedBytes, 0);
  assert.equal(other.quota.tier, "standard");
  const get = headers => fetch(base + "desktop/projects/" + project.id, { headers });
  assert.equal((await get(bob)).status, 404);
  const restored = await get(alice);
  assert.equal(restored.headers.get("cache-control"), "no-store");
  assert.equal(restored.headers.get("x-project-sha256"), sha256);
  assertSameBytes(Buffer.from(await restored.arrayBuffer()), body, "restored project archive");

  await db.collection("desktopArchives.chunks").updateOne(
    { files_id: new ObjectId(project.id), n: 0 }, { $set: { data: Buffer.alloc(255 * 1024) } });
  await assert.rejects(async () => (await get(alice)).arrayBuffer());
  await db.collection("desktopCatalog").updateOne({}, { $set: { storageTier: "expanded" }, $push: { projects: { $each: Array(97).fill(project) } } });
  const concurrent = await Promise.all([save(), save()]);
  assert.deepEqual(concurrent.map(r => r.status).sort(), [201, 409]);
  await account({ action: "logout" }, alice.authorization.slice(7));
  assert.equal((await list(alice)).status, 401);
});
