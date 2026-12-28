// SPDX-License-Identifier: GPL-3.0-or-later
import test from "node:test";
import assert from "node:assert/strict";
import { assertSameAudioString, assertSameBytes, assertSameMix, assertSameSamples, assertSameTrack } from "./audio-assert.mjs";

test("bounded audio assertions match equal inputs and fail with short messages", () => {
  const bytesA = Buffer.alloc(65536, 7);
  const bytesB = Buffer.from(bytesA);
  assertSameBytes(bytesA, bytesB, "wav");
  bytesB[50000] = 9;
  assert.throws(
    () => assertSameBytes(bytesA, bytesB, "wav"),
    err => err instanceof assert.AssertionError && /differs at byte 50000: 7 !== 9/.test(err.message) && err.message.length < 200
  );

  const strA = "A".repeat(65536);
  const strB = strA.slice(0, 40000) + "B" + strA.slice(40001);
  assertSameAudioString(strA, strA, "stem");
  assert.throws(
    () => assertSameAudioString(strA, strB, "stem"),
    err => err instanceof assert.AssertionError && /differs at char 40000/.test(err.message) && err.message.length < 200
  );

  const samplesA = new Float32Array(16384).fill(0.25);
  const samplesB = new Float32Array(samplesA);
  assertSameSamples(samplesA, samplesB, "pcm");
  samplesB[12345] = -0.25;
  assert.throws(
    () => assertSameSamples(samplesA, samplesB, "pcm"),
    err => err instanceof assert.AssertionError && /differs at sample 12345/.test(err.message) && err.message.length < 200
  );

  const trackA = { name: "Kick", gain: 1, mute: false, solo: false, audio: strA };
  const trackB = { ...trackA, audio: strB };
  assertSameTrack(trackA, { ...trackA });
  assert.throws(() => assertSameTrack(trackA, trackB), err => err.message.length < 200);

  const mixA = { name: "Mix", tracks: [trackA] };
  const mixB = { name: "Mix", tracks: [trackB] };
  assertSameMix(mixA, { name: "Mix", tracks: [{ ...trackA }] });
  assert.throws(() => assertSameMix(mixA, mixB), err => err.message.length < 200);
});
