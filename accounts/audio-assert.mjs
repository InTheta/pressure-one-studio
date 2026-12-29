// SPDX-License-Identifier: GPL-3.0-or-later
import assert from "node:assert/strict";

function firstByteDiff(a, b) {
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return i;
  return -1;
}

export function assertSameBytes(actual, expected, label = "bytes") {
  assert.ok(actual instanceof Uint8Array, label + " must be a Uint8Array or Buffer");
  assert.equal(actual.length, expected.length, label + " length");
  const a = Buffer.from(actual.buffer, actual.byteOffset, actual.byteLength);
  const b = Buffer.from(expected.buffer, expected.byteOffset, expected.byteLength);
  if (!a.equals(b)) {
    const at = firstByteDiff(a, b);
    assert.fail(`${label} differs at byte ${at}: ${a[at]} !== ${b[at]}`);
  }
}

export function assertSameAudioString(actual, expected, label = "audio") {
  assert.equal(typeof actual, "string", label + " must be a string");
  assert.equal(typeof expected, "string", label + " expected must be a string");
  assert.equal(actual.length, expected.length, label + " length");
  if (actual !== expected) {
    let at = 0;
    while (at < expected.length && actual.charCodeAt(at) === expected.charCodeAt(at)) at++;
    const from = Math.max(0, at - 4);
    assert.fail(`${label} differs at char ${at} (length ${actual.length}): ${JSON.stringify(actual.slice(from, at + 12))} !== ${JSON.stringify(expected.slice(from, at + 12))}`);
  }
}

export function assertSameSamples(actual, expected, label = "samples") {
  assert.equal(actual?.length, expected.length, label + " length");
  for (let i = 0; i < expected.length; i++) {
    if (!Object.is(actual[i], expected[i])) {
      assert.fail(`${label} differs at sample ${i}: ${actual[i]} !== ${expected[i]}`);
    }
  }
}

export function assertSameTrack(actual, expected, label = "track") {
  assert.ok(actual && typeof actual === "object", label + " must be an object");
  const { audio: actualAudio, ...actualRest } = actual;
  const { audio: expectedAudio, ...expectedRest } = expected;
  assert.deepEqual(actualRest, expectedRest, label);
  if (actualAudio !== undefined || expectedAudio !== undefined) {
    assertSameAudioString(actualAudio, expectedAudio, label + ".audio");
  }
}

export function assertSameMix(actual, expected, label = "mix") {
  assert.ok(actual && typeof actual === "object", label + " must be an object");
  const { tracks: actualTracks, ...actualRest } = actual;
  const { tracks: expectedTracks, ...expectedRest } = expected;
  assert.deepEqual(actualRest, expectedRest, label);
  assert.equal(actualTracks?.length, expectedTracks?.length, label + ".tracks length");
  for (let i = 0; i < expectedTracks.length; i++) {
    assertSameTrack(actualTracks[i], expectedTracks[i], `${label}.tracks[${i}]`);
  }
}
