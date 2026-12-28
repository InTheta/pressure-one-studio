// SPDX-License-Identifier: GPL-3.0-or-later
// Patterns for the cloud studio: Standard MIDI File import, sample slices and an
// offline renderer. No DOM, so that Node tests cover the same code as the browser.
import { secondsLimit } from "./wav.mjs";

// Times are whole ticks. 96 to a quarter note divides evenly into 1/32 and triplets.
export const ppq = 96;
export const noteLimit = 2048, barLimit = 64, sliceLimit = 32;
export const fileLimit = 1024 * 1024;
// Slice 1 plays from C1, the usual first pad of a sampler.
export const firstPad = 36;
export const sounds = { keys: "Keys", bass: "Bass", lead: "Lead", pad: "Pad", drums: "Drum kit", slices: "Audio slices" };
export const meters = ["4/4", "3/4", "2/4", "5/4", "6/8", "7/8", "12/8"];

const whole = (n, min, max) => Number.isInteger(n) && n >= min && n <= max;
export const barTicks = pattern => ppq * 4 * pattern.beats / pattern.unit;
export const patternTicks = pattern => barTicks(pattern) * pattern.bars;
export const patternSeconds = pattern => patternTicks(pattern) / ppq * 60 / pattern.bpm;
export const barsFit = pattern => Math.max(1, Math.min(barLimit,
  Math.floor(secondsLimit / (patternSeconds(pattern) / pattern.bars) + 1e-9)));
const names = ["C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B"];
export const pitchName = pitch => names[pitch % 12] + (Math.floor(pitch / 12) - 2);
const kit = { 35: "Kick 2", 36: "Kick", 37: "Rim", 38: "Snare", 39: "Clap", 40: "Snare 2", 41: "Tom 1", 42: "Closed hat",
  43: "Tom 2", 44: "Pedal hat", 45: "Tom 3", 46: "Open hat", 47: "Tom 4", 48: "Tom 5", 49: "Crash", 50: "Tom 6", 51: "Ride" };
export const rowName = (pattern, pitch) => pattern.sound === "drums" ? kit[pitch] ?? pitchName(pitch) :
  pattern.sound === "slices" ? (isSlice(pattern, pitch) ? "Slice " + (pitch - firstPad + 1) : "–") : pitchName(pitch);
export const isSlice = (pattern, pitch) => !!pattern.slices && pitch >= firstPad &&
  pitch - firstPad < pattern.slices.bounds.length - 1;

export const blank = (bpm = 120) => ({ bpm, beats: 4, unit: 4, bars: 2, sound: "keys", notes: [] });

// Everything a pattern can hold comes back normalized. A saved mix is not trusted input.
export function validatePattern(value) {
  const { bpm, beats, unit, bars, sound, notes, slices } = value;
  if (!Number.isFinite(bpm) || bpm < 20 || bpm > 400 || !whole(beats, 1, 32) || ![2, 4, 8, 16].includes(unit) ||
      !whole(bars, 1, barLimit) || !Object.hasOwn(sounds, sound) ||
      !Array.isArray(notes) || notes.length > noteLimit) throw Error("Pattern");
  const found = { bpm, beats, unit, bars, sound };
  const end = patternTicks(found);
  if (!Number.isInteger(end) || patternSeconds(found) > secondsLimit + 1e-9) throw Error("Pattern length");
  found.notes = notes.map(note => {
    if (!Array.isArray(note)) throw Error("Note");
    const [pitch, start, length, velocity] = note;
    if (!whole(pitch, 0, 127) || !whole(start, 0, end - 1) || !whole(length, 1, end - start) ||
        !whole(velocity, 1, 127)) throw Error("Note");
    return [pitch, start, length, velocity];
  });
  if (slices !== undefined) {
    if (!slices || typeof slices.source !== "string" || !/^[0-9a-f]{16}$/.test(slices.source) ||
        !Array.isArray(slices.bounds) || slices.bounds.length < 2 || slices.bounds.length > sliceLimit + 1) throw Error("Slices");
    const bounds = slices.bounds.slice();
    bounds.forEach((at, i) => {
      if (!Number.isFinite(at) || at < 0 || at > secondsLimit || (i && at - bounds[i - 1] < .001)) throw Error("Slices");
    });
    found.slices = { source: slices.source, bounds };
  }
  if (sound === "slices" && !found.slices) throw Error("Slices");
  return found;
}

