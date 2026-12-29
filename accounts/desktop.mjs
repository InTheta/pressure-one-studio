// SPDX-License-Identifier: GPL-3.0-or-later
import { createHash, randomUUID } from "node:crypto";
import { chunkUploads } from "./archive.mjs";
import { validate } from "./mobile.mjs";
import { budget, inspectAudio } from "../site/mobile/wav.mjs";
import { pipeline } from "node:stream/promises";
import { GridFSBucket, ObjectId } from "mongodb";

const maxBytes = 256 * 1024 * 1024;
const bucketName = "desktopArchives";
// Only an operator can grant a higher allowance on the owner document.
// Keep the admission check and reservation in the same atomic MongoDB update.
const GiB = 1024 ** 3;
const tiers = {
  standard: { copies: 8, storage: GiB, pending: 2, single: 192 * 1024 * 1024 },
  expanded: { copies: 100, storage: 10 * GiB, pending: 4, single: maxBytes },
};
function allowance(field) {
  return { $cond: [{ $eq: ["$storageTier", "expanded"] }, tiers.expanded[field], tiers.standard[field]] };
}
function quota(row) {
  const tier = row.storageTier === "expanded" ? "expanded" : "standard";
  const { copies: maxCopies, storage, single: maxProjectBytes } = tiers[tier];
  const pending = row.pending ?? [];
  return { tier, maxCopies, maxBytes: storage, maxProjectBytes, pendingCount: pending.length,
    pendingBytes: pending.reduce((n,id) => n + (row.reservedBytes?.[id.toHexString()] ?? maxBytes), 0),
    usedBytes: (row.projects ?? []).reduce((n,p) => n + p.bytes, 0) };
}
function admission(bytes) {
  const pending = { $size: "$pending" };
  const reservations = { $objectToArray: { $ifNull: ["$reservedBytes", {}] } };
  // Older servers may have left reservations without a size. Count each at
  // the largest possible size until it finishes or the stale sweep releases it.
  const unknown = { $max: [0, { $subtract: [pending, { $size: reservations }] }] };
  const total = { $add: [
    bytes, { $sum: "$projects.bytes" }, { $multiply: [unknown, maxBytes] },
    { $sum: { $map: { input: reservations, as: "r", in: "$$r.v" } } },
  ] };
  return { $and: [
    { $lte: [bytes, allowance("single")] },
    { $lt: [pending, allowance("pending")] },
    { $lt: [{ $add: [{ $size: "$projects" }, pending] }, allowance("copies")] },
    { $lte: [total, allowance("storage")] },
  ] };
}
const fail = (res, status, error) => res.writeHead(status).end(JSON.stringify({ error }));

function metadata(headers) {
  const encoded = headers["x-project-name"];
  const sha256 = headers["x-project-sha256"];
  if (!encoded || encoded.length > 340 || !/^[0-9a-f]{64}$/.test(sha256)) return;
  const name = Buffer.from(encoded, "base64").toString("utf8");
  if (Buffer.from(name).toString("base64") !== encoded || !name.trim() ||
      /[\p{Cc}\p{Cf}/\\]/u.test(name)) return;
  return { name, sha256 };
}

// Keep the last chunk until integrity is confirmed. A corrupt stream can never
// complete a Content-Length response, even when only the last byte is wrong.
async function* verified(source, project, authorized) {
  const hash = createHash("sha256");
  let last, bytes = 0, checked = Date.now();
  for await (const chunk of source) {
    if (Date.now()-checked >= 5000) {
      if (!await authorized()) throw Error("Session expired");
      checked = Date.now();
    }
    bytes += chunk.length;
    if (bytes > project.bytes) throw Error("Invalid length");
    hash.update(chunk);
    if (last) yield last;
    last = chunk;
  }
  if (bytes !== project.bytes || hash.digest("hex") !== project.sha256) throw Error("Invalid archive");
  if (!await authorized()) throw Error("Session expired");
  yield last;
}

