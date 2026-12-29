// SPDX-License-Identifier: GPL-3.0-or-later
export const budget = 10 * 1024 * 1024;
export const trackLimit = 8;

// Bound expansion before decoding. Accept only complete MPEG-1 Layer III
// frames at a stable sample rate, optionally wrapped in ID3 tags.
export const secondsLimit = 360;
// STREAMINFO is mandatory. Resolve the 36-bit sample count without truncating it.
function inspectFlac(bytes) {
  const v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (bytes.length < 48 || v.getUint32(0) !== 0x664c6143 ||
      (v.getUint32(4) & 0x7fffffff) !== 34 || v.getUint16(8) < 16 ||
      v.getUint16(10) < v.getUint16(8)) throw Error("FLAC header");
  const rate = v.getUint32(18) >>> 12;
  const channels = ((bytes[20] >> 1) & 7) + 1;
  const bits = ((v.getUint16(20) >> 4) & 31) + 1;
  const frames = (bytes[21] & 15) * 2 ** 32 + v.getUint32(22);
  if (![44100,48000].includes(rate) || channels > 2 || ![16,24].includes(bits) ||
      !frames || frames > secondsLimit * rate) throw Error("FLAC format");
  let offset = 42, last = bytes[4] & 128;
  while (!last) {
    const header = v.getUint32(offset);
    last = header >>> 31;
    const type = (header >>> 24) & 127;
    if (!type || type > 6) throw Error("FLAC metadata");
    offset += 4 + (header & 0xffffff);
  }
  if (offset + 8 > bytes.length || bytes[offset] !== 255 || (bytes[offset+1] & 254) !== 248)
    throw Error("FLAC frame");
  return { flac:true, rate, channels, bits, frames, start:0, end:bytes.length, offset };
}

// Keep STREAMINFO and the lossless frames. Drop pictures, comments and seek tables.
export function stripFlacTags(bytes) {
  if (bytes[0] !== 102) return bytes;
  const {offset} = inspectFlac(bytes);
  const clean = new Uint8Array(42 + bytes.length - offset);
  clean.set(bytes.subarray(0,42));
  clean[4] = 128;
  clean.set(bytes.subarray(offset),42);
  return clean;
}

export function inspectAudio(bytes) {
  if (bytes[0] === 102) return inspectFlac(bytes);
  if (bytes[0] === 82) return inspect(bytes);
  let start = 0, end = bytes.length;
  if (bytes[0] === 73 && bytes[1] === 68 && bytes[2] === 51) {
    if (end < 10 || ![2, 3, 4].includes(bytes[3])) throw Error();
    for (const n of bytes.subarray(6, 10)) {
      if (n > 127) throw Error();
      start = start * 128 + n;
    }
    start += bytes[3] === 4 && (bytes[5] & 16) ? 20 : 10;
  }
  if (end >= 128 && bytes[end-128] === 84 && bytes[end-127] === 65 && bytes[end-126] === 71)
    end -= 128;
  const rates = [44100, 48000], kbps = [0,32,40,48,56,64,80,96,112,128,160,192,224,256,320];
  let frames = 0, rate;
  for (let i = start; i < end;) {
    const flags = bytes[i+2], bitrate = kbps[flags >> 4], hz = rates[(flags >> 2) & 3];
    if (bytes[i] !== 255 || (bytes[i+1] & 254) !== 250 || !bitrate || !hz ||
        (rate && rate !== hz)) throw Error();
    rate = hz;
    i += Math.floor(144000 * bitrate / hz) + ((flags >> 1) & 1);
    frames += 1152;
    if (i > end || frames > secondsLimit * hz) throw Error();
  }
  if (frames < 2304) throw Error();
  return { mp3: true, frames, rate, start, end };
}

export function inspect(bytes) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const u32 = i => view.getUint32(i, true);
  const u16 = i => view.getUint16(i, true);
  const tag = i => String.fromCharCode(...bytes.subarray(i, i + 4));
  if (tag(0) !== "RIFF" || tag(8) !== "WAVE" || u32(4) + 8 !== bytes.length) throw Error();
  let channels, rate, stride;
  for (let i = 12; i + 8 <= bytes.length;) {
    const size = u32(i + 4), start = i + 8;
    if (start + size > bytes.length) throw Error();
    if (tag(i) === "fmt ") {
      channels = u16(start + 2);
      rate = u32(start + 4);
      stride = u16(start + 14) / 8;
      const pcm = u16(start) === 1 || (u16(start) === 65534 && size >= 40 &&
        u16(start + 16) === 22 && u16(start + 18) === stride * 8 &&
        u32(start + 24) === 1 && u32(start + 28) === 0x00100000 &&
        u32(start + 32) === 0xaa000080 && u32(start + 36) === 0x719b3800);
      if (size < 16 || !pcm || ![1, 2].includes(channels) ||
          ![44100, 48000].includes(rate) || ![2, 3].includes(stride) ||
          u16(start + 12) !== stride * channels || u32(start + 8) !== rate * channels * stride) throw Error();
    }
    if (tag(i) === "data") {
      if (!channels || !size || size % (channels * stride)) throw Error();
      return { channels, rate, start, stride, frames: size / (channels * stride), view };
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

// Times are seconds. Adjacent clips may differ by floating point roundoff.
export function validateClips(clips, sourceDuration) {
  if (!Array.isArray(clips) || !clips.length || clips.length > 64) throw Error();
  let end = 0;
  return clips.map(({ start, offset, length }) => {
    if (![start, offset, length].every(Number.isFinite) ||
        start < 0 || start < end - 1e-9 || offset < 0 || length < 1 / 48000 ||
        offset + length > sourceDuration + 1e-9 || start + length > secondsLimit + 1e-9) throw Error();
    end = start + length;
    return { start, offset, length };
  });
}