// Standard MIDI Files. Every read is bounded and a malformed file is refused whole.
export function parseMidi(bytes) {
  if (bytes.length > fileLimit) throw Error("Choose a MIDI file up to 1 MB.");
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const tag = i => String.fromCharCode(...bytes.subarray(i, i + 4));
  if (bytes.length < 14 || tag(0) !== "MThd") throw Error("This is not a MIDI file. Choose a .mid file.");
  try {
    const header = view.getUint32(4), format = view.getUint16(8), division = view.getUint16(12);
    if (header < 6) throw Error();
    if (format > 1) throw Object.assign(Error("This MIDI file holds separate songs. Export one as type 0 or 1."), { shown: true });
    if (!division || division & 0x8000) throw Object.assign(Error("This MIDI file uses film time code. Export it with beats instead."), { shown: true });
    const parts = new Map(), tempos = [], meterList = [];
    let events = 0, end = 0;
    for (let at = 8 + header, track = 0; at < bytes.length; ) {
      if (at + 8 > bytes.length) throw Error();
      const last = at + 8 + view.getUint32(at + 4);
      if (last > bytes.length) throw Error();
      if (tag(at) === "MTrk") {
        end = Math.max(end, readTrack(at + 8, last, track++));
      }
      at = last;
    }
    function readTrack(at, last, track) {
      let time = 0, status = 0, name = "";
      const open = new Map(), own = [], programs = [];
      const byte = () => { if (at >= last) throw Error(); return bytes[at++]; };
      const data = () => { const n = byte(); if (n > 127) throw Error(); return n; };
      const number = () => {
        let value = 0;
        for (let i = 0; i < 4; i++) {
          const n = byte();
          value = value * 128 + (n & 127);
          if (n < 128) return value;
        }
        throw Error();
      };
      const close = (key, all) => {
        const waiting = open.get(key) ?? [];
        do {
          const note = waiting.shift();
          if (note) note.length = Math.max(1, time - note.start);
        } while (all && waiting.length);
      };
      while (at < last) {
        time += number();
        if (++events > 400000) throw Error();
        let first = byte();
        if (first === 0xff || first === 0xf0 || first === 0xf7) {
          const type = first === 0xff ? byte() : undefined;
          const size = number(), body = bytes.subarray(at, at + size);
          if (at + size > last) throw Error();
          at += size;
          if (type === 0x2f) break;
          if (type === 0x03 && !name) name = new TextDecoder().decode(body).replace(/[\p{C}\s]+/gu, " ").trim().slice(0, 40);
          if (type === 0x51 && size === 3) {
            const micros = body[0] * 65536 + body[1] * 256 + body[2];
            if (micros) tempos.push({ time, bpm: 60e6 / micros });
          }
          if (type === 0x58 && size >= 2) meterList.push({ time, beats: body[0], unit: 2 ** body[1] });
          continue;
        }
        if (first > 0xf0) throw Error();
        let value;
        if (first >= 0x80) { status = first; value = data(); }
        else { if (!status) throw Error(); value = first; }
        const kind = status >> 4, channel = status & 15;
        if (kind === 12) { programs[channel] ??= value; continue; }
        if (kind === 13) continue;
        const second = data();
        const key = channel * 128 + value;
        if (kind === 9 && second) {
          const note = { channel, pitch: value, start: time, length: 0, velocity: second };
          own.push(note);
          if (!open.has(key)) open.set(key, []);
          open.get(key).push(note);
        } else if (kind === 8 || kind === 9) close(key);
      }
      // A note left on lasts to the end of its track.
      for (const key of open.keys()) close(key, true);
      for (const { channel, ...note } of own) {
        const id = track * 16 + channel;
        if (!parts.has(id)) parts.set(id, { name, channel, drums: channel === 9, program: programs[channel], notes: [] });
        parts.get(id).notes.push(note);
      }
      return time;
    }
    const scale = ppq / division;
    const list = [...parts.values()];
    for (const part of list) {
      part.name ||= (part.drums ? "Drums" : "Channel " + (part.channel + 1));
      part.notes = part.notes.map(({ pitch, start, length, velocity }) =>
        [pitch, Math.round(start * scale), Math.max(1, Math.round(length * scale)), velocity]);
    }
    if (!list.length) throw Object.assign(Error("This MIDI file has no notes."), { shown: true });
    const [meter] = meterList.sort((a, b) => a.time - b.time);
    const usable = meter && whole(meter.beats, 1, 32) && [2, 4, 8, 16].includes(meter.unit);
    tempos.sort((a, b) => a.time - b.time);
    const bpm = Math.round((tempos[0]?.bpm ?? 120) * 1000) / 1000;
    return {
      bpm: Math.max(20, Math.min(400, bpm)),
      beats: usable ? meter.beats : 4, unit: usable ? meter.unit : 4,
      ticks: Math.round(end * scale), parts: list,
      // One pattern has one tempo and meter. Say so instead of playing it differently in silence.
      changes: new Set(tempos.map(t => Math.round(t.bpm * 1000))).size > 1 ||
        new Set(meterList.map(m => m.beats + "/" + m.unit)).size > 1,
    };
  } catch (error) {
    throw error.shown ? error : Error("This MIDI file is damaged or incomplete.");
  }
}

