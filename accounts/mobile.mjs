// SPDX-License-Identifier: GPL-3.0-or-later
import { validateMaster } from "./render.mjs";
import { Binary } from "mongodb";
import { createHash, randomUUID } from "node:crypto";
import { inspectAudio, validateClips, secondsLimit, budget, trackLimit } from "../site/mobile/wav.mjs";
import { validateReturns, validateSends } from "../site/mobile/returns.mjs";

const cookie = "__Host-pressure-mobile";
const validName = s => typeof s === "string" && s.trim() && s.length <= 80;
const validSlot = slot => Number.isInteger(slot) && slot >= 0 && slot < 8;

export function validate({ name, tracks, master, returns, tempo }, forStorage = false) {
  if (!validName(name) || !Array.isArray(tracks) || !tracks.length || tracks.length > trackLimit) throw Error();
  if (tempo !== undefined && !(Number.isFinite(tempo) && tempo >= 20 && tempo <= 400)) throw Error();
  const buses = returns === undefined ? undefined : validateReturns(returns);
  let remaining = budget, seconds = 0;
  return { name, ...(tempo === undefined ? {} : { tempo }), ...(buses ? { returns: buses } : {}),
    ...(master===undefined?{}:{master:validateMaster(master,tracks.length)}), tracks: tracks.map(({ name, gain, mute, solo, audio, audioSha256, clips, sends }) => {
    // Only Mongo returns Binary. An HTTP JSON object cannot supply a BSON instance.
    const stored = audio instanceof Binary;
    if (!validName(name) || !Number.isFinite(gain) || gain < 0 || gain > 1.5 ||
        typeof mute !== "boolean" || typeof solo !== "boolean" || (!stored && typeof audio !== "string")) throw Error();
    const bytes = stored ? audio.value() : Buffer.from(audio, "base64");
    remaining -= bytes.length;
    if (remaining < 0 || (!stored && bytes.toString("base64") !== audio)) throw Error();
    if (stored) audio = audio.toString("base64");
    const { frames, rate } = inspectAudio(bytes);
    seconds += frames / rate;
    if (seconds > secondsLimit) throw Error();
    const track = { name, gain, mute, solo, audio: forStorage ? new Binary(bytes) : audio };
    // Never trust a digest from a client. Older saved tracks have no digest
    // until their next save. The field stays out of browser and desktop JSON.
    if (forStorage || audioSha256 !== undefined) {
      const hash = createHash("sha256").update(bytes).digest("hex");
      if (forStorage) track.audioSha256 = hash;
      else if (audioSha256 !== hash) throw Error("audio integrity");
    }
    if (clips !== undefined) track.clips = validateClips(clips, frames / rate);
    if (sends !== undefined) track.sends = validateSends(sends, buses?.length);
    return track;
  }) };
}

function sessionCookies(value) {
  return [cookie + "=" + value +
    "; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=" + (value ? 2592000 : 0),
    "__Host-pressure-logout=; Path=/; Secure; SameSite=Strict; Max-Age=0"];
}

// Keep the framework's signed state host-only across the provider redirect.
const stateName = "__Host-pressure-google-state=";
const internalState = "__Secure-pressure-google-state=";
export async function googleCallback(req, res, handle) {
  const state = req.headers.cookie?.split(/; */).find(c => c.startsWith(stateName));
  if (state && handle.googleCallback) {
    const response = await handle.googleCallback(req.url.slice(req.url.indexOf("?") + 1), state.replace(stateName, internalState));
    const token = response.headers.get("set-auth-token");
    if (token && response.headers.get("location") === "https://mobile.pressureone.app/") {
      res.setHeader("Set-Cookie", [...sessionCookies(token),
        stateName + "; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age=0"]);
      return res.writeHead(303, { location: "/?login=google" }).end();
    }
  }
  return res.writeHead(303, { location: "/?login=failed" }).end();
}

import { browserAgent, desktopAgent } from "./paired.mjs";

