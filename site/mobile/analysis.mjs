// SPDX-License-Identifier: GPL-3.0-or-later
import { secondsLimit } from "./wav.mjs";

const clamp = (x, lo, hi) => Math.min(hi, Math.max(lo, x));
const unit = x => clamp(x, 0, 1);

export function adjustTempo(bpm, factor) {
  if (!Number.isFinite(bpm) || !Number.isFinite(factor) || bpm <= 0 || factor <= 0 ||
      bpm * factor < 20 || bpm * factor > 400) throw RangeError("Choose a tempo between 20 and 400 BPM.");
  return bpm * factor;
}

// A 200 Hz positive energy derivative emphasizes sharp changes over sustained notes.
// Score regularly spaced accents and prefer the shortest equally supported period.
function tempo(channels, rate) {
  const n = Math.floor(channels[0].length * 200 / rate);
  if (n < 600) return {};
  const novelty = new Float32Array(n);
  let last = 0, peak = 0;
  const levels = new Float32Array(n);
  for (let i = 0; i < n; i++) {
    const end = Math.floor((i + 1) * rate / 200);
    let power = 0;
    for (const c of channels) for (let j = Math.floor(i * rate / 200); j < end; j++) {
      const d = c[j] - (c[j - 1] ?? 0);
      power += c[j] ** 2 + 3 * d ** 2;
    }
    const level = Math.sqrt(power / (rate / 200 * channels.length));
    levels[i] = level;
    novelty[i] = Math.max(0, level - last * 1.12);
    last = .35 * last + .65 * level;
    peak = Math.max(peak, novelty[i]);
  }
  if (peak < .0001) return {};
  const accents = [];
  for (let i = 0; i < n; i++) {
    if (novelty[i] < peak * .08 || novelty[i] < (novelty[i - 1] ?? 0) ||
        novelty[i] <= (novelty[i + 1] ?? 0)) continue;
    // Reject beating between sustained tones without a new onset.
    let before = 0, after = 0;
    for (let j = 0; j < 8; j++) {
      before += levels[i-2-j] ?? 0;
      after += levels[i+j] ?? 0;
    }
    if (after <= before * 1.22) continue;
    const prev = accents.at(-1);
    if (i - prev < 12) {
      if (novelty[i] > novelty[prev]) accents[accents.length - 1] = i;
    } else accents.push(i);
  }
  if (accents.length < 4) return {};
  const pulse = new Float32Array(n);
  for (const i of accents) for (let k = -4; k <= 4; k++) {
    if (i+k >= 0 && i+k < n) pulse[i+k] = Math.sqrt(novelty[i] / peak) * Math.exp(-k*k/8);
  }
  let best = 0, bpm = 0;
  for (let tenth = 600; tenth <= 2000; tenth++) {
    const lag = 120000 / tenth;
    let sum = 0, weight = 0;
    for (const i of accents) {
      const strength = pulse[i];
      for (let m = 1; m <= 4; m++) {
        const j = Math.round(i + m * lag);
        if (j >= n) break;
        sum += strength * pulse[j] / m;
        weight += strength * strength / m;
      }
    }
    const score = sum / Math.max(weight, 1e-9) * (1 - .035 * Math.abs(Math.log2(tenth / 1200)));
    if (score > best) { best = score; bpm = tenth / 10; }
  }
  const confidence = unit((best - .17) * 1.3) * Math.min(1, accents.length / 9);
  return confidence >= .22 ? { bpm, confidence } : {};
}

