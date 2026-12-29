// SPDX-License-Identifier: GPL-3.0-or-later
// Runs in the account service. Only saved revisions go to the private socket.
import { effects } from "../site/mobile/effects.mjs";
import { validateReturns, validateSends } from "../site/mobile/returns.mjs";
import { request } from "node:http";

// The longest arrangement (secondsLimit in site/mobile/wav.mjs) and TAIL_SECONDS in
// apps/pressure-render: 48 kHz stereo.
const outputFrames = (360 + 30) * 48000;
const wavLimit = 44 + outputFrames * 4;
// 24-bit samples that do not compress, with room for frame headers.
const flacLimit = 119000000;
// The upload check stops at the arrangement limit, which a tail may pass.
function validFlac(data) {
  if (data.length < 48 || data.toString("ascii",0,4) !== "fLaC" || (data.readUInt32BE(4) & 0x7fffffff) !== 34) return false;
  const frames = (data[21] & 15) * 2 ** 32 + data.readUInt32BE(22);
  return data.readUInt32BE(18) >>> 12 === 48000 && ((data[20] >> 1) & 7) === 1 &&
    ((data.readUInt16BE(20) >> 4) & 31) === 23 && frames > 0 && frames <= outputFrames;
}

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
        if (!record(insert) || Object.keys(insert).some(key => !["id","params","bypass","reference","modulate"].includes(key)) ||
            typeof insert.bypass !== "boolean" ||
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
        const result = {id:device.id, params, bypass:insert.bypass};
        if (Object.hasOwn(insert, "modulate")) {
          if (device.id !== "lfo" || !["balance","gain","width"].includes(insert.modulate))
            throw Error("LFO target");
          result.modulate = insert.modulate;
        }
        if (Object.hasOwn(insert, "reference")) {
          const index = insert.reference;
          if (device.id !== "match-eq" || !Number.isInteger(index) || index < 0 || index >= count)
            throw Error("Match EQ reference");
          result.reference = index;
        }
        return result;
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
  return async (tracks, master, format = "wav", returns, tempo) => {
    if (tempo !== undefined && !(Number.isFinite(tempo) && tempo >= 20 && tempo <= 400)) throw Error("tempo");
    if (!["wav","flac"].includes(format)) throw Error("format");
    if (busy) return null;
    busy = true;
    try {
      const buses = returns === undefined ? undefined : validateReturns(returns);
      const payload = JSON.stringify({ format, tempo, returns: buses, tracks: tracks.map(({ audio, gain, mute, solo, clips, sends }) =>
        ({ audio, gain, mute, solo, clips, sends: sends && validateSends(sends, buses?.length) })), master: master === undefined ? undefined : validateMaster(master, tracks.length) });
      return await new Promise((resolve, reject) => {
        const req = request({ socketPath, method: "POST", path: "/render", agent: false,
          signal: AbortSignal.timeout(47000), headers: { "content-length": Buffer.byteLength(payload) } }, res => {
          const chunks = [];
          let size = 0;
          res.on("error", reject);
          res.on("data", part => {
            size += part.length;
            if (size > (format === "flac" ? flacLimit : wavLimit)) res.destroy(Error("output limit"));
            else chunks.push(part);
          });
          res.on("end", () => {
            const data = Buffer.concat(chunks);
            if (format === "flac") {
              if (res.statusCode === 200 && validFlac(data)) return resolve(data);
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