// What a desktop arrangement needs from a saved revision, without its audio. Anything the desktop
// does not rebuild is named, including fields a later web editor adds that this service cannot read.
const known = (value, keys) => Object.keys(value).every(key => keys.includes(key));
function arrangement(row) {
  const { name, tracks, master = {}, returns = [] } = validate(row);
  const { chain = [], sidechain, ...devices } = row.master ?? {};
  const complete = known(row, ["_id", "owner", "slot", "revision", "mcpLineage", "name", "tempo", "tracks", "master", "returns"]) &&
    row.tracks.every(track => known(track, ["name", "gain", "mute", "solo", "audio", "audioSha256", "clips", "sends"]) &&
      (track.clips ?? []).every(clip => known(clip, ["start", "offset", "length"])));
  return {
    name, ...(row.tempo >= 20 && row.tempo <= 400 ? { tempo: row.tempo } : {}),
    // Keep the legacy notices for clients that cannot rebuild routing.
    ...(row.master || row.returns ? { routing: { master, returns, sends: tracks.map(t => t.sends ?? null) } } : {}),
    unsupported: [
      ...(chain.length || Object.keys(devices).length ? ["master"] : []),
      ...(sidechain ? ["sidechain"] : []),
      ...(row.returns?.length ? ["returns"] : []),
      ...(complete ? [] : ["other"]),
    ],
    tracks: tracks.map(({ name, gain, mute, solo, audio, clips }) => {
      const { frames, rate } = inspectAudio(Buffer.from(audio, "base64"));
      const seconds = frames / rate;
      return { name, gain, mute, solo, seconds, clips: clips ?? [{ start: 0, offset: 0, length: seconds }] };
    }),
  };
}
// Use the web editor's collection, validator and unique slot keys. Never overwrite
// a mix, including when a web save wins a race for the same slot.
async function mixes(req, res, projects, owner, authorized) {
  const base = "/v1/desktop/mixes";
  const id = slot => owner + "/" + slot;
  const hash = audio => createHash("sha256").update(audio).digest("hex");
  if (req.method === "POST" && req.url === base) {
    const info = metadata(req.headers);
    const size = Number(req.headers["content-length"]);
    const multi = req.headers["content-type"] === "application/vnd.pressure.mp3-stems";
    if (!info || !Number.isSafeInteger(size) || size <= 0 || req.headers["content-encoding"] ||
        (!multi && req.headers["content-type"] !== "audio/mpeg")) return fail(res, 400, "invalid");
    if (size > budget) return fail(res, 413, "too_large");
    const chunks = [];
    let count = 0;
    for await (const part of req) {
      if ((count += part.length) > size) return fail(res, 413, "too_large");
      chunks.push(part);
    }
    const bytes = Buffer.concat(chunks);
    if (count !== size || hash(bytes) !== info.sha256) return fail(res, 422, "digest");
    let mix;
    try {
      // Only bare MP3 frames, never ID3 artwork, comments or user metadata.
      const tracks = [];
      let offset = 0;
      while (offset < size) {
        if (tracks.length >= 8) throw Error();
        const length = multi ? bytes.readUInt32LE(offset) : size;
        if (multi) offset += 4;
        if (!length || offset + length > size) throw Error();
        const part = bytes.subarray(offset, offset + length);
        const parsed = inspectAudio(part);
        if (!parsed.mp3 || parsed.start || parsed.end !== length) throw Error();
        tracks.push({name: multi ? "Stem " + (tracks.length + 1) : "Stereo mix",
          gain:1, mute:false, solo:false, audio:part.toString("base64")});
        offset += length;
      }
      if (multi && tracks.length < 2) throw Error();
      mix = validate({ name:info.name, tracks }, true);
    } catch { return fail(res, 400, "invalid"); }
    const occupied = new Set((await projects.find({ owner }, { projection: { slot: 1 } }).toArray())
      .map(row => row.slot));
    const revision = randomUUID();
    for (let slot = 0; slot < 8; slot++) {
      if (occupied.has(slot)) continue;
      if (!await authorized()) return;
      try {
        await projects.insertOne({ _id: id(slot), owner, slot, revision, ...mix });
        return res.writeHead(201).end(JSON.stringify({ slot, revision, sha256: info.sha256 }));
      } catch (e) { if (e.code !== 11000) throw e; }
    }
    return fail(res, 409, "quota");
  }
  if (req.method !== "GET") return fail(res, 400, "invalid");
  if (req.url === base) {
    const rows = await projects.find({ owner, _id: { $in: Array.from({length: 8}, (_, i) => id(i)) } },
      { projection: { _id: 0, name: 1, slot: 1, revision: 1, "tracks.name": 1 } }).sort({ slot: 1 }).toArray();
    if (!await authorized()) return;
    return res.end(JSON.stringify({ mixes: rows }));
  }
  const match = req.url.match(/^\/v1\/desktop\/mixes\/([0-7])\/([a-f0-9-]{36})(?:\/([0-7]))?$/);
  if (!match) return fail(res, 404, "missing");
  const [, slot, revision, index] = match;
  const row = await projects.findOne({ _id: id(slot), owner, revision });
  if (!await authorized()) return;
  if (!row || (index && !row.tracks?.[index])) return fail(res, 404, "missing");
  if (!index) {
    let mix;
    try { mix = arrangement(row); } catch { return fail(res, 422, "unsupported"); }
    return res.end(JSON.stringify(mix));
  }
  let bytes;
  try { bytes = Buffer.from(validate(row).tracks[index].audio, "base64"); }
  catch { return fail(res, 422, "unsupported"); }
  res.writeHead(200, { "content-type": inspectAudio(bytes).mp3 ? "audio/mpeg" : bytes[0] === 102 ? "audio/flac" : "audio/wav",
    "content-length": bytes.length, "x-project-sha256": hash(bytes), "content-disposition": "attachment" });
  res.end(bytes);
}

