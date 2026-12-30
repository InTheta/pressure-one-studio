// SPDX-License-Identifier: GPL-3.0-or-later
// A request fits through the edge and a database chunk fits inside a BSON
// document. Parts stay unpublished until the bytes have been read back and
// verified. Only one writer can advance each reservation at a time.
import { createHash } from "node:crypto";
import { ObjectId } from "mongodb";

const partSize = 16 * 1024 * 1024;
const gridSize = 1024 * 1024;
const digest = data => createHash("sha256").update(data).digest("hex");
const reply = (res, code, value) => res.writeHead(code).end(JSON.stringify(value));
const fail = (res, code, error) => reply(res, code, { error });

// A reverse proxy can stream an HTTP/2 body to us with chunked framing.
// Bound the bytes read even when the receiving hop has no Content-Length.
async function body(req, size, exact = true) {
  const data = Buffer.alloc(size);
  let received = 0;
  for await (const chunk of req) {
    if (received + chunk.length > size) throw new RangeError("Upload length");
    chunk.copy(data, received);
    received += chunk.length;
  }
  if (exact && received !== size) throw Error("Upload interrupted");
  return data.subarray(0, received);
}

export function chunkUploads({ db, bucketName, bucket, catalog, reserve, discard, publish, maxBytes }) {
  const chunks = db.collection(bucketName + ".chunks"), files = db.collection(bucketName + ".files");
  let indexed = false, active = 0;

  async function start(req, res, owner, authorized) {
    const size = Number(req.headers["content-length"] ?? 2048);
    if (size > 2048) return fail(res, 413, "too_large");
    if (req.headers["content-type"] !== "application/json" || !Number.isSafeInteger(size) || size <= 0)
      return fail(res, 400, "invalid");
    let meta;
    try { meta = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(await body(req, size, false))); }
    catch (error) {
      if (error instanceof RangeError) return fail(res, 413, "too_large");
      return fail(res, 400, "invalid");
    }
    const { name, bytes, sha256 } = meta ?? {};
    if (typeof name !== "string" || !name.trim() || Buffer.byteLength(name) > 255 ||
        /[\p{Cc}\p{Cf}\p{Cs}/\\]/u.test(name) || typeof sha256 !== "string" ||
        !/^[0-9a-f]{64}$/.test(sha256) || !Number.isSafeInteger(bytes) || bytes <= 0)
      return fail(res, 400, "invalid");
    if (bytes > maxBytes) return fail(res, 413, "too_large");
    if (!indexed) {
      // The same indexes that the MongoDB driver creates on a legacy upload.
      await files.createIndex({ filename: 1, uploadDate: 1 });
      await chunks.createIndex({ files_id: 1, n: 1 }, { unique: true });
      indexed = true;
    }
    if (!await authorized()) return;
    const id = await reserve(owner, { name, bytes, sha256, received: 0 });
    if (!id) return fail(res, 409, "quota");
    return reply(res, 201, { id: id.toHexString() });
  }

  async function receive(req, res, owner, authorized, key, index) {
    const id = new ObjectId(key), field = "uploads." + key;
    const row = await catalog.findOne({ _id: owner }, { projection: { [field]: 1, projects: 1 } });
    const upload = row?.uploads?.[key], project = row?.projects?.find(p => p.id === key);
    if (!upload && !project) return fail(res, 404, "missing");
    const { bytes } = upload ?? project;
    const offset = index * partSize, size = Math.min(partSize, bytes - offset);
    const received = upload?.received ?? bytes;
    const replay = offset + size === received && size > 0;
    if (size <= 0 || (!replay && received !== offset)) return fail(res, 409, "sequence");
    if (req.headers["content-type"] !== "application/octet-stream" ||
        Number(req.headers["content-length"] ?? size) !== size) return fail(res, 400, "length");
    let data;
    try { data = await body(req, size); }
    catch { return fail(res, 400, "length"); }
    if (!await authorized()) return;
    const hash = digest(data);
    if (replay) {
      // A lost final response can be recovered only with the identical last part.
      let last = upload?.last;
      if (project) {
        const stored = createHash("sha256");
        for await (const segment of bucket.openDownloadStream(id, { start: offset, end: bytes })) stored.update(segment);
        last = stored.digest("hex");
      }
      if (hash !== last) return fail(res, 409, "sequence");
      if (!await authorized()) return;
      return reply(res, 200, { received, ...(project && { project }) });
    }
    // Leave room for an in-flight write before the hourly stale reservation
    // sweep. A slow client must not start writing after its reservation expired.
    if (Date.now()-id.getTimestamp().getTime() >= 55*60000) return fail(res, 410, "expired");
    const claim = await catalog.updateOne({
      _id: owner, pending: id, [field+".received"]: offset, [field+".writing"]: { $ne: true },
    }, { $set: { [field+".writing"]: true } });
    if (!claim.modifiedCount) return fail(res, 409, "sequence");
    try {
      // A 16 MiB part is exactly sixteen GridFS chunks. Only the final one
      // can be shorter. The unique (files_id,n) index catches duplicate writes.
      const batch = [];
      for (let at = 0; at < size; at += gridSize)
        batch.push({ files_id: id, n: (offset + at) / gridSize, data: data.subarray(at, at + gridSize) });
      await chunks.insertMany(batch);
      const next = offset + size;
      if (next < bytes) {
        if (!await authorized()) { await discard(owner, id); return; }
        const ack = await catalog.updateOne({ _id: owner, pending: id, [field+".writing"]: true },
          { $set: { [field+".received"]: next, [field+".last"]: hash }, $unset: { [field+".writing"]: "" } });
        if (!ack.modifiedCount) throw Error("Upload reservation lost");
        return reply(res, 200, { received: next });
      }
      await files.insertOne({ _id: id, length: bytes, chunkSize: gridSize, uploadDate: new Date(), filename: "archive" });
      const check = createHash("sha256");
      let length = 0;
      for await (const segment of bucket.openDownloadStream(id)) {
        length += segment.length;
        check.update(segment);
      }
      if (length !== bytes || check.digest("hex") !== upload.sha256) {
        await discard(owner, id);
        return fail(res, 422, "digest");
      }
      if (!await authorized()) { await discard(owner, id); return; }
      const saved = await publish(owner, id, { name: upload.name, sha256: upload.sha256, bytes });
      return reply(res, 201, { received: next, project: saved });
    } catch (error) {
      await discard(owner, id);
      throw error;
    }
  }

  return async (req, res, owner, authorized, route) => {
    if (req.headers["content-encoding"]) return fail(res, 400, "invalid");
    if (route === "uploads" && req.method === "POST") return start(req, res, owner, authorized);
    const match = route.match(/^uploads\/([0-9a-f]{24})\/(0|[1-9]|1[0-5])$/);
    if (req.method !== "PUT" || !match) return fail(res, 400, "invalid");
    if (Number(req.headers["content-length"]) > partSize) return fail(res, 413, "too_large");
    if (active >= 4) return fail(res, 429, "busy");
    active++;
    try { return await receive(req, res, owner, authorized, match[1], Number(match[2])); }
    finally { active--; }
  };
}
