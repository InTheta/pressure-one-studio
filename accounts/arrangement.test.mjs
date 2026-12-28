// SPDX-License-Identifier: GPL-3.0-or-later
import test from "node:test";
import assert from "node:assert/strict";
import { validate } from "./mobile.mjs";
import { encode } from "../site/mobile/wav.mjs";

const audio = Buffer.from(encode({ sampleRate: 48000, length: 48000,
  getChannelData: () => new Float32Array(48000) })).toString("base64");
const stem = { name: "fixture.wav", gain: 1, mute: false, solo: false, audio };
const mix = clips => validate({ name: "Mix", tracks: [{ ...stem, clips }] }).tracks[0];

test("optional clip lists are bounded and normalized at cloud save", () => {
  const a = { start: 0, offset: 0.1, length: 0.5 };
  const b = { start: 1, offset: 0, length: 1 };
  assert.deepEqual(mix(undefined), stem);
  assert.deepEqual(mix([{ ...a, ignored: true }, b]), { ...stem, clips: [a, b] });
  for (const clips of [null, [], [b, a], [a, a], [null], [{ ...a, start: NaN }],
    [{ ...a, start: -1 }], [{ ...b, start: 360 }], [{ ...a, offset: -1 }],
    [{ ...b, offset: 0.1 }], [{ ...a, length: 0 }], [{ ...a, length: "1" }],
    Array.from({length: 65}, (_, start) => ({ ...b, start }))]) assert.throws(() => mix(clips));
});

import { clipsFor, editedClips, schedule, trackEnd } from "../site/mobile/arrange.mjs";

test("split, trim, duplicate, move and delete preserve source offsets and reject overlaps", () => {
  const track = { buffer: { duration: 10 } };
  const edit = (i, action, seconds) => { track.clips = editedClips(track, i, action, seconds); };
  const original = clipsFor(track);
  edit(0, "split", 4);
  edit(1, "trimIn", 5);
  edit(1, "trimOut", 7);
  edit(0, "duplicate");
  assert.deepEqual(track.clips, [
    {start: 0, offset: 0, length: 4},
    {start: 4, offset: 0, length: 4},
    {start: 9, offset: 5, length: 2}
  ]);
  assert.equal(editedClips(track, 2, "move", 7), undefined);
  assert.equal(editedClips(track, 2, "trimIn", 8), undefined);
  assert.equal(editedClips(track, 2, "move", 359), undefined);
  edit(1, "delete");
  edit(1, "move", 8);
  assert.equal(trackEnd(track), 10);
  assert.deepEqual(editedClips(track, 0, "restore"), original);
  const events = [];
  const context = {createBufferSource: () => ({connect() {}, start(...args) { events.push(args); }})};
  schedule(context, track, {}, 2, 3);
  assert.deepEqual(events, [[2, 3, 1], [7, 5, 2]]);
  events.length = 0;
  schedule(context, track, {}, 0, 9);
  assert.deepEqual(events, [[0, 6, 1]]);
});
