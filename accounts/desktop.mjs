// SPDX-License-Identifier: GPL-3.0-or-later
import { createHash } from "node:crypto";
import { pipeline } from "node:stream/promises";
import { GridFSBucket, ObjectId } from "mongodb";

const maxBytes = 256 * 1024 * 1024;
const bucketName = "desktopArchives";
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
async function* verified(source, project) {
  const hash = createHash("sha256");
  let last, bytes = 0;
  for await (const chunk of source) {
    bytes += chunk.length;
    if (bytes > project.bytes) throw Error("Invalid length");
    hash.update(chunk);
    if (last) yield last;
    last = chunk;
  }
  if (bytes !== project.bytes || hash.digest("hex") !== project.sha256) throw Error("Invalid archive");
  yield last;
}

export async function desktopStorage(db) {
  const bucket = new GridFSBucket(db, { bucketName });
  const catalog = db.collection("desktopCatalog");
  // A reservation must still be pending to enter cleanup. An ambiguous Mongo
  // acknowledgement after publication must never delete a committed copy.
  async function discard(owner, id) {
    await catalog.updateOne({ _id: owner, pending: id }, {
      $pull: { pending: id }, $push: { deleting: id },
    });
    const filter = { _id: owner, deleting: id };
    if (!(await catalog.findOne(filter))) return;
    await db.collection(bucketName + ".files").deleteOne({ _id: id });
    await db.collection(bucketName + ".chunks").deleteMany({ files_id: id });
    await catalog.updateOne(filter, { $pull: { deleting: id } });
  }
  // Recover interrupted transfers, including a process exit during cleanup.
  const cutoff = ObjectId.createFromTime(Math.floor(Date.now() / 1000) - 3600);
  for await (const row of catalog.find({ $or: [{ pending: { $lt: cutoff } }, { "deleting.0": { $exists: true } }] })) {
    for (const id of row.deleting || []) await discard(row._id, id);
    for (const id of row.pending) if (id.getTimestamp() < cutoff.getTimestamp()) await discard(row._id, id);
  }

  async function save(req, res, owner) {
    const info = metadata(req.headers);
    const bytes = Number(req.headers["content-length"]);
    if (!info || req.headers["content-type"] !== "application/octet-stream" ||
        req.headers["content-encoding"] || !Number.isSafeInteger(bytes) || bytes <= 0)
      return fail(res, 400, "invalid");
    if (bytes > maxBytes) return fail(res, 413, "too_large");
    const id = new ObjectId();
    await catalog.updateOne({ _id: owner }, { $setOnInsert: { pending: [], projects: [] } }, { upsert: true });
    const reserved = await catalog.updateOne({
      _id: owner, $expr: { $lt: [{ $add: [{ $size: "$projects" }, { $size: "$pending" }] }, 100] },
    }, { $push: { pending: id } });
    if (!reserved.modifiedCount) return fail(res, 409, "quota");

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
      const project = { ...info, id: id.toHexString(), bytes, createdAt: new Date().toISOString() };
      const saved = await catalog.updateOne({ _id: owner, pending: id }, {
        $pull: { pending: id }, $push: { projects: { $each: [project], $position: 0 } },
      });
      if (!saved.modifiedCount) throw Error("Reservation lost");
      res.writeHead(201).end(JSON.stringify({ project }));
    } catch (error) {
      await discard(owner, id);
      throw error;
    }
  }

  return async (req, res, handle, ip) => {
    if (["origin", "cookie", "sec-fetch-site"].some(name => name in req.headers))
      return fail(res, 400, "invalid");
    const token = req.headers.authorization?.match(/^Bearer (\S{1,1024})$/)?.[1];
    if (!token) return fail(res, 401, "expired");
    const { owner, error } = await handle({ action: "status", token }, ip, true);
    if (error === "offline") return fail(res, 503, "offline");
    if (error === "limit") return fail(res, 429, "limit");
    if (typeof owner !== "string" || !owner) return fail(res, 401, "expired");
    if (req.method === "POST" && req.url === "/v1/desktop/save") return save(req, res, owner);
    if (req.method !== "GET") return fail(res, 400, "invalid");
    const { projects = [] } = await catalog.findOne({ _id: owner }) || {};
    if (req.url === "/v1/desktop/projects") return res.end(JSON.stringify({ projects }));
    const id = req.url.match(/^\/v1\/desktop\/projects\/([a-f0-9]{24})$/)?.[1];
    const project = projects.find(p => p.id === id);
    if (!project) return fail(res, 404, "missing");
    res.writeHead(200, {
      "content-type": "application/octet-stream", "content-length": project.bytes,
      "x-project-sha256": project.sha256, "content-disposition": "attachment",
    });
    await pipeline(bucket.openDownloadStream(new ObjectId(id)), source => verified(source, project), res);
  };
}
