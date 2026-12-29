// SPDX-License-Identifier: GPL-3.0-or-later
import { test } from "node:test";
import { assertSameMix } from "./audio-assert.mjs";
import assert from "node:assert/strict";
import { Readable } from "node:stream";
import { createServer } from "node:http";
import { once } from "node:events";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { mkdtemp, rm } from "node:fs/promises";
import { mobile, validate } from "./mobile.mjs";
import { nativeRenderer } from "./render.mjs";
import { worker } from "./render-worker.mjs";
import { encode } from "../site/mobile/wav.mjs";
import { finishTail, impulse, returnTypes, tailSeconds, validateReturns, validateSends } from "../site/mobile/returns.mjs";

const pcm = (length, at) => {
  const channels = [0, 1].map(() => new Float32Array(length));
  if (at !== undefined) for (const samples of channels) samples[at] = .5;
  return { length, sampleRate: 48000, numberOfChannels: 2, getChannelData: c => channels[c] };
};
// Short, so that a failed comparison prints quickly.
const audio = Buffer.from(encode(pcm(100))).toString("base64");
const track = { name: "Drums.wav", gain: 1, mute: false, solo: false, audio };
const reverb = { type: "reverb", gain: .8, mute: false, params: { decay: 1.8, predelay: .02 } };
const delay = { type: "delay", gain: .5, mute: false, params: { time: .25, feedback: .5 } };

test("old mixes keep their exact shape and new ones keep returns, sends and tempo", () => {
  const old = { name: "Old", tracks: [track] };
  assertSameMix(validate(old), old);
  const mix = { name: "New", tempo: 92.5, returns: [reverb, delay],
    tracks: [{ ...track, sends: [.25, 1] }, track] };
  assertSameMix(validate(mix), mix);
  assertSameMix(validate(validate(mix, true)), mix);
  assertSameMix(validate({ ...mix, returns: [{ ...reverb, params: { predelay: .02, decay: 1.8 } }, delay] }), mix);
});

test("returns, sends and tempo outside their limits are refused", () => {
  const returns = value => assert.throws(() => validateReturns(value), undefined, JSON.stringify(value));
  for (const bad of [null, {}, "x", Array(5).fill(delay), [null], [{ ...delay, plugin: "path" }],
    [{ ...delay, type: "compressor" }], [{ ...delay, type: "constructor" }], [{ ...delay, gain: 1.51 }],
    [{ ...delay, gain: "1" }], [{ ...delay, gain: NaN }], [{ ...delay, mute: 0 }], [{ ...delay, params: { time: .25 } }],
    [{ ...delay, params: { time: .25, mix: 1 } }], [{ ...delay, params: { time: 2.01, feedback: .5 } }],
    [{ ...delay, params: { time: .25, feedback: .91 } }], [{ ...reverb, params: { decay: 11, predelay: .02 } }]]) returns(bad);
  for (const [sends, count] of [[null, 1], [[], 0], [[.5], 0], [[.5], undefined], [[.5], 2], [[1.01], 1], [[-.1], 1], [["1"], 1]])
    assert.throws(() => validateSends(sends, count));
  assert.throws(() => validate({ name: "Mix", tracks: [{ ...track, sends: [1] }] }));
  for (const tempo of [19.9, 401, "120", null, NaN])
    assert.throws(() => validate({ name: "Mix", tempo, tracks: [track] }));
  // The controls start inside their own limits.
  for (const [type, { params }] of Object.entries(returnTypes))
    validateReturns([{ type, gain: 1, mute: false,
      params: Object.fromEntries(Object.entries(params).map(([id, p]) => [id, p.default])) }]);
});

