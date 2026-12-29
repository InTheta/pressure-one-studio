// SPDX-License-Identifier: GPL-3.0-or-later
import { existsSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { fileURLToPath } from "node:url";
import { isIP } from "node:net";
import { MongoClient } from "mongodb";
import { mongodbAdapter } from "@better-auth/mongo-adapter";
import { spliceSessions } from "./splice.mjs";
import { nativeRenderer } from "./render.mjs";
import { mobile, googleCallback } from "./mobile.mjs";
import { clientMetadata, sunoSessions } from "./suno.mjs";
import { desktopStorage } from "./desktop.mjs";
import { accounts } from "./auth.mjs";
import { createMcpOAuth } from "./mcp-oauth.mjs";
import { serveMcp } from "./mcp-tools.mjs";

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
  const optional = name => read(name).catch(e => {
    if (e.code !== "ENOENT") throw e;
    return "";
  });
  const clientId = await optional("google-client-id");
  const clientSecret = await optional("google-client-secret");
  if (!!clientId !== !!clientSecret) throw Error("Incomplete Google configuration");
  const handle = accounts({
    google: clientId ? { clientId, clientSecret } : undefined,
    database: mongodbAdapter(db, { transaction: false }), secret,
    limit: rateLimiter(limits, async batch_input => post(
      new URL("/v1/transit/hmac/pressure-one/sha2-256", vault),
      { "X-Vault-Token": await read("vault-token") }, { batch_input },
    )),
    async deliver(email, otp, type) {
      const purpose = { "forget-password": "password reset", "change-email": "new email",
        "email-verification": "email verification" }[type] || "sign-in";
      await post("https://api.resend.com/emails", { Authorization: "Bearer " + await read("resend-key") }, {
        from: "Pressure One <hello@pressureone.app>", to: [email], subject: "Your Pressure One " + purpose + " code",
        text: "Your Pressure One " + purpose + " code is " + otp + ". It expires in five minutes. Never share it. If you did not request it, ignore this email.",
      });
    },
  });
  // Dedicated loopback ports allow a new release to be checked before switching traffic.
  const port = process.env.PRESSURE_ACCOUNT_PORT || "8789";
  if (!["8789", "8790", "8791", "8792", "8793", "8794", "8795", "8796", "8797"].includes(port)) throw Error("Invalid account port");
  const origin = "https://mobile.pressureone.app";
  const suno = process.env.PRESSURE_SUNO_ENABLED === "1" ? sunoSessions(origin) : undefined;
  const desktop = process.env.PRESSURE_DESKTOP_CLOUD_ENABLED === "1" ? await desktopStorage(db, { periodicCleanup: true }) : undefined;
  const render = process.env.PRESSURE_NATIVE_RENDER === "1" ? {
    run: nativeRenderer("/ipc/render.sock"),
    allowed: async owner => !!await db.collection("renderAccess").findOne({
      _id: owner, expiresAt: { $gt: new Date() },
    }, { projection: { _id: 1 } }),
  } : undefined;
  accountServer(handle, db.collection("mobileProjects"), origin, suno, desktop, render, spliceSessions(origin),
    { mcp: process.env.PRESSURE_MCP_ENABLED === "1" }).listen(Number(port), "127.0.0.1");
}

