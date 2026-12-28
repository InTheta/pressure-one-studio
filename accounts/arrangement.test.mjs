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