export async function mobile(req, res, handle, projects, origin, ip, createAvailable, suno, render, splice, mcp = false) {
  const reply = (status, data = {}) => res.writeHead(status).end(JSON.stringify(data));
  const save = req.url === "/v1/mobile/save";
  if ((!save && req.url !== "/v1/mobile") || req.method !== "POST" ||
      req.headers.origin !== origin || req.headers["content-type"] !== "application/json" ||
      (req.headers["sec-fetch-site"] && req.headers["sec-fetch-site"] !== "same-origin")) return reply(403);
  const cookies = req.headers.cookie?.split(/; */) || [];
  const token = cookies.find(s => s.startsWith(cookie + "="))?.slice(cookie.length + 1);
  // A locally requested sign-out must survive a failed request and reload.
  // Only a fresh verification or a response clearing the session resets it.
  const signingOut = cookies.includes("__Host-pressure-logout=1");
  const set = value => res.setHeader("Set-Cookie", sessionCookies(value));
  const session = () => signingOut ? {} : handle({ action: "status", token }, ip, true);
  // A failed identity refresh must withhold data, without misreporting a revoked login.
  let authFailure = 401;
  const authorized = async () => {
    const result = await session();
    authFailure = result.error === "limit" ? 429 : result.error === "offline" ? 503 : 401;
    return result.owner && result.owner === req.headers["x-pressure-owner"] && result.expires > Date.now();
  };
  if (save && !await authorized()) return reply(authFailure);
  const chunks = [];
  let size = 0;
  for await (const chunk of req) {
    size += chunk.length;
    if (size > (save ? 14 * 1024 * 1024 : 64 * 1024)) return reply(413);
    chunks.push(chunk);
  }
  let body;
  try { body = JSON.parse(Buffer.concat(chunks).toString()); } catch { return reply(400); }
  if (!body || typeof body !== "object") return reply(400);
  const { action, email, code, slot, revision } = body;
  // Only text drafts and paired agent envelopes can exceed 2 KiB.
  if (!save && !["agentSubmit","agentComplete","agentPair","sunoReview"].includes(action) && size > 2048) return reply(413);
  if (!save && ["agentPair","agentPoll","agentLeave","agentClaim","agentComplete","agentDecline"].includes(action))
    return reply(200, desktopAgent(body));
  if (!save && action === "options") return reply(200, { google: !!handle.googleStart, create: createAvailable, ...(mcp ? { mcp: true } : {}) });
  if (!save && action === "google" && handle.googleStart) {
    const result = await handle.googleStart(ip);
    if (!result) return reply(429);
    const state = result.headers.getSetCookie().find(c => c.startsWith(internalState));
    const { url } = await result.json();
    if (!state || !url || new URL(url).origin !== "https://accounts.google.com") return reply(503);
    res.setHeader("Set-Cookie", state.replace(internalState, stateName));
    return reply(200, { url });
  }
  if (!save && ["request", "verify", "logout", "password", "forgot", "reset"].includes(action)) {
    if (action === "logout") {
      browserAgent(token, 0, {action:"agentDisconnect"});
      set("");
      if (splice) await splice(token, null, 0, { action });
      if (suno) await suno(token, null, 0, { action });
    }
    const result = await handle({ action, email, code, token, password: body.password }, ip, true);
    if (result.token) set(result.token);
    return result.error ? reply(result.error === "limit" ? 429 : 400, { error: result.error }) : reply(200);
  }
  const identity = await session();
  if (identity.error === "limit") return reply(429);
  if (identity.error === "offline") return reply(503);
  const { owner, expires } = identity;
  if (!owner || !(expires > Date.now())) return reply(401);
  if (!save && action === "status") return reply(200, render && await render.allowed(owner) ? { ...identity, nativeRender: true } : identity);
  if (owner !== req.headers["x-pressure-owner"]) return reply(401);
  if (!save && typeof action === "string" && action.startsWith("agent"))
    return reply(200, browserAgent(token, expires, body));
  if (!save && ["spliceStart", "spliceFinish", "spliceStatus", "spliceDisconnect"].includes(action)) {
    if (!splice) return action === "spliceStatus" ? reply(200, { available: false }) : reply(404);
    const result = await splice(token, owner, expires, body);
    if (!await authorized()) {
      if (authFailure === 401) await splice(token, null, 0, { action: "logout" });
      return reply(authFailure);
    }
    return reply(result.error ? 400 : 200, result);
  }
  if (!save && ["sunoStatus", "sunoStart", "sunoFinish", "sunoLibrary", "sunoDisconnect",
    "sunoImport", "sunoCapabilities", "sunoInfo", "sunoStems", "sunoReview", "sunoCommit"].includes(action)) {
    if (!suno) return action === "sunoStatus" ? reply(200, { available: false }) : reply(404);
    const result = await suno(token, owner, expires, body, authorized);
    if (!await authorized()) return reply(authFailure);
    return reply(result.error ? 400 : 200, result);
  }
  if (!save && ["profile", "confirmAddress", "newAddress", "replaceAddress"].includes(action)) {
    const result = await handle({ action, token, code, name: body.name,
      email: action === "confirmAddress" ? identity.email : email }, ip, true);
    return result.error ? reply(result.error === "limit" ? 429 : 400, { error: result.error }) : reply(200);
  }
  // Fixed slots enforce a per-user quota even under concurrent inserts.
  const id = slot => owner + "/" + slot;
  if (!save && action === "list") {
    const rows = await projects.find({ owner, _id: { $in: Array.from({length: 8}, (_, i) => id(i)) } },
      { projection: { _id: 0, name: 1, slot: 1, revision: 1, tempo: 1 } }).sort({ slot: 1 }).toArray();
    if (!await authorized()) return reply(authFailure);
    return reply(200, rows);
  }
  if (!validSlot(slot)) return reply(400);
  const key = { _id: id(slot), owner };
  if (!save && action === "load") {
    const row = await projects.findOne(key, { projection: { _id: 0, owner: 0, mcpLineage: 0 } });
    if (!row) return reply(404);
    if (!await authorized()) return reply(authFailure);
    let mix;
    try { mix = validate(row); } catch { return reply(422); }
    return reply(200, { ...mix, slot, revision: row.revision });
  }
  if (typeof revision !== "string" || revision.length > 36) return reply(400);
  if (!save && action === "render") {
    if (!render || !await render.allowed(owner)) return reply(404);
    if (!revision) return reply(400);
    const snapshot = { ...key, revision };
    const row = await projects.findOne(snapshot);
    if (!row) return reply(409);
    const format = body.format ?? "wav";
    if (!["wav","flac"].includes(format)) return reply(400);
    let wav;
    try { const valid=validate(row); wav = await render.run(valid.tracks,valid.master,format,valid.returns,valid.tempo); } catch { return reply(503); }
    if (!wav) return reply(429);
    if (!await authorized()) return reply(authFailure);
    if (!await render.allowed(owner)) return reply(401);
    if (!await projects.findOne(snapshot, { projection: { _id: 1 } })) return reply(409);
    return res.writeHead(200, { "content-type": "audio/"+format, "content-length": wav.length,
      "content-disposition": `attachment; filename="Pressure One.${format}"` }).end(wav);
  }
  if (!save && action === "delete") {
    const result = await projects.deleteOne({ ...key, revision });
    return reply(result.deletedCount ? 200 : 409);
  }
  if (!save || action !== "save") return reply(400);
  let project;
  try { project = validate(body, true); } catch { return reply(400); }
  const next = randomUUID();
  const row = { ...key, ...project, slot, revision: next };
  if (!revision) {
    try { await projects.insertOne(row); }
    catch (e) { if (e.code === 11000) return reply(409); throw e; }
  } else if (!(await projects.replaceOne({ ...key, revision }, row)).matchedCount) return reply(409);
  return reply(200, { revision: next });
}