// Sparse, Hann-windowed Goertzel probes over a representative span. Keep channels
// separate when choosing a reference so an anti-phase stereo signal stays audible.
function tonal(channels, rate) {
  const stride = Math.max(1, Math.floor(rate / 8000));
  const size = Math.floor(.36 * rate / stride), span = size * stride;
  const length = channels[0].length;
  if (length < span) return {};
  const frames = Math.min(64, Math.floor(length / span));
  const chroma = new Float64Array(12), x = new Float64Array(size);
  const taper = Float64Array.from(x, (_, i) => .5 - .5 * Math.cos(i * 2 * Math.PI / size));
  const probes = Array.from({length: 60}, (_, i) => 2 * Math.cos(2 * Math.PI *
    440 * 2 ** ((i + 36 - 69) / 12) * stride / rate));
  for (let f = 0; f < frames; f++) {
    const start = Math.floor((length - span) * f / Math.max(1, frames - 1));
    let loudest = 0;
    for (const c of channels) {
      let p = 0;
      for (let j = start; j < start + span; j += stride) p += c[j] ** 2;
      if (p <= loudest) continue;
      loudest = p;
      for (let i = 0; i < size; i++) {
        let sum = 0;
        for (let j = start + i * stride; j < start + (i + 1) * stride; j++) sum += c[j];
        x[i] = sum * taper[i] / stride;
      }
    }
    if (loudest < size * 1e-8) continue;
    const spectrum = probes.map(coeff => {
      let a = 0, b = 0;
      for (let j = 0; j < size; j++) {
        const next = x[j] + coeff * a - b;
        b = a; a = next;
      }
      return Math.sqrt(Math.max(0, a*a + b*b - coeff*a*b));
    });
    const max = Math.max(...spectrum);
    if (max < .095 * Math.sqrt(loudest * size)) continue;
    spectrum.forEach((v, i) => {
      if (v > max * .12 && v > (spectrum[i-1] ?? 0) && v >= (spectrum[i+1] ?? 0))
        chroma[i % 12] += v;
    });
  }
  const total = chroma.reduce((a,b) => a+b, 0);
  if (!total || chroma.filter(x => x > .045 * total).length < 3) return {};
  const notes = ["C","C#","D","Eb","E","F","F#","G","Ab","A","Bb","B"];
  const ranks = [];
  for (let root = 0; root < 12; root++) for (const minor of [false,true]) {
    const profile = minor ? [1,0,.2,.8,0,.25,0,.75,.2,0,.25,.08] : [1,0,.2,0,.8,.25,0,.75,0,.2,0,.15];
    const score = profile.reduce((s,w,i) => s + w * chroma[(i+root)%12], 0) / total;
    ranks.push({key:notes[root] + (minor ? " minor" : " major"), score});
  }
  ranks.sort((a,b) => b.score-a.score);
  const confidence = unit((ranks[0].score-ranks[1].score) * 5) * unit((ranks[0].score-.38)*2.5);
  return confidence >= .12 ? {key:ranks[0].key, confidence} : {};
}

function analyze(channels, rate) {
  const beat = tempo(channels, rate), tone = tonal(channels, rate);
  const warnings = [];
  if (!beat.bpm) warnings.push("No stable pulse detected. Set the source tempo manually.");
  else if (beat.confidence < .6) warnings.push("Weak pulse. Check the beat grid and half or double tempo.");
  else warnings.push("Check half or double tempo against the downbeat.");
  if (!tone.key) warnings.push("No clear key detected.");
  else if (tone.confidence < .5) warnings.push("Possible alternate key. Check by ear.");
  return {bpm:beat.bpm ?? null, tempoConfidence:beat.confidence ?? 0, key:tone.key ?? null,
    keyConfidence:tone.confidence ?? 0, warnings};
}

