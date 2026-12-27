// SPDX-License-Identifier: GPL-3.0-or-later
export const budget = 10 * 1024 * 1024;
export const trackLimit = 8;

// Only uncompressed PCM. Never ask a decoder to expand an untrusted compressed stream.
export function inspect(bytes) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const u32 = i => view.getUint32(i, true);
  const u16 = i => view.getUint16(i, true);
  const tag = i => String.fromCharCode(...bytes.subarray(i, i + 4));
  if (tag(0) !== "RIFF" || tag(8) !== "WAVE" || u32(4) + 8 !== bytes.length) throw Error();
  let channels, rate;
  for (let i = 12; i + 8 <= bytes.length;) {
    const size = u32(i + 4), start = i + 8;
    if (start + size > bytes.length) throw Error();
    if (tag(i) === "fmt ") {
      channels = u16(start + 2);
      rate = u32(start + 4);
      if (size < 16 || u16(start) !== 1 || ![1, 2].includes(channels) ||
          ![44100, 48000].includes(rate) || u16(start + 14) !== 16 ||
          u16(start + 12) !== 2 * channels || u32(start + 8) !== rate * channels * 2) throw Error();
    }
    if (tag(i) === "data") {
      if (!channels || !size || size % (channels * 2)) throw Error();
      return { channels, rate, start, frames: size / (channels * 2), view };
    }
    i = start + size + (size & 1);
  }
  throw Error();
}

export function encode(buffer) {
  const size = buffer.length * 4;
  const bytes = new Uint8Array(44 + size);
  const view = new DataView(bytes.buffer);
  const tag = (i, s) => bytes.set(new TextEncoder().encode(s), i);
  const word = (i, n) => view.setUint16(i, n, true);
  const long = (i, n) => view.setUint32(i, n, true);
  tag(0, "RIFF"); long(4, size + 36); tag(8, "WAVE"); tag(12, "fmt ");
  long(16, 16); word(20, 1); word(22, 2); long(24, buffer.sampleRate);
  long(28, buffer.sampleRate * 4); word(32, 4); word(34, 16);
  tag(36, "data"); long(40, size);
  for (let ch = 0; ch < 2; ch++) {
    const samples = buffer.getChannelData(ch);
    for (let i = 0; i < samples.length; i++) {
      word(44 + i * 4 + ch * 2, Math.max(-32768, Math.min(32767, Math.round(samples[i] * 32768))));
    }
  }
  return bytes;
}