const assets = new Map([
  ["/native-copies.mjs", ["native-copies.mjs","text/javascript"]],
  ["/connect-callback.mjs", ["connect-callback.mjs","text/javascript"]],
  ["/assistant.mjs", ["assistant.mjs", "text/javascript"]],
  ["/arrange.css", ["arrange.css", "text/css"]],
  ["/timeline.mjs", ["timeline.mjs", "text/javascript"]],
  ["/timeline.css", ["timeline.css", "text/css"]],
  ["/returns.mjs", ["returns.mjs", "text/javascript"]],
  ["/returns.css", ["returns.css", "text/css"]],
  ["/midi.mjs", ["midi.mjs", "text/javascript"]],
  ["/midi-editor.mjs", ["midi-editor.mjs", "text/javascript"]],
  ["/midi.css", ["midi.css", "text/css"]],
  ["/suno.mjs", ["suno.mjs", "text/javascript"]],
  ["/suno-callback.mjs", ["suno-callback.mjs", "text/javascript"]],
  ["/brand.css", ["brand.css", "text/css"]],
  ["/manrope.woff2", ["../manrope.woff2", "font/woff2"]],
  ["/Manrope-LICENSE.txt", ["../Manrope-LICENSE.txt", "text/plain; charset=utf-8"]],
  ["/", ["index.html", "text/html; charset=utf-8"]],
  ["/agent-handoff.mjs", ["agent-handoff.mjs","text/javascript"]],
  ["/suno-actions.mjs", ["suno-actions.mjs","text/javascript"]],
  ["/analysis.mjs", ["analysis.mjs","text/javascript"]],
  ["/video.mjs", ["video.mjs","text/javascript"]],
  ["/create.mjs", ["create.mjs", "text/javascript"]],
  ["/create.css", ["create.css", "text/css"]],
  ["/arrange.mjs", ["arrange.mjs", "text/javascript"]],
  ["/app.mjs", ["app.mjs", "text/javascript"]],
  ["/effects.mjs", ["effects.mjs", "text/javascript"]],
  ["/wav.mjs", ["wav.mjs", "text/javascript"]],
  ["/sw.js", ["sw.js", "text/javascript"]],
  ["/mobile.css", ["mobile.css", "text/css"]],
  ["/app.webmanifest", ["app.webmanifest", "application/manifest+json"]],
  ["/icon-192.png", ["icon-192.png", "image/png"]],
  ["/icon-512.png", ["icon-512.png", "image/png"]],
]);