// WSOLA with a fixed synthesis hop and shared stereo source offsets. Search around
// absolute source time, never the previous match, so small phase shifts cannot drift.
function stretch(channels, rate, length) {
  const n = channels[0].length;
  if (length === n) return channels;
  const hop = Math.min(Math.round(.022 * rate), Math.floor(Math.min(n,length) / 3));
  if (hop < 8) throw RangeError("Audio is too short for a tempo change.");
  const radius = Math.floor(hop * .6);
  const output = channels.map(c => {
    const dest = new Float32Array(length);
    dest.set(c.subarray(0, 2*hop));
    return dest;
  });
  const fade = Float32Array.from({length:hop}, (_,i) => .5 - .5 * Math.cos(Math.PI * i / (hop-1)));
  const stride = Math.max(1, Math.floor(hop / 100));
  for (let pos = hop; pos < length; pos += hop) {
    const count = Math.min(hop*2, length-pos);
    const expected = Math.min(n-count, Math.round(pos*n/length));
    const lo = Math.max(0, expected-radius), hi = Math.min(n-count, expected+radius);
    const overlap = Math.min(hop, count);
    let best = -Infinity, match = expected;
    function compare(start) {
      let xy = 0, xx = 0, yy = 0;
      for (let ch = 0; ch < channels.length; ch++) {
        const src = channels[ch], dst = output[ch];
        for (let j = 0; j < overlap; j += stride) {
          const x = src[start+j], y = dst[pos+j];
          xy += x*y; xx += x*x; yy += y*y;
        }
      }
      const score = xy / Math.sqrt(1e-15 + xx*yy) - .04 * Math.abs(start-expected)/radius;
      if (score > best) { best = score; match = start; }
    }
    compare(expected);
    for (let j = lo; j <= hi; j += stride) compare(j);
    const coarse = match;
    for (let j = Math.max(lo,coarse-stride); j <= Math.min(hi,coarse+stride); j++) compare(j);
    for (let ch = 0; ch < channels.length; ch++) {
      const src = channels[ch], dest = output[ch];
      for (let j = 0; j < overlap; j++)
        dest[pos+j] += (src[match+j] - dest[pos+j]) * fade[j];
      dest.set(src.subarray(match+overlap,match+count),pos+overlap);
    }
  }
  return output;
}

function run({channels,rate,length}) {
  return length ? stretch(channels,rate,length) : analyze(channels,rate);
}

if (typeof WorkerGlobalScope !== "undefined" && self instanceof WorkerGlobalScope) {
  self.onmessage = ({data}) => {
    try {
      const value = run(data);
      self.postMessage({value}, data.length ? value.map(c => c.buffer) : []);
    } catch (e) { self.postMessage({error:e.message}); }
  };
}

async function processAudio(buffer, length) {
  const rate = buffer.sampleRate;
  if (!Number.isFinite(rate) || rate < 8000 || rate > 192000 || ![1,2].includes(buffer.numberOfChannels) ||
      !buffer.length || Math.max(length || 0,buffer.length) > rate * secondsLimit)
    throw RangeError("Use mono or stereo audio within the project time limit.");
  const channels = Array.from({length:buffer.numberOfChannels}, (_,i) => buffer.getChannelData(i).slice());
  const data = {channels,rate,length};
  if (typeof Worker === "undefined") return run(data);
  const worker = new Worker(import.meta.url, {type:"module"});
  try {
    return await new Promise((resolve,reject) => {
      worker.onmessage = ({data}) => data.error ? reject(Error(data.error)) : resolve(data.value);
      worker.onerror = () => reject(Error("The audio worker could not start."));
      worker.postMessage(data, channels.map(c => c.buffer));
    });
  } finally { worker.terminate(); }
}

export async function analyzeAudio(buffer) {
  return processAudio(buffer);
}

export async function warpAudio(buffer, sourceBpm, targetBpm) {
  const ratio = adjustTempo(sourceBpm,1) / adjustTempo(targetBpm,1);
  if (ratio < .5 || ratio > 2) throw RangeError("Warp between half and double the source tempo.");
  const length = Math.round(buffer.length * ratio);
  const channels = await processAudio(buffer,length);
  const result = new AudioBuffer({length, numberOfChannels:channels.length, sampleRate:buffer.sampleRate});
  channels.forEach((c,i) => result.copyToChannel(c,i));
  return result;
}