test("a tail lasts as long as a heard return and ends on its last sound", () => {
  const sent = [{ sends: [1] }];
  assert.equal(tailSeconds([], sent), 0);
  assert.equal(tailSeconds([delay], [{}, { sends: [0] }]), 0);
  assert.equal(tailSeconds([{ ...delay, mute: true }], sent), 0);
  assert.equal(tailSeconds([{ ...delay, gain: 0 }], sent), 0);
  assert.equal(tailSeconds([delay], sent), .25 * 17);
  assert.equal(tailSeconds([{ ...delay, params: { time: .25, feedback: 0 } }], sent), .25);
  assert.equal(tailSeconds([{ ...delay, params: { time: 2, feedback: .9 } }], sent), 30);
  assert.ok(Math.abs(tailSeconds([reverb], sent) - 2.9) < 1e-9);

  const dry = pcm(100);
  assert.equal(finishTail(dry, 100), dry);
  assert.equal(finishTail(pcm(100), 40).length, 40, "the arrangement's own silence stays");
  assert.equal(finishTail(pcm(100, 70), 40).length, 71);
  const endless = pcm(48000 * 31);
  for (const c of [0, 1]) endless.getChannelData(c).fill(.5);
  const faded = finishTail(endless, 48000).getChannelData(0);
  assert.equal(faded[48000 * 29 - 1], .5);
  assert.ok(Math.abs(faded[48000 * 30] - .25) < .001);
  assert.ok(Math.abs(faded.at(-1)) < .0001);
});

test("the browser's room has the measured decay and energy of the cloud's reverb", () => {
  // Energy of both channels from the worker's reverb for a unit click, by decay in seconds.
  for (const [decay, energy] of [[.2, .006], [.5, .0215], [1, .0598], [1.8, .1341], [3, .2499], [5, .433], [10, .832]]) {
    const channels = impulse(48000, { decay, predelay: .02 });
    const sum = from => channels.reduce((total, samples) =>
      total + samples.subarray(from).reduce((n, s) => n + s * s, 0), 0);
    assert.ok(channels[0].subarray(0, 959).every(s => s === 0), "predelay");
    const level = 10 * Math.log10(sum(0) / energy);
    assert.ok(Math.abs(level) < .75, decay + " s is " + level.toFixed(2) + " dB off");
    const half = 10 * Math.log10(sum(Math.round((.02 + decay / 2) * 48000)) / sum(0));
    assert.ok(half < -27 && half > -36, decay + " s falls " + half.toFixed(1) + " dB by half");
    assert.notDeepEqual(channels[0].subarray(960, 1000), channels[1].subarray(960, 1000));
  }
});

// The real request handler over a one-slot store.
function cloud(render) {
  let row = null;
  const projects = {
    findOne: async key => row && Object.entries(key).every(([k, v]) => row[k] === v) ?
      { ...row, tracks: row.tracks.map(track => ({ ...track })) } : null,
    insertOne: async next => { row = next; },
    replaceOne: async (key, next) => {
      if (row?.revision !== key.revision) return { matchedCount: 0 };
      row = next;
      return { matchedCount: 1 };
    },
    find: (_, { projection }) => ({ sort: () => ({ toArray: async () =>
      row ? [Object.fromEntries(Object.entries(row).filter(([k]) => projection[k]))] : [] }) }),
  };
  const origin = "https://mobile.pressureone.app";
  return async body => {
    const req = Readable.from([Buffer.from(JSON.stringify(body))]);
    Object.assign(req, { method: "POST", url: "/v1/mobile" + (body.action === "save" ? "/save" : ""), headers: {
      origin, "content-type": "application/json", "x-pressure-owner": "alice", cookie: "__Host-pressure-mobile=test" } });
    let status, data;
    const res = { setHeader() {}, writeHead(code) { status = code; return { end(value) { data = value; } }; } };
    await mobile(req, res, async () => ({ owner: "alice", expires: Date.now() + 10000 }), projects, origin,
      "127.0.0.1", false, null, render);
    return { status, data: typeof data === "string" ? JSON.parse(data) : data };
  };
}