export function soundFor(part) {
  if (part.drums) return "drums";
  const family = part.program >> 3;
  return family === 4 ? "bass" : family === 10 ? "lead" : [6, 11].includes(family) ? "pad" : "keys";
}

// Copy a window of whole bars. The caller reports the notes left out.
export function importNotes(notes, pattern, firstBar) {
  const from = (firstBar - 1) * barTicks(pattern), size = patternTicks(pattern);
  const inside = notes.filter(([, start]) => start >= from && start < from + size)
    .map(([pitch, start, length, velocity]) => [pitch, start - from, Math.min(length, size - start + from), velocity])
    .sort((a, b) => a[1] - b[1] || a[0] - b[0]);
  return { notes: inside.slice(0, noteLimit), skipped: notes.length - Math.min(inside.length, noteLimit) };
}

// 64 bits are enough to recognize the same audio inside one mix. This is not a secret.
export async function fingerprint(audio) {
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(audio)));
  return Array.from(digest.subarray(0, 8), n => n.toString(16).padStart(2, "0")).join("");
}

export function equalSlices(from, to, count) {
  if (!whole(count, 1, sliceLimit) || to - from < count * .01) throw Error("This clip is too short for " + count + " slices.");
  return Array.from({ length: count + 1 }, (_, i) => i === count ? to : from + (to - from) * i / count);
}

// Cut before the strongest rises in level. A light high pass keeps bass notes from hiding hits.
export function transientSlices(buffer, from, to, count) {
  if (!whole(count, 1, sliceLimit) || to - from < .05) throw Error("This clip is too short to slice.");
  const rate = buffer.sampleRate, hop = Math.round(rate * .005);
  const first = Math.round(from * rate), last = Math.min(buffer.length, Math.round(to * rate));
  const frames = Math.floor((last - first) / hop);
  const energy = new Float32Array(frames);
  for (let c = 0; c < buffer.numberOfChannels; c++) {
    const samples = buffer.getChannelData(c);
    let before = samples[first] ?? 0;
    for (let f = 0; f < frames; f++) {
      let sum = 0;
      for (let i = first + f * hop, stop = i + hop; i < stop; i++) {
        sum += (samples[i] - .9 * before) ** 2;
        before = samples[i];
      }
      energy[f] += sum / hop;
    }
  }
  const rises = [];
  const level = Array.from(energy, e => Math.log10(1e-6 + e));
  for (let f = 1; f < frames; f++) {
    // Compare with the loudest of the last 15 ms, so that a decaying tail does not count.
    const rise = level[f] - Math.max(level[f - 1], level[f - 2] ?? -6, level[f - 3] ?? -6);
    if (rise > .25) rises.push({ f, rise: rise * (6 + level[f]) });
  }
  const cuts = [];
  for (const { f } of rises.sort((a, b) => b.rise - a.rise)) {
    if (cuts.length >= count - 1) break;
    const at = from + Math.max(0, f * hop / rate - .003);
    if (at - from >= .06 && to - at >= .06 && cuts.every(cut => Math.abs(cut - at) >= .06)) cuts.push(at);
  }
  return [from, ...cuts.sort((a, b) => a - b), to];
}

