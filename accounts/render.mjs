// SPDX-License-Identifier: GPL-3.0-or-later
// Runs in the account service. Only saved revisions go to the private socket.
import { request } from "node:http";

export function nativeRenderer(socketPath) {
  let busy = false;
  return async tracks => {
    if (busy) return null;
    busy = true;
    try {
      const payload = JSON.stringify({ tracks: tracks.map(({ audio, gain, mute, solo, clips }) =>
        ({ audio, gain, mute, solo, clips })) });
      return await new Promise((resolve, reject) => {
        const req = request({ socketPath, method: "POST", path: "/render", agent: false,
          signal: AbortSignal.timeout(45000), headers: { "content-length": Buffer.byteLength(payload) } }, res => {
          const chunks = [];
          let size = 0;
          res.on("error", reject);
          res.on("data", part => {
            size += part.length;
            if (size > 69120044) res.destroy(Error("output limit"));
            else chunks.push(part);
          });
          res.on("end", () => {
            const data = Buffer.concat(chunks);
            if (res.statusCode !== 200 || data.length < 48 || data.toString("ascii", 0, 4) !== "RIFF" ||
                data.toString("ascii", 8, 12) !== "WAVE" || data.readUInt32LE(4) !== size - 8 ||
                data.readUInt32LE(24) !== 48000 || data.readUInt16LE(22) !== 2 ||
                data.readUInt16LE(34) !== 16) return reject(Error("invalid render"));
            resolve(data);
          });
        });
        req.on("error", reject);
        req.end(payload);
      });
    } finally { busy = false; }
  };
}