test("save, list, reopen and cloud render keep returns, and an older client's save clears them", async () => {
  let rendered;
  const post = cloud({ allowed: async () => true, run: async (...args) => { rendered = args; return Buffer.from("wav"); } });
  const mix = { name: "Mix", tempo: 92.5, returns: [reverb, delay], tracks: [{ ...track, sends: [.25, 1] }] };
  const { data: { revision } } = await post({ action: "save", slot: 0, revision: "", ...mix });
  assert.ok(revision);
  assert.deepEqual((await post({ action: "list" })).data, [{ name: "Mix", slot: 0, revision, tempo: 92.5 }]);
  const { slot, revision: _, _id, owner, ...loaded } = (await post({ action: "load", slot: 0 })).data;
  assertSameMix(loaded, mix);
  assert.equal((await post({ action: "render", slot: 0, revision })).status, 200);
  assert.deepEqual(rendered[0][0].sends, [.25, 1]);
  assert.deepEqual(rendered[3], [reverb, delay]);
  assert.equal(rendered[4], 92.5);

  assert.equal((await post({ action: "save", slot: 0, revision, ...mix, returns: [{ ...delay, gain: 9 }] })).status, 400);
  const old = await post({ action: "save", slot: 0, revision, name: "Mix", tracks: [track] });
  assert.equal(old.status, 200);
  const reopened = (await post({ action: "load", slot: 0 })).data;
  for (const key of ["returns", "tempo"]) assert.equal(key in reopened, false, key);
  assert.equal("sends" in reopened.tracks[0], false);
});

const socketIn = dir => process.platform === "win32" ? "\\\\.\\pipe\\" + dir.split("\\").at(-1) : join(dir, "render.sock");

test("the worker's request is unchanged without returns and holds only checked fields with them", async t => {
  const dir = await mkdtemp(join(tmpdir(), "pressure-returns-"));
  const bodies = [];
  const server = createServer(async (req, res) => {
    const parts = [];
    for await (const part of req) parts.push(part);
    bodies.push(JSON.parse(Buffer.concat(parts)));
    res.writeHead(200).end(encode(pcm(100)));
  });
  server.listen(socketIn(dir));
  await once(server, "listening");
  t.after(async () => { server.close(); await rm(dir, { recursive: true, force: true }); });
  const run = nativeRenderer(socketIn(dir));
  await run([track]);
  assertSameMix(bodies[0], { format: "wav", tracks: [{ audio, gain: 1, mute: false, solo: false }] });
  await run([{ ...track, sends: [.5] }], undefined, "wav", [delay], 92.5);
  assertSameMix(bodies[1], { format: "wav", tempo: 92.5, returns: [delay],
    tracks: [{ audio, gain: 1, mute: false, solo: false, sends: [.5] }] });
  await assert.rejects(run([{ ...track, sends: [.5] }]), /sends/);
  await assert.rejects(run([track], undefined, "wav", [{ ...delay, path: "x" }]), /return/);
  for (const bad of [0, 19.9, 401, "120", null, NaN, Infinity]) {
    await assert.rejects(run([track], undefined, "wav", undefined, bad), /tempo/);
  }
  assert.equal(bodies.length, 2);
  await run([track]);
});

test("the Rust worker plays a delay return through the account service's request",
  { skip: !process.env.PRESSURE_RENDER_BIN }, async t => {
    const dir = await mkdtemp(join(tmpdir(), "pressure-returns-"));
    const server = worker(process.env.PRESSURE_RENDER_BIN);
    server.listen(socketIn(dir));
    await once(server, "listening");
    t.after(async () => { server.close(); await rm(dir, { recursive: true, force: true }); });
    const run = nativeRenderer(socketIn(dir));
    const click = { ...track, sends: [1], audio: Buffer.from(encode(pcm(48000, 4800))).toString("base64") };
    const wav = await run([click], undefined, "wav", [delay]);
    const sample = seconds => wav.readInt16LE(44 + Math.round(seconds * 48000) * 4) / 32768;
    assert.ok(Math.abs(sample(.1) - .5) < .001);
    assert.ok(Math.abs(sample(.35) - .25) < .001);
    assert.ok(Math.abs(sample(.6) - .125) < .001);
    const room = await run([click], undefined, "flac", [reverb]);
    assert.ok(room.readUInt32BE(22) > 48000 * 1.1);
  });