// The tempo at which the sliced audio fills a power-of-two number of bars.
export function fitTempo(pattern) {
  const { bounds } = pattern.slices, seconds = bounds.at(-1) - bounds[0];
  const quarters = barTicks(pattern) / ppq;
  const options = [1, 2, 4, 8, 16, 32, 64].map(bars => ({ bars, bpm: bars * quarters * 60 / seconds }))
    .filter(o => o.bpm >= 20 && o.bpm <= 400);
  // Closest to 110 BPM by ratio, which keeps most music between 78 and 155.
  options.sort((a, b) => Math.abs(Math.log(a.bpm / 110)) - Math.abs(Math.log(b.bpm / 110)));
  return options[0] && { bars: options[0].bars, bpm: Math.round(options[0].bpm * 1000) / 1000 };
}

// One note per slice at its original time, so an unedited pattern plays the original audio.
export function layOut(pattern) {
  const { bounds } = pattern.slices;
  const tick = at => Math.round((at - bounds[0]) * pattern.bpm / 60 * ppq);
  const next = { ...pattern, bars: Math.max(1, Math.min(barsFit({ ...pattern, bars: 1 }),
    Math.ceil((tick(bounds.at(-1)) - 1) / barTicks(pattern)))) };
  const end = patternTicks(next);
  next.notes = bounds.slice(0, -1).map((at, i) => [firstPad + i, tick(at), Math.max(1, tick(bounds[i + 1]) - tick(at)), 100])
    .filter(note => note[1] < end);
  for (const note of next.notes) note[2] = Math.min(note[2], end - note[1]);
  return next;
}

const pause = () => new Promise(resolve => setTimeout(resolve));

// One dry pass over exactly the pattern's bars. Preview and stem use the same samples.
// "alive" returning false abandons a render that an edit has replaced.
export async function renderPattern(pattern, source, alive = () => true) {
  const slicing = pattern.sound === "slices";
  if (slicing && !source) throw Error("The audio for these slices is not in this mix. Choose a source.");
  const rate = slicing ? source.sampleRate : 48000;
  const length = Math.round(patternSeconds(pattern) * rate);
  const channels = Array.from({ length: slicing ? Math.min(2, source.numberOfChannels) : 1 }, () => new Float32Array(length));
  const at = tick => Math.round(tick / ppq * 60 / pattern.bpm * rate);
  const made = new Map(), longest = new Map();
  for (const [pitch, , size] of pattern.notes) longest.set(pitch, Math.max(size, longest.get(pitch) ?? 0));
  const tail = slicing || pattern.sound === "drums" ? 0 : Math.round(voices[pattern.sound].release * rate);
  let work = performance.now(), stored = 0;
  for (const [pitch, start, size, velocity] of pattern.notes) {
    const first = at(start), loud = (velocity / 127) ** 1.5;
    if (slicing) {
      if (isSlice(pattern, pitch)) playSlice(channels, source, pattern.slices.bounds, pitch - firstPad, first, at(start + size) - first, velocity / 127);
    } else {
      // Notes of one pitch share one voice, synthesized once at the longest length.
      let voice = made.get(pitch);
      if (!voice) {
        voice = pattern.sound === "drums" ? makeDrum(rate, hit(pitch)) :
          makeNote(rate, voices[pattern.sound], 440 * 2 ** ((pitch - 69) / 12), Math.min(length, at(longest.get(pitch)) + tail));
        // Bound the memory of a pattern with many very long notes.
        if ((stored += voice.length) > 24e6) { made.clear(); stored = voice.length; }
        made.set(pitch, voice);
      }
      mix(channels[0], voice, first, pattern.sound === "drums" ? voice.length : at(size), tail, loud);
    }
    if (performance.now() - work > 12) {
      await pause();
      if (!alive()) return;
      work = performance.now();
    }
  }
  let peak = 0;
  for (const samples of channels) for (const sample of samples) peak = Math.max(peak, Math.abs(sample));
  const trim = peak > .98 ? .98 / peak : 1;
  // Close the end without a click when a note is cut by the last bar line.
  const fade = Math.min(length, slicing ? 0 : Math.round(rate * .004));
  for (const samples of channels) {
    if (trim < 1) for (let i = 0; i < length; i++) samples[i] *= trim;
    for (let i = 1; i <= fade; i++) samples[length - i] *= (i - 1) / fade;
  }
  return { sampleRate: rate, length, numberOfChannels: channels.length, getChannelData: c => channels[c] };
}

