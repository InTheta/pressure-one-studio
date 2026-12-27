// SPDX-License-Identifier: GPL-3.0-or-later
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { fileURLToPath } from "node:url";
import { isIP } from "node:net";
import { MongoClient } from "mongodb";
import { mongodbAdapter } from "@better-auth/mongo-adapter";
import { accounts } from "./auth.mjs";

const read = async name => (await readFile("/run/secrets/" + name, "utf8")).trim();
async function post(url, headers, body) {
  const result = await fetch(url, {
    method: "POST", redirect: "error", signal: AbortSignal.timeout(4000),
    headers: { ...headers, "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!result.ok) throw Error("Dependency unavailable");
  return result.json();
}

export function rateLimiter(limits, sign, now = Date.now) {
  return async (action, ip, email) => {
    const window = Math.floor(now() / 300000);
    const bucket = action + "/" + window + "/";
    const result = await sign(["ip/" + ip, "email/" + email].map(key => ({
      input: Buffer.from(bucket + key).toString("base64"),
    })));
    for (const [index, cap] of (action === "request" ? [20, 3] : [60, 10]).entries()) {
      const id = result.data.batch_results[index].hmac;
      if (!id) throw Error("Missing rate bucket");
      const row = await limits.findOneAndUpdate({ _id: id }, {
        $inc: { count: 1 }, $setOnInsert: { until: new Date((window + 2) * 300000) },
      }, { upsert: true, returnDocument: "after" });
      if (row.count > cap) return false;
    }
    return true;
  };
}

async function start() {
  const vault = new URL(process.env.VAULT_ADDR);
  if (vault.protocol !== "https:" && vault.origin !== "http://127.0.0.1:8200") throw Error("Vault TLS required");
  const client = new MongoClient(await read("mongo-uri"), { serverSelectionTimeoutMS: 3000 });
  const db = client.db("pressure_one");
  const limits = db.collection("limits");
  await Promise.all([
    limits.createIndex({ until: 1 }, { expireAfterSeconds: 0 }),
    db.collection("user").createIndex({ email: 1 }, { unique: true }),
    db.collection("session").createIndex({ token: 1 }, { unique: true }),
    ...["session", "verification"].map(name => db.collection(name).createIndex({ expiresAt: 1 }, { expireAfterSeconds: 0 })),
  ]);
  const secret = await read("auth-secret");
  if (secret.length < 32 || !(await read("resend-key"))) throw Error("Missing credentials");
  const handle = accounts({
    database: mongodbAdapter(db, { transaction: false }), secret,
    limit: rateLimiter(limits, async batch_input => post(
      new URL("/v1/transit/hmac/pressure-one/sha2-256", vault),
      { "X-Vault-Token": await read("vault-token") }, { batch_input },
    )),
    async deliver(email, otp) {
      await post("https://api.resend.com/emails", { Authorization: "Bearer " + await read("resend-key") }, {
        from: "Pressure One <hello@pressureone.app>", to: [email], subject: "Your Pressure One sign-in code",
        text: "Enter " + otp + " in Pressure One within five minutes. If you did not request this code, ignore this email.",
      });
    },
  });
  accountServer(handle).listen(8789, "127.0.0.1");
}

export function accountServer(handle) {
  return createServer({ requestTimeout: 10000 }, async (req, res) => {
    res.setHeader("cache-control", "no-store");
    res.setHeader("content-type", "application/json");
    const ip = req.headers["cf-connecting-ip"];
    if (req.url !== "/v1/account" || req.method !== "POST" || !isIP(ip) ||
        req.headers.origin || req.headers["content-type"]?.split(";")[0] !== "application/json") {
      return res.writeHead(400).end("{}");
    }
    try {
      req.setEncoding("utf8");
      let body = "";
      for await (const part of req) {
        body += part;
        if (body.length > 2048) return res.writeHead(413).end("{}");
      }
      const { action, email, code } = JSON.parse(body);
      const token = req.headers.authorization?.match(/^Bearer (\S+)$/)?.[1];
      res.end(JSON.stringify(await handle({ action, email, code, token }, ip)));
    } catch {
      res.writeHead(503).end("{}");
    }
  });
}
if (process.argv[1] === fileURLToPath(import.meta.url)) start().catch(() => { console.error("Account service failed to start"); process.exit(1); });
