// SPDX-License-Identifier: GPL-3.0-or-later
// Timeline math and the Main lane's mix waveform. Nothing here touches the page.
export const beatsPerBar = 4;
export const defaultTempo = 120;
export const validTempo = bpm => Number.isFinite(bpm) && bpm >= 20 && bpm <= 400;

// Down zooms in, up zooms out, at the desktop ruler's rate.
export const rulerFactor = dy => Math.exp(dy * .012);
// At least 8x, and close enough to show one second of a long mix.
export const zoomLimit = total => Math.max(8, total);

// Zoom is the mix span over the visible span. Left is counted in screens. The time
// under `fraction` of the screen stays there unless the view meets an end of the mix.
export function zoomAt({ zoom, left }, fraction, factor, limit) {
  const next = Math.max(1, Math.min(limit, zoom * factor));
  return { zoom: next, left: Math.max(0, Math.min(next - 1, (left + fraction) * next / zoom - fraction)) };
}

// Steps in beats. Each divides into four on the grid, always on a beat or a sixteenth.
export function beatGrid(bpm, from, visible, width, gap = 52) {
  const beat = 60 / bpm, pixels = width / visible * beat;
  let step = [.25, 1].find(s => s * pixels >= gap) ?? beatsPerBar;
  while (step * pixels < gap) step *= 2;
  const marks = [];
  for (let i = Math.max(0, Math.ceil(from / beat / step - 1e-6)); i * step * beat < from + visible; i++) {
    const at = i * step;
    marks.push({ label: beatLabel(at), x: (at * beat - from) / visible * width, bar: at % beatsPerBar === 0 });
  }
  return { step: step * beat, marks };
}
export function beatLabel(beats) {
  const beat = Math.floor(beats % beatsPerBar), part = Math.round(beats % 1 * 4);
  return Math.floor(beats / beatsPerBar) + 1 + (beat || part ? "." + (beat + 1) : "") + (part ? "." + (part + 1) : "");
}

// The largest sample of either channel in part of a source, in seconds.
export function samplePeak(buffer, from, to) {
  const first = Math.max(0, Math.floor(from * buffer.sampleRate));
  const last = Math.min(buffer.length, Math.max(first + 1, Math.ceil(to * buffer.sampleRate)));
  let peak = 0;
  for (let c = 0; c < buffer.numberOfChannels; c++) {
    const samples = buffer.getChannelData(c);
    for (let i = first; i < last; i++) peak = Math.max(peak, Math.abs(samples[i]));
  }
  return peak;
}

// Sum the samples as the WAV export does, so that phase counts. Each part is
// { buffer, gain, clips }. Yields between blocks so that a caller can share the thread.
export function* mixPeaks(parts, from, seconds, columns, rate = 48000) {
  const first = Math.round(from * rate), total = Math.max(1, Math.round(seconds * rate));
  const peaks = new Float32Array(Math.min(columns, total)), block = 16384;
  const sums = [new Float32Array(block), new Float32Array(block)];
  for (let done = 0; done < total; done += block) {
    const size = Math.min(block, total - done), start = first + done;
    for (const sum of sums) sum.fill(0);
    for (const { buffer, gain, clips } of parts) {
      if (!gain) continue;
      const ratio = buffer.sampleRate / rate;
      for (const clip of clips) {
        const begin = Math.round(clip.start * rate);
        const a = Math.max(start, begin), b = Math.min(start + size, begin + Math.round(clip.length * rate));
        if (a >= b) continue;
        const source = clip.offset * buffer.sampleRate;
        sums.forEach((sum, side) => {
          // A mono source plays at full level on both sides.
          const samples = buffer.getChannelData(Math.min(side, buffer.numberOfChannels - 1));
          if (ratio === 1) {
            const shift = Math.round(source) - begin, stop = Math.min(b, samples.length - shift);
            for (let n = a; n < stop; n++) sum[n - start] += samples[n + shift] * gain;
          } else for (let n = a; n < b; n++) sum[n - start] += (samples[Math.round(source + (n - begin) * ratio)] ?? 0) * gain;
        });
      }
    }
    for (let n = 0; n < size; n++) {
      const column = Math.floor((done + n) * peaks.length / total);
      peaks[column] = Math.max(peaks[column], Math.abs(sums[0][n]), Math.abs(sums[1][n]));
    }
    yield;
  }
  return peaks;
}

const later = resume => setTimeout(resume, 0);
// Keep an overview of the whole mix, plus a finer pass over the visible part when zoomed in.
// Work runs in short slices. A finished overview shows until the next one is ready.
export function mixdown(changed, { wait = later, now = () => performance.now(), bins = 4096 } = {}) {
  const ids = new WeakMap();
  let next = 0, wanted, overview, detail, job, sources = "";
  const id = buffer => ids.get(buffer) ?? (ids.set(buffer, ++next), next);
  function start() {
    const { parts, key, duration, view } = wanted;
    if (overview?.key !== key) job = { key, from: 0, seconds: duration, whole: true };
    else if (view && detail?.key !== view.key) {
      if (job?.key === view.key) return;
      job = { ...view };
    }
    else return job = undefined;
    job.work = mixPeaks(parts, job.from, job.seconds, job.whole ? bins : job.columns);
    const current = job;
    wait(() => pump(current));
  }
  function pump(current) {
    if (current !== job) return;
    const until = now() + 10;
    let result;
    do result = job.work.next(); while (!result.done && now() < until);
    if (!result.done) return wait(() => pump(current));
    const { key, from, seconds, whole } = job;
    const found = { key, from, seconds, peaks: result.value };
    if (whole) found.peak = found.peaks.reduce((a, b) => Math.max(a, b), 0);
    if (whole) overview = found; else detail = found;
    start();
    changed();
  }
  return {
    // Parts are { buffer, gain, clips }. An empty list drops every reference to the audio.
    request(parts, duration, from = 0, visible = duration, columns = 0) {
      if (!parts.length || !(duration > 0)) {
        wanted = overview = detail = job = undefined;
        sources = "";
        return;
      }
      const list = parts.map(part => id(part.buffer)).join();
      if (list !== sources) overview = detail = job = undefined;
      sources = list;
      const key = JSON.stringify([duration, parts.map(({ buffer, gain, clips }) => [id(buffer), gain, gain ? clips : 0])]);
      const seconds = Math.min(visible, duration - from);
      const fine = columns && seconds > 0 && visible / columns < duration / bins;
      wanted = { parts, key, duration, view: fine &&
        { key: key + [from, visible, columns], from, seconds, columns: Math.ceil(columns * seconds / visible) } };
      // Let a running overview finish, or a held fader would never show a result.
      if (!job || !job.whole) start();
    },
    // The loudest sample between two times, from the finest finished pass that covers them.
    peak(from, to) {
      const pass = detail && detail.key === wanted?.view?.key ? detail : overview;
      if (!pass) return 0;
      const scale = pass.peaks.length / pass.seconds;
      const first = Math.max(0, Math.floor((from - pass.from) * scale + 1e-6));
      const last = Math.min(pass.peaks.length, Math.max(first + 1, Math.ceil((to - pass.from) * scale - 1e-6)));
      let peak = 0;
      for (let i = first; i < last; i++) peak = Math.max(peak, pass.peaks[i]);
      return peak;
    },
    highest: () => overview?.peak,
    get settled() { return !job; }
  };
}
