// SPDX-License-Identifier: GPL-3.0-or-later
import assert from "node:assert/strict";
import { once } from "node:events";
import { spawn } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createServer } from "node:net";
import { MongoClient } from "mongodb";

export async function port() {
  const server = createServer().listen(0, "127.0.0.1");
  await once(server, "listening");
  const number = server.address().port;
  await new Promise(resolve => server.close(resolve));
  return number;
}

export async function isolatedMongo(t) {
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
  return { db, dbpath };
}