export function accountServer(handle, projects, origin = "https://mobile.pressureone.app", suno, desktop, render, splice, { mcp = false } = {}) {
  const oauth = mcp === true && projects ? createMcpOAuth({ origin, projects, handle }) : null;
  const registrationBudget = new Map();
  function admitRegistration(ip) {
    const now = Date.now();
    for (const [key, bucket] of registrationBudget) if (now >= bucket.until) registrationBudget.delete(key);
    if (!registrationBudget.has(ip)) {
      if (registrationBudget.size >= 4096) return false;
      registrationBudget.set(ip, { count: 0, until: now + 300000 });
    }
    return ++registrationBudget.get(ip).count <= 30;
  }
  const createAvailable = ["create.mjs", "create.css"].every(file =>
    existsSync(new URL("../site/mobile/" + file, import.meta.url)));
  return createServer({ requestTimeout: 60000 }, async (req, res) => {
    res.setHeader("cache-control", "no-store");
    res.setHeader("X-Content-Type-Options", "nosniff");
    res.setHeader("Referrer-Policy", "no-referrer");
    const route = ["/?login=google", "/?login=failed"].includes(req.url) ? "/" : req.url;
    res.setHeader("Content-Security-Policy", "default-src 'self'; media-src 'self' blob:; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; form-action 'none'" +
      (route === "/" ? "; connect-src 'self' https://openrouter.ai" : ""));
    if (suno && req.method === "GET" && ["/suno-import-client.json","/suno-studio-client.json"].includes(route))
      return res.writeHead(200, { "content-type":"application/json" }).end(JSON.stringify(clientMetadata(origin,route==="/suno-studio-client.json",true)));
    if (suno && req.method === "GET" && route === "/suno-actions-client.json")
      return res.writeHead(200, { "content-type":"application/json" }).end(JSON.stringify(clientMetadata(origin,true)));
    if (suno && req.method === "GET" && route === "/suno-client.json")
      return res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify(clientMetadata(origin)));
    if (suno && req.method === "GET" && route.startsWith("/api/auth/callback/suno?")) {
      res.setHeader("Cross-Origin-Opener-Policy", "same-origin");
      return res.writeHead(200, { "content-type": "text/html; charset=utf-8" }).end(
        '<!doctype html><html lang="en"><meta name="viewport" content="width=device-width, initial-scale=1">' +
        '<title>Pressure One &middot; Suno</title><p role="status">Checking Suno connection...</p>' +
        '<script type="module" src="/suno-callback.mjs"></script></html>');
    }
    if (projects && req.method === "GET" && /^\/api\/auth\/callback\/(splice|openrouter)\?/.test(route)) {
      res.setHeader("Cross-Origin-Opener-Policy", "same-origin");
      return res.writeHead(200, {"content-type":"text/html; charset=utf-8"}).end(
        '<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">' +
        '<title>Pressure One</title><p role="status">Checking connection…</p><script type="module" src="/connect-callback.mjs"></script></html>');
    }
    const asset = assets.get(route);
    if (projects && asset && (req.method === "GET" || req.method === "HEAD")) {
      try {
        const bytes = await readFile(new URL("../site/mobile/" + asset[0], import.meta.url));
        return res.writeHead(200, { "content-type": asset[1] }).end(bytes);
      } catch { return res.writeHead(404).end(); }
    }
    res.setHeader("content-type", "application/json");
    const ip = req.headers["cf-connecting-ip"];
    // Keep the MCP bearer boundary separate from browser cookies and desktop accounts.
    // The reverse proxy only forwards these exact paths to the loopback listener.
    if (route === "/mcp" || route.startsWith("/mcp?") || route.startsWith("/oauth/") || route.startsWith("/.well-known/")) {
      if (!oauth || !isIP(ip)) return res.writeHead(404).end("{}");
      if (route.length > 8192) return res.writeHead(414).end("{}");
      if (["authorization","origin","content-type","cf-connecting-ip"].some(k => req.headersDistinct[k]?.length > 1))
        return res.writeHead(400).end("{}");
      try {
        if (route === "/oauth/connect.css" && ["GET", "HEAD"].includes(req.method)) {
          const css = await readFile(new URL("./mcp-connect.css", import.meta.url));
          return res.writeHead(200, { "content-type": "text/css; charset=utf-8" }).end(css);
        }
        if (route === "/oauth/register" && req.method === "POST" && !admitRegistration(ip))
          return res.writeHead(429, { "Retry-After": "300" }).end('{"error":"temporarily_unavailable"}');
        if (route === "/mcp") {
          if (req.headers.origin !== undefined && req.headers.origin !== origin)
            return res.writeHead(403).end("{}");
          return await serveMcp(req, res, { origin, projects, authorize: oauth.authorize });
        }
        if (route.startsWith("/oauth/")) {
          res.setHeader("Content-Security-Policy", "default-src 'none'; style-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'");
          res.setHeader("X-Frame-Options", "DENY");
        }
        if (await oauth.route(req, res, ip)) return;
        return res.writeHead(404).end("{}");
      } catch {
        if (res.headersSent || res.destroyed) return res.destroy();
        return res.writeHead(503).end('{"error":"temporarily_unavailable"}');
      }
    }
    if (projects && isIP(ip) && req.method === "GET" && req.url.startsWith("/api/auth/callback/google?")) {
      return googleCallback(req, res, handle).catch(() => res.writeHead(303, { location: "/?login=failed" }).end());
    }
    const browserArchive = /^\/v1\/mobile\/(?:projects|uploads)(?:\/|$)/.test(route);
    if (projects && !browserArchive && isIP(ip) && req.url?.startsWith("/v1/mobile")) {
      return mobile(req, res, handle, projects, origin, ip, createAvailable, suno, render, splice, !!oauth).catch(() => res.writeHead(503).end("{}"));
    }
    if (desktop && isIP(ip) && (browserArchive || route.startsWith("/v1/desktop/"))) {
      if (["authorization","origin","cookie","x-pressure-owner","content-type","sec-fetch-site"].some(k => req.headersDistinct[k]?.length > 1))
        return res.writeHead(400).end("{}");
      try {
        return await desktop(req, res, handle, ip, browserArchive ? origin : undefined);
      } catch {
        if (res.headersSent || res.destroyed) return res.destroy();
        return res.writeHead(503).end('{"error":"offline"}');
      }
    }
    if (req.url !== "/v1/account" || req.method !== "POST" || !isIP(ip) ||
        "origin" in req.headers || "cookie" in req.headers || req.headers["content-type"]?.split(";")[0] !== "application/json") {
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
