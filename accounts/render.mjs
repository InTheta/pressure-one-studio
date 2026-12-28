// SPDX-License-Identifier: GPL-3.0-or-later
// Runs in the account service. Only saved revisions go to the private socket.
import { effects } from "../site/mobile/effects.mjs";
import { inspectAudio } from "../site/mobile/wav.mjs";
import { request } from "node:http";

const controls = {
  imager: {width:[0,2]},
  maximizer: {threshold:[-18,-1], ceiling:[-3,-0.1]},
  sidechain: {source:[0,7], target:[0,7], threshold:[-48,-6]},
};
const record = value => value !== null && typeof value === "object" && !Array.isArray(value);

export function validateMaster(master, count) {
  if (!record(master)) throw Error("master");
  const result = {};
  for (const [id, settings] of Object.entries(master)) {
    if (id === "chain") {
      if (!Array.isArray(settings) || settings.length > 12) throw Error("chain");
      result.chain = settings.map(insert => {
        if (!record(insert) || Object.keys(insert).length !== 3 || typeof insert.bypass !== "boolean" ||
            !record(insert.params)) throw Error("insert");
        const device = effects.find(d => d.id === insert.id);
        if (!device) throw Error("effect");
        const params = {};
        for (const [key,value] of Object.entries(insert.params)) {
          const p = device.params.find(p => p.id === key);
          if (!p || !Number.isFinite(value) || value < p.min || value > p.max ||
              (p.integer && !Number.isInteger(value))) throw Error("effect parameter");
          params[key] = value;
        }
        return {id:device.id, params, bypass:insert.bypass};
      });
      continue;
    }
    if (!Object.hasOwn(controls,id) || !record(settings)) throw Error("device");
    const ranges = controls[id];
    if (Object.keys(settings).length !== Object.keys(ranges).length) throw Error("parameters");
    const clean = {};
    for (const [name,[min,max]] of Object.entries(ranges)) {
      const value = settings[name];
      if (!Object.hasOwn(settings,name) || !Number.isFinite(value) || value < min || value > max)
        throw Error("parameter");
      clean[name] = value;
    }
    if (id === "sidechain") {
      const {source,target} = clean;
      if (!Number.isInteger(source) || !Number.isInteger(target) || source === target ||
          source >= count || target >= count) throw Error("sidechain");
    }
    result[id] = clean;
  }
  return result;
}

export function nativeRenderer(socketPath) {
  let busy = false;
  return async (tracks, master, format = "wav") => {
    if (!["wav","flac"].includes(format)) throw Error("format");
    if (busy) return null;
    busy = true;
    try {
      const payload = JSON.stringify({ format, tracks: tracks.map(({ audio, gain, mute, solo, clips }) =>
        ({ audio, gain, mute, solo, clips })), master: master === undefined ? undefined : validateMaster(master, tracks.length) });
      return await new Promise((resolve, reject) => {
        const req = request({ socketPath, method: "POST", path: "/render", agent: false,
          signal: AbortSignal.timeout(45000), headers: { "content-length": Buffer.byteLength(payload) } }, res => {
          const chunks = [];
          let size = 0;
          res.on("error", reject);
          res.on("data", part => {
            size += part.length;
            if (size > (format === "flac" ? 110000000 : 69120044)) res.destroy(Error("output limit"));
            else chunks.push(part);
          });
          res.on("end", () => {
            const data = Buffer.concat(chunks);
            if (format === "flac") {
              try {
                const info = inspectAudio(data);
                if (res.statusCode === 200 && info.flac && info.bits === 24 && info.rate === 48000 && info.channels === 2)
                  return resolve(data);
              } catch { /* reject invalid output below */ }
              return reject(Error("invalid FLAC render"));
            }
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