export async function desktopStorage(db, { periodicCleanup = false } = {}) {
  const bucket = new GridFSBucket(db, { bucketName });
  const catalog = db.collection("desktopCatalog");
  // A reservation must still be pending to enter cleanup. An ambiguous Mongo
  // acknowledgement after publication must never delete a committed copy.
  async function discard(owner, id) {
    await catalog.updateOne({ _id: owner, pending: id }, {
      $pull: { pending: id }, $unset: { ["uploads."+id.toHexString()]: "", ["reservedBytes."+id.toHexString()]: "" }, $push: { deleting: id },
    });
    const filter = { _id: owner, deleting: id };
    if (!(await catalog.findOne(filter))) return;
    await db.collection(bucketName + ".files").deleteOne({ _id: id });
    await db.collection(bucketName + ".chunks").deleteMany({ files_id: id });
    await catalog.updateOne(filter, { $pull: { deleting: id } });
  }
  // Recover interrupted transfers, including a process exit during cleanup.
  async function sweep() {
    const cutoff = ObjectId.createFromTime(Math.floor(Date.now() / 1000) - 3600);
    for await (const row of catalog.find({ $or: [{ pending: { $lt: cutoff } }, { "deleting.0": { $exists: true } }] })) {
      for (const id of row.deleting || []) await discard(row._id, id);
      for (const id of row.pending) if (id.getTimestamp() < cutoff.getTimestamp()) await discard(row._id, id);
    }
  }
  await sweep();
  if (periodicCleanup) setInterval(() => sweep().catch(() => console.error("Archive cleanup failed")), 600000).unref();

  async function reserve(owner, upload, bytes = upload.bytes) {
    const id = new ObjectId();
    await catalog.updateOne({ _id: owner }, { $setOnInsert: { pending: [], projects: [] } }, { upsert: true });
    const reserved = await catalog.updateOne({
      _id: owner, $expr: admission(bytes),
    }, { $push: { pending: id }, $set: {
      ["reservedBytes."+id.toHexString()]: bytes,
      ...(upload && { ["uploads."+id.toHexString()]: upload }),
    } });
    return reserved.modifiedCount ? id : null;
  }

  async function publish(owner, id, info) {
    const project = { ...info, id: id.toHexString(), createdAt: new Date().toISOString() };
    const saved = await catalog.updateOne({ _id: owner, pending: id }, {
      $pull: { pending: id }, $unset: { ["uploads."+id.toHexString()]: "", ["reservedBytes."+id.toHexString()]: "" },
      $push: { projects: { $each: [project], $position: 0 } },
    });
    if (!saved.modifiedCount) throw Error("Reservation lost");
    return project;
  }
  const uploads = chunkUploads({ db, bucketName, bucket, catalog, reserve, discard, publish, maxBytes });

  async function save(req, res, owner, authorized) {
    const info = metadata(req.headers);
    const bytes = Number(req.headers["content-length"]);
    if (!info || req.headers["content-type"] !== "application/octet-stream" ||
        req.headers["content-encoding"] || !Number.isSafeInteger(bytes) || bytes <= 0)
      return fail(res, 400, "invalid");
    if (bytes > maxBytes) return fail(res, 413, "too_large");
    const id = await reserve(owner, null, bytes);
    if (!id) return fail(res, 409, "quota");
    try {
      const hash = createHash("sha256");
      const upload = bucket.openUploadStreamWithId(id, "archive");
      let size = 0;
      async function* chunks() {
        for await (const part of req) {
          size += part.length;
          if (size > bytes) throw Error("Invalid length");
          hash.update(part);
          yield part;
        }
      }
      await pipeline(chunks(), upload);
      if (size !== bytes || hash.digest("hex") !== info.sha256) {
        await discard(owner, id);
        return fail(res, 422, "digest");
      }
      if (!await authorized()) { await discard(owner, id); return; }
      const project = await publish(owner, id, { ...info, bytes });
      res.writeHead(201).end(JSON.stringify({ project }));
    } catch (error) {
      await discard(owner, id);
      throw error;
    }
  }

  return async (req, res, handle, ip, browserOrigin) => {
    let token;
    if (browserOrigin) {
      if ("authorization" in req.headers ||
          (req.headers.origin !== browserOrigin && (req.method !== "GET" || "origin" in req.headers)) ||
          ("sec-fetch-site" in req.headers && req.headers["sec-fetch-site"] !== "same-origin"))
        return fail(res, 403, "forbidden");
      const cookies = req.headers.cookie?.split(/; */) ?? [];
      const sessions = cookies.filter(c=>c.startsWith("__Host-pressure-mobile="));
      if (sessions.length !== 1 || cookies.includes("__Host-pressure-logout=1")) return fail(res, 401, "expired");
      token = sessions[0].slice("__Host-pressure-mobile=".length);
    } else {
      if (["origin", "cookie", "sec-fetch-site"].some(name => name in req.headers))
        return fail(res, 400, "invalid");
      token = req.headers.authorization?.match(/^Bearer (\S{1,1024})$/)?.[1];
    }
    if (!token || token.length > 1024) return fail(res, 401, "expired");
    let owner;
    const authorized = async () => {
      const current = await handle({ action: "status", token }, ip, true);
      if (res.headersSent) return current.owner === owner && current.expires > Date.now();
      if (current.error === "offline") fail(res, 503, "offline");
      else if (current.error === "limit") fail(res, 429, "limit");
      else if (typeof current.owner !== "string" || !current.owner || !(current.expires > Date.now()) ||
          (owner && current.owner !== owner) || (browserOrigin && current.owner !== req.headers["x-pressure-owner"]))
        fail(res, 401, "expired");
      else { owner = current.owner; return true; }
      return false;
    };
    if (!await authorized()) return;
    const route = req.url.slice((browserOrigin ? "/v1/mobile/" : "/v1/desktop/").length);
    if (route === "uploads" || route.startsWith("uploads/")) return uploads(req, res, owner, authorized, route);
    if (!browserOrigin && route.startsWith("mixes")) return mixes(req, res, db.collection("mobileProjects"), owner, authorized);
    if (!browserOrigin && req.method === "POST" && route === "save") return save(req, res, owner, authorized);
    if (req.method !== "GET") return fail(res, 400, "invalid");
    const row = await catalog.findOne({ _id: owner }, {
      projection: { projects: 1, pending: 1, reservedBytes: 1, storageTier: 1 },
    }) || {};
    const projects = row.projects ?? [];
    if (!await authorized()) return;
    if (route === "projects") return res.end(JSON.stringify({ projects, quota: quota(row) }));
    const id = route.match(/^projects\/([a-f0-9]{24})$/)?.[1];
    const project = projects.find(p => p.id === id);
    if (!project) return fail(res, 404, "missing");
    res.writeHead(200, {
      "content-type": "application/octet-stream", "content-length": project.bytes,
      "x-project-sha256": project.sha256, "content-disposition": "attachment",
    });
    await pipeline(bucket.openDownloadStream(new ObjectId(id)), source => verified(source, project, authorized), res);
  };
}