// The fade out runs past the cut while the next slice fades in. For slices in their
// original order the two add up to the original samples.
function playSlice(channels, source, bounds, index, first, held, gain) {
  const rate = source.sampleRate, fade = Math.round(rate * .002);
  const from = Math.round(bounds[index] * rate);
  const body = Math.min(held, Math.round(bounds[index + 1] * rate) - from);
  channels.forEach((output, c) => {
    const input = source.getChannelData(c);
    const last = Math.min(body + fade, output.length - first, input.length - from);
    for (let i = 0; i < last; i++)
      output[first + i] += input[from + i] * gain * Math.min(1, i / fade, (body + fade - i) / fade);
  });
}

const voices = {
  keys: { attack: .003, decay: .9, sustain: .12, release: .18, cutoff: 9, saws: 0, level: .4 },
  bass: { attack: .004, decay: .35, sustain: .6, release: .06, cutoff: 5, saws: 1, level: .4 },
  lead: { attack: .006, decay: .3, sustain: .7, release: .12, cutoff: 10, saws: 2, level: .24 },
  pad: { attack: .18, decay: .6, sustain: .8, release: .7, cutoff: 4, saws: 2, level: .2 },
};
// Rounds the step of a sawtooth over one sample on each side to hold back aliasing.
function saw(phase, step) {
  let value = 2 * phase - 1;
  if (phase < step) { const t = phase / step; value -= t + t - t * t - 1; }
  else if (phase > 1 - step) { const t = (phase - 1) / step; value -= t * t + t + t + 1; }
  return value;
}
function mix(output, voice, first, held, tail, gain) {
  const last = Math.min(held + tail, voice.length, output.length - first), body = Math.min(held, last);
  for (let i = 0; i < body; i++) output[first + i] += voice[i] * gain;
  for (let i = body; i < last; i++) {
    const left = 1 - (i - held) / tail;
    output[first + i] += voice[i] * gain * left * left;
  }
}
function makeNote(rate, { attack, decay, sustain, cutoff, saws, level }, hz, length) {
  const voice = new Float32Array(length), rise = attack * rate;
  const fall = Math.exp(-3 / (decay * rate)), damp = 1 - Math.exp(-2 * Math.PI * Math.min(rate * .4, hz * cutoff) / rate);
  const spread = saws === 2 ? .004 : 0, first = hz * (1 - spread) / rate, second = hz * (1 + spread) / rate;
  let a = 0, b = .37, dying = 1, low = 0, low2 = 0;
  for (let i = 0; i < length; i++) {
    dying *= fall;
    let value;
    if (saws) {
      value = saw(a, first) + (saws === 2 ? saw(b, second) : Math.sin(2 * Math.PI * a));
      low += damp * (value - low);
      value = low2 += damp * (low - low2);
    } else {
      const angle = 2 * Math.PI * a;
      value = Math.sin(angle) + (.45 * Math.sin(2 * angle) + .2 * Math.sin(3 * angle)) * dying;
    }
    voice[i] = value * level * Math.min(1, i / rise) * (sustain + (1 - sustain) * dying);
    a += first; if (a >= 1) a--;
    b += second; if (b >= 1) b--;
  }
  return voice;
}
// A small synthesized kit on the General MIDI drum notes. No recorded samples.
const hit = pitch => {
  if (pitch <= 36) return { tone: 48, sweep: 130, bend: .035, body: .3, level: .9 };
  if (pitch === 37) return { tone: 1700, body: .025, noise: .3, length: .02, bright: true, level: .5 };
  if ([38, 40].includes(pitch)) return { tone: 185, sweep: 60, bend: .02, body: .11, noise: .8, length: .17, level: .5 };
  if (pitch === 39) return { noise: 1, length: .16, claps: true, level: .55 };
  if ([42, 44].includes(pitch)) return { noise: 1, length: .045, bright: true, level: .42 };
  if (pitch === 46) return { noise: 1, length: .32, bright: true, level: .38 };
  if ([49, 52, 55, 57].includes(pitch)) return { noise: 1, length: 1.4, bright: true, level: .4 };
  if ([51, 53, 59].includes(pitch)) return { tone: 5200, body: .35, noise: .4, length: .6, bright: true, level: .2 };
  if (pitch <= 50) return { tone: 82 * 2 ** ((pitch - 41) / 11), sweep: 40, bend: .05, body: .3, level: .7 };
  return { tone: 440 * 2 ** ((pitch - 69) / 12), body: .09, noise: .15, length: .04, bright: true, level: .4 };
};
function makeDrum(rate, drum) {
  // Drum notes ring for their own length. The fixed seed keeps every render identical.
  const voice = new Float32Array(Math.round(rate * 5 * Math.max(drum.body ?? 0, drum.length ?? 0) / 3)), last = voice.length;
  let seed = 2654435761, phase = 0, before = 0, high = 0;
  for (let i = 0; i < last; i++) {
    const t = i / rate;
    let value = 0;
    if (drum.tone) {
      phase += (drum.tone + (drum.sweep ?? 0) * Math.exp(-t / (drum.bend ?? 1))) / rate;
      value = Math.sin(2 * Math.PI * phase) * Math.exp(-3 * t / drum.body) * Math.min(1, i / 24);
    }
    if (drum.noise) {
      seed ^= seed << 13; seed ^= seed >>> 17; seed ^= seed << 5;
      const noise = (seed >>> 0) / 2147483648 - 1;
      high = drum.bright ? .6 * (high + noise - before) : noise;
      before = noise;
      const shape = drum.claps && t < .03 ? Math.exp(-(t % .01) * 300) : Math.exp(-3 * t / drum.length);
      value += high * drum.noise * shape;
    }
    voice[i] = value * drum.level * Math.min(1, (last - i) / 96);
  }
  return voice;
}
// The stem carries its own pattern in a private RIFF chunk, which readers of WAV
// skip. Projects need no new field and an older client plays the stem unchanged.
const chunk = "p1md", chunkLimit = 128 * 1024;
export function encodePattern(buffer, pattern) {
  const text = new TextEncoder().encode(JSON.stringify({ version: 1, ...validatePattern(pattern) }));
  const extra = text.length + (text.length & 1), channels = buffer.numberOfChannels, stride = channels * 2;
  if (extra > chunkLimit) throw Error("This pattern has too many notes to save.");
  const bytes = new Uint8Array(52 + extra + buffer.length * stride);
  const view = new DataView(bytes.buffer);
  const tag = (i, s) => { for (let j = 0; j < 4; j++) bytes[i + j] = s.charCodeAt(j); };
  tag(0, "RIFF"); view.setUint32(4, bytes.length - 8, true); tag(8, "WAVE");
  tag(12, "fmt "); view.setUint32(16, 16, true); view.setUint16(20, 1, true); view.setUint16(22, channels, true);
  view.setUint32(24, buffer.sampleRate, true); view.setUint32(28, buffer.sampleRate * stride, true);
  view.setUint16(32, stride, true); view.setUint16(34, 16, true);
  tag(36, chunk); view.setUint32(40, text.length, true); bytes.set(text, 44);
  const data = 44 + extra;
  tag(data, "data"); view.setUint32(data + 4, buffer.length * stride, true);
  for (let c = 0; c < channels; c++) {
    const samples = buffer.getChannelData(c);
    for (let i = 0; i < samples.length; i++)
      view.setInt16(data + 8 + i * stride + c * 2, Math.max(-32768, Math.min(32767, Math.round(samples[i] * 32768))), true);
  }
  return bytes;
}
export function encodedSize(pattern, source) {
  const slicing = pattern.sound === "slices";
  const frames = Math.round(patternSeconds(pattern) * (slicing ? source.sampleRate : 48000));
  return 52 + JSON.stringify(pattern).length + 14 + frames * 2 * (slicing ? Math.min(2, source.numberOfChannels) : 1);
}

// Read only the start of a stored stem. Anything unexpected is an ordinary audio track.
export function patternOf(audio) {
  try {
    const head = atob(audio.slice(0, 60));
    const size = [40, 41, 42, 43].reduce((sum, i, n) => sum + head.charCodeAt(i) * 256 ** n, 0);
    if (head.slice(0, 4) !== "RIFF" || head.slice(36, 40) !== chunk || size > chunkLimit) return;
    const raw = atob(audio.slice(0, Math.ceil((44 + size) / 3) * 4)).slice(44, 44 + size);
    const { version, ...pattern } = JSON.parse(new TextDecoder().decode(Uint8Array.from(raw, c => c.charCodeAt(0))));
    return version === 1 ? validatePattern(pattern) : undefined;
  } catch { return; }
}
