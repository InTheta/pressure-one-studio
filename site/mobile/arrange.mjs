// SPDX-License-Identifier: GPL-3.0-or-later
import { validateClips, secondsLimit } from "./wav.mjs";
import { beatGrid, defaultTempo, mixdown, rulerFactor, samplePeak, validTempo, zoomAt, zoomLimit } from "./timeline.mjs";

const $ = id => document.getElementById(id);
const peaks = new WeakMap();
// The desktop's default track color and its clip body over the dark grid.
export const trackColor = "#ff9939";
const clipBody = "#d48132", clipSelected = "#f0a05c";
// Low, middle and high band inks that stay readable on a clip's body. The split
// points and weights match the desktop's frequency colors.
const inks = [[109, 42, 38], [26, 77, 57], [38, 63, 112]];
const weights = [1, 1.96, 4.84];

export const trackName = track => track.name.replace(/\.(wav|mp3|flac)$/i, "") || track.name;
export const decibels = gain => gain > 0 ? (20 * Math.log10(gain)).toFixed(1).replace("-", "−") : "−∞";
export const audioIcon = '<svg aria-hidden="true" viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><path d="M2 6v4M5 4v8M8 2v12M11 5v6M14 7v2"/></svg>';

// Bound redraw work independently of stem length and zoom. Keep both channels.
function envelope(buffer) {
  if (peaks.has(buffer)) return peaks.get(buffer);
  const bins = new Float32Array(Math.min(8192, buffer.length));
  const bands = new Float32Array(bins.length * 3);
  const [slow, fast] = [250, 2500].map(hz => 1 - Math.exp(-2 * Math.PI * hz / buffer.sampleRate));
  for (let c = 0; c < buffer.numberOfChannels; c++) {
    const samples = buffer.getChannelData(c);
    const scale = bins.length / samples.length;
    let low = 0, low2 = 0, mid = 0, mid2 = 0;
    for (let i = 0; i < samples.length; i++) {
      const bin = Math.floor(i * scale);
      bins[bin] = Math.max(bins[bin], Math.abs(samples[i]));
      low += slow * (samples[i] - low);
      low2 += slow * (low - low2);
      const rest = samples[i] - low2;
      mid += fast * (rest - mid);
      mid2 += fast * (mid - mid2);
      bands[bin * 3] += low2 * low2;
      bands[bin * 3 + 1] += mid2 * mid2;
      bands[bin * 3 + 2] += (rest - mid2) ** 2;
    }
  }
  const found = { bins, bands };
  peaks.set(buffer, found);
  return found;
}
function ink(bands, from, to) {
  const shares = [0, 0, 0];
  for (let i = from; i < to; i++)
    for (let band = 0; band < 3; band++) shares[band] += bands[i * 3 + band] * weights[band];
  const all = shares[0] + shares[1] + shares[2];
  if (!all) return "#2b1c0f";
  return "rgb(" + [0, 1, 2].map(c => Math.round(shares.reduce((sum, share, band) => sum + share * inks[band][c], 0) / all)) + ")";
}

export const clipsFor = track => track.clips ?? [{ start: 0, offset: 0, length: track.buffer.duration }];
const end = clip => clip.start + clip.length;
export const trackEnd = track => end(clipsFor(track).at(-1));

// A single schedule drives both the transport and the WAV bounce. Seeking
// into a clip skips elapsed samples without shifting later clips forward.
export function schedule(context, track, gain, when, from) {
  const sources = [];
  for (const clip of clipsFor(track)) {
    const skip = Math.max(0, from - clip.start);
    const offset = clip.offset + skip;
    const length = Math.min(clip.length - skip, track.buffer.duration - offset);
    if (length <= 0) continue;
    const source = context.createBufferSource();
    source.buffer = track.buffer;
    source.connect(gain);
    source.start(when + Math.max(0, clip.start - from), offset, length);
    sources.push(source);
  }
  return sources;
}

export function editedClips(track, index, action, value) {
  const clips = clipsFor(track).slice(), clip = clips[index];
  if (!clip) return;
  const cut = value - clip.start;
  const first = { ...clip, length: cut };
  const last = { start: value, offset: clip.offset + cut, length: clip.length - cut };
  switch (action) {
    case "split": clips.splice(index, 1, first, last); break;
    case "trimIn": clips[index] = last; break;
    case "trimOut": clips[index] = first; break;
    case "move": clips[index] = { ...clip, start: value }; break;
    case "duplicate":
      // Insert a repeat and ripple the rest of this lane only.
      for (let i = index + 1; i < clips.length; i++)
        clips[i] = { ...clips[i], start: clips[i].start + clip.length };
      clips.splice(index + 1, 0, { ...clip, start: end(clip) });
      break;
    case "delete": clips.splice(index, 1); break;
    case "restore":
      if (track.clips) return clipsFor({ buffer: track.buffer });
      return;
    default: return;
  }
  if (["split", "trimIn", "trimOut"].includes(action) && !(cut > 0 && cut < clip.length)) return;
  if (action === "move" && value === clip.start) return;
  try { return validateClips(clips, track.buffer.duration); }
  catch { return; }
}

export function waveform(canvas, track, index, total, zoom = 1, left = 0, selected = -1, preview) {
  const ctx = canvas.getContext("2d");
  const { bins, bands } = envelope(track.buffer);
  const width = canvas.width, height = canvas.height;
  const pixels = width * zoom / total;
  const step = bins.length / (pixels * track.buffer.duration);
  const labels = height >= 80;
  ctx.clearRect(0, 0, width, height);
  (preview || clipsFor(track)).forEach((clip, i) => {
    const origin = clip.start * pixels - left * width;
    const x1 = Math.max(0, origin), x2 = Math.min(width, origin + clip.length * pixels - 1);
    if (x2 <= x1) return;
    ctx.save();
    ctx.beginPath();
    ctx.roundRect(origin, 0, clip.length * pixels - 1, height, 8);
    ctx.clip();
    ctx.fillStyle = i === selected ? clipSelected : clipBody;
    ctx.fillRect(x1, 0, x2 - x1, height);
    if (labels) {
      ctx.fillStyle = i === selected ? "#ffffff33" : "#ffffff1c";
      ctx.fillRect(x1, 0, x2 - x1, 26);
      ctx.fillStyle = "#0b0e0d2e";
      ctx.fillRect(x1, 25, x2 - x1, 1);
    }
    const top = labels ? 26 : 0, mid = (height + top) / 2;
    ctx.fillStyle = "#0b0e0d66";
    ctx.fillRect(x1, mid - 1, x2 - x1, 1);
    for (let x = x1; x < x2; x += 3) {
      const from = (x - origin + clip.offset * pixels) * step;
      const first = Math.max(0, Math.floor(from)), last = Math.min(bins.length, Math.ceil(from + step * 3));
      let peak = 0;
      // Closer than the stored peaks, read the samples themselves.
      if (step * 3 < 1) {
        const time = (x - origin) / pixels + clip.offset;
        peak = samplePeak(track.buffer, time, time + 3 / pixels);
      } else for (let j = first; j < last; j++) peak = Math.max(peak, bins[j]);
      const h = Math.sqrt(peak) * (height - mid - 3);
      if (h < 1) continue;
      ctx.fillStyle = ink(bands, first, last);
      ctx.fillRect(x, mid - h, 3, h * 2);
    }
    if (labels) {
      ctx.fillStyle = "#0b0e0d";
      ctx.font = "600 22px Manrope, system-ui";
      ctx.fillText(trackName(track), Math.max(origin, 0) + 12, 23);
      if (i === selected) {
        ctx.beginPath();
        ctx.roundRect(origin + 1, 1, clip.length * pixels - 3, height - 2, 7);
        ctx.strokeStyle = "#edf2ef";
        ctx.lineWidth = 3;
        ctx.stroke();
      }
    }
    ctx.restore();
  });
}

const rulerSteps = [.1, .25, .5, 1, 2, 5, 10, 15, 30, 60];
function stamp(seconds, fine) {
  const whole = Math.floor(seconds + 1e-6);
  return Math.floor(whole / 60) + ":" + String(whole % 60).padStart(2, "0") +
    (fine ? Math.abs(seconds - whole).toFixed(2).slice(1) : "");
}

// The span is the time across the stage at 1x. It can exceed the mix duration.
// The project owns the tempo through `tempo` and `setTempo`. Without them it lasts until the next mix.
export function timeline({ position, duration, span = duration, seek, check, toggle, setLevel, level, edited, audition,
  tempo = () => localTempo, setTempo = bpm => { localTempo = bpm; } }) {
  let tracks = [], zoom = 1, left = 0, drag, localTempo = defaultTempo;
  // Away from a moving playhead by choice, until it returns to view or jumps.
  let away = false, last = 0;
  const stage = $("stage"), labels = $("laneLabels");
  const clamp = x => Math.max(0, Math.min(x, zoom - 1));
  const master = document.createElement("div");
  master.id = "masterLane";
  master.innerHTML = '<canvas role="img"></canvas>';
  const masterHead = document.createElement("div");
  masterHead.id = "masterHead";
  masterHead.innerHTML = '<strong>Main</strong><output id="masterPeak" aria-live="off" title="Highest peak of the audible clips, before returns and mastering"></output>' +
    '<label title="Project tempo. Sets the bar and beat lines in 4/4. Audio keeps its timing."><input id="projectTempo" type="number" min="20" max="400" step="any" inputmode="decimal" aria-label="Project tempo in BPM"><span aria-hidden="true">BPM</span></label>';
  $("lanes").before(master);
  labels.before(masterHead);
  $("ruler").title = "Drag down to zoom in, up to zoom out. Drag sideways to scrub.";
  const mix = mixdown(() => paintMaster());
  const bpm = () => validTempo(tempo()) ? tempo() : defaultTempo;
  $("projectTempo").onchange = () => {
    const value = Math.round($("projectTempo").valueAsNumber * 100) / 100;
    if (validTempo(value) && value !== bpm()) {
      check();
      setTempo(value);
    }
    // Restore the last tempo after an entry out of range.
    $("projectTempo").value = bpm();
    paint();
  };
  const tools = document.createElement("div");
  tools.className = "clipTools";
  tools.setAttribute("role", "group");
  tools.setAttribute("aria-label", "Clip editing");
  tools.innerHTML = `
    <button id="audition" title="Audition just the selected clip" aria-label="Audition selected clip"><svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"><path d="M3 17v-5a9 9 0 0 1 18 0v5M3 14h5v7H5a2 2 0 0 1-2-2zM21 14h-5v7h3a2 2 0 0 0 2-2z"/></svg><span>Audition</span></button>
    <button id="moveMode" aria-pressed="false" title="Drag a clip to move it in its lane">Move</button>
    <button id="split" title="Split at playhead">Split</button>
    <button id="trimIn" title="Trim start to playhead">Trim in</button>
    <button id="trimOut" title="Trim end to playhead">Trim out</button>
    <button id="duplicate" title="Repeat clip and shift following clips on this track">Duplicate</button>
    <button id="delete" title="Remove clip, keeping at least one per lane">Delete</button>
    <button id="undoClip" title="Undo clip edit" aria-label="Undo clip edit">&#8630;</button>
    <button id="redoClip" title="Redo clip edit" aria-label="Redo clip edit">&#8631;</button>`;
  const inspector = document.createElement("div");
  inspector.className = "clipInfo";
  inspector.innerHTML = `
    <select id="clipList" aria-label="Selected clip"></select>
    <label>Start (s)<input type="number" id="clipStart" min="0" max="360" step="0.01"></label>
    <button id="place">Set start</button>
    <output id="clipLength"></output>
    <button id="restore" title="Restore the entire original stem at zero">Reset lane</button>`;
  const help = document.createElement("p");
  help.id = "clipHelp";
  $("arrangement").prepend(tools);
  $("arrangement").append(inspector, help);
  // The floating prompt sits above the clip tools, however many rows they take.
  const clipSpace = new ResizeObserver(() => {
    $("arrangement").classList.toggle("roomy", $("arrangement").clientWidth >= 1010);
    const height = $("arrangement").getBoundingClientRect().bottom - tools.getBoundingClientRect().top;
    $("workspace").style.setProperty("--tools", tools.offsetHeight ? Math.max(0, height) + "px" : "0px");
  });
  for (const element of [$("arrangement"), tools, inspector]) clipSpace.observe(element);
  let lane = 0, index = 0, moving = false, preview, previous = [], future = [];
  function mode(value) {
    moving = value;
    $("moveMode").setAttribute("aria-pressed", value);
    stage.classList.toggle("moving", value);
    help.textContent = value ?
      "Drag a clip horizontally to move it. Clips stay between their neighbours. Use Set start for exact timing." :
      "Tap a clip to select and seek. Drag to scrub. Split and trim at the playhead. Duplicate shifts later clips in this lane.";
  }
  $("moveMode").onclick = () => mode(!moving);
  const selection = () => tracks[lane] && { lane, index, clip: clipsFor(tracks[lane])[index] };
  function syncAudition() {
    $("audition").disabled = !tracks[lane] || !level(tracks[lane]);
    $("audition").title = $("audition").disabled ? "Make this track audible in the mixer first" : "Audition just the selected clip";
  }
  $("audition").onclick = () => {
    check();
    if (tracks[lane] && level(tracks[lane])) audition(tracks[lane], selection().clip);
  };
  function describe() {
    syncAudition();
    const selected = selection();
    $("clipList").replaceChildren();
    $("clipStart").value = $("clipLength").textContent = "";
    if (!selected) return;
    tracks.forEach((track, i) => clipsFor(track).forEach((clip, j) => {
      const option = document.createElement("option");
      option.textContent = (i + 1) + ". " + track.name + " / Clip " + (j + 1);
      option.value = i + "," + j;
      option.selected = lane === i && index === j;
      $("clipList").append(option);
    }));
    $("clipStart").value = +selected.clip.start.toFixed(6);
    $("clipLength").textContent = selected.clip.length.toFixed(3) + " s";
    $("undoClip").disabled = !previous.length;
    $("redoClip").disabled = !future.length;
    for (const action of ["duplicate", "delete", "restore"])
      $(action).disabled = !editedClips(tracks[lane], index, action);
    mark();
  }
  // The selected track is lit in its header and its channel strip.
  function mark() {
    [...labels.children].forEach((row, i) => row.classList.toggle("selected", i === lane));
    [...$("tracks").children].forEach((strip, i) => strip.classList.toggle("selected", i === lane));
  }
  // Scroll only the two panes. Scrolling the document on a phone can hide the edit controls.
  function revealLane(source) {
    const timeline = stage.closest(".timeline"), mixer = $("tracks");
    if (source !== "lane" && timeline.scrollHeight > timeline.clientHeight) {
      const row = labels.children[lane].getBoundingClientRect();
      const top = master.getBoundingClientRect().bottom, bottom = timeline.getBoundingClientRect().bottom;
      timeline.scrollTop += Math.min(0, row.top - top) + Math.max(0, row.bottom - bottom);
    }
    if (source !== "mixer" && mixer.scrollWidth > mixer.clientWidth && mixer.children[lane]) {
      const strip = mixer.children[lane].getBoundingClientRect(), box = mixer.getBoundingClientRect();
      mixer.scrollLeft += Math.min(0, strip.left - box.left) + Math.max(0, strip.right - box.right);
    }
  }
  function select(next, source = "mixer") {
    if (next === lane || !tracks[next]) return;
    lane = next;
    index = 0;
    describe();
    revealLane(source);
    paint();
  }
  $("clipList").onchange = () => {
    check();
    [lane, index] = $("clipList").value.split(",").map(Number);
    go(selection().clip.start);
    describe();
    revealLane();
    paint();
  };
  const snapshot = () => ({ lane, index, clips: tracks.map(t => t.clips) });
  function commit(showStart = false) {
    preview = drag = undefined;
    describe();
    edited();
    revealLane();
    // Edits can change the span. If the selected clip disappeared from view,
    // leave a little context before its start without moving the playhead.
    const clip = selection().clip, visible = span() / Math.min(zoom, zoomLimit(span()));
    if (clip.start >= (left + 1) * visible || end(clip) <= left * visible || (showStart && clip.start < left * visible)) {
      look({ left: clip.start / visible - .1 });
    } else paint();
  }
  function edit(action, value = position()) {
    if ($("desk").disabled || !tracks.length) return false;
    check();
    const clips = editedClips(tracks[lane], index, action, value);
    if (!clips) return false;
    previous.push(snapshot());
    if (previous.length > 64) previous.shift();
    future = [];
    tracks[lane].clips = action === "restore" ? undefined : clips;
    if (action === "duplicate" || action === "split") index++;
    index = Math.min(index, clips.length - 1);
    commit();
    return true;
  }
  function history(from, to) {
    if ($("desk").disabled || !from.length) return false;
    check();
    to.push(snapshot());
    const state = from.pop();
    lane = state.lane;
    index = state.index;
    tracks.forEach((t, i) => { t.clips = state.clips[i]; });
    commit(true);
    return true;
  }
  const undo = () => history(previous, future);
  const redo = () => history(future, previous);
  $("undoClip").onclick = undo;
  $("redoClip").onclick = redo;
  for (const action of ["split", "trimIn", "trimOut", "delete", "duplicate", "restore"])
    $(action).onclick = () => edit(action);
  $("place").onclick = () => {
    const field = $("clipStart");
    if (!edit("move", field.valueAsNumber)) {
      field.setCustomValidity("Enter a different start between neighbouring clips and within six minutes.");
      field.reportValidity();
      field.setCustomValidity("");
    }
  };
  $("clipStart").onkeydown = event => {
    if (event.key === "Enter") { event.preventDefault(); $("place").click(); }
  };
  stage.tabIndex = 0;
  stage.setAttribute("role", "group");
  stage.setAttribute("aria-label", "Timeline");
  stage.setAttribute("aria-describedby", "clipHelp clipKeys");
  const keys = document.createElement("p");
  keys.id = "clipKeys";
  keys.textContent = "With the timeline focused, use Space to play or pause, Left and Right to seek, Up and Down to choose a track, M to mute, A to audition, S to split, Delete to remove a clip, Plus and Minus to zoom, Escape to exit Move mode, and Ctrl or Cmd + Z to undo. Add Shift to redo.";
  $("arrangement").append(keys);
  stage.onkeydown = event => {
    if (event.target !== stage || event.altKey || $("desk").disabled || !tracks.length || drag) return;
    const key = event.key.toLowerCase();
    let action;
    if (event.metaKey || event.ctrlKey) {
      if (key === "z") action = event.shiftKey ? redo : undo;
    } else {
      const step = event.shiftKey ? 1 : .1;
      action = ({
        " ": () => $("play").click(),
        arrowleft: () => go(position() - step),
        arrowright: () => go(position() + step),
        "+": () => resize(2),
        "=": () => resize(2),
        "-": () => resize(.5),
        arrowup: () => select(lane - 1, "keys"),
        arrowdown: () => select(lane + 1, "keys"),
        delete: () => $("delete").click(),
        backspace: () => $("delete").click(),
        escape: () => moving && mode(false),
        home: () => go(0),
        end: () => go(duration()),
        a: () => $("audition").click(),
        m: () => toggle(lane, "mute"),
        s: () => $("split").click(),
      })[key];
    }
    if (typeof action !== "function") return;
    event.preventDefault();
    if (!event.repeat || key.startsWith("arrow")) action();
  };
  function go(seconds) {
    away = false;
    seek(seconds);
  }
  // Move the view without moving the playhead.
  function look(next) {
    zoom = next.zoom ?? zoom;
    left = clamp(next.left);
    away = true;
    paint();
  }
  function paintMaster() {
    const canvas = master.firstChild, width = stage.clientWidth;
    const total = span(), visible = total / zoom, from = left * visible;
    mix.request(tracks.map(track => ({ buffer: track.buffer, gain: level(track), clips: clipsFor(track) })),
      duration(), from, visible, Math.ceil(Math.min(4096, Math.max(300, width * 2)) / 3));
    const highest = mix.highest();
    const text = highest === undefined ? "" : decibels(highest) + " dB";
    if ($("masterPeak").textContent !== text) $("masterPeak").textContent = text;
    $("masterPeak").classList.toggle("over", highest > 1);
    canvas.setAttribute("aria-label", "Main mix waveform before returns" + (text ? ", highest peak " + text : ", empty"));
    if (!width) return;
    canvas.width = Math.min(4096, Math.max(300, width * 2));
    canvas.height = canvas.clientHeight * 2;
    const ctx = canvas.getContext("2d"), middle = canvas.height / 2, column = visible * 3 / canvas.width;
    ctx.fillStyle = "#4fe0a64d";
    ctx.fillRect(0, middle - 1, canvas.width, 1);
    if (highest === undefined) return;
    for (let x = 0; x < canvas.width; x += 3) {
      const time = from + x / 3 * column;
      if (time >= duration()) break;
      const peak = mix.peak(time, time + column);
      const h = Math.sqrt(Math.min(1, peak)) * (middle - 3);
      if (h < 1) continue;
      // Above full scale the WAV export clips, so show where.
      ctx.fillStyle = peak > 1 ? "#ff6472" : "#4fe0a6";
      ctx.fillRect(x, middle - h, 3, h * 2);
    }
  }
  function paint() {
    const limit = zoomLimit(span());
    zoom = Math.min(zoom, limit);
    left = clamp(left);
    if (document.activeElement !== $("projectTempo") || drag) $("projectTempo").value = bpm();
    const width = stage.clientWidth;
    if (!width) {
      paintMaster();
      return $("ruler").replaceChildren();
    }
    const total = span(), visible = total / zoom, from = left * visible;
    $("scale").textContent = (zoom < 10 ? Math.round(zoom * 10) / 10 : Math.round(zoom)) + "×";
    $("outward").disabled = zoom === 1;
    $("inward").disabled = zoom >= limit;
    $("earlier").disabled = left <= 0;
    $("later").disabled = left >= zoom - 1;
    const pixels = width / visible;
    const step = rulerSteps.find(s => s * pixels >= 64) ?? 120;
    const marks = [];
    for (let i = Math.ceil(from / step - 1e-6); i * step < from + visible; i++) {
      const label = document.createElement("span");
      label.textContent = stamp(i * step, step < 1);
      label.style.left = (i * step - from) * pixels + "px";
      marks.push(label);
    }
    // Bars and beats above, minutes and seconds below. The grid follows the bars.
    const grid = beatGrid(bpm(), from, visible, width);
    for (const mark of grid.marks) {
      const label = document.createElement("b");
      label.textContent = mark.label;
      label.classList.toggle("bar", mark.bar);
      label.style.left = mark.x + "px";
      marks.push(label);
    }
    $("ruler").replaceChildren(...marks);
    stage.style.setProperty("--step", grid.step * pixels + "px");
    stage.style.setProperty("--shift", -(from % (2 * grid.step)) * pixels + "px");
    paintMaster();
    if (!tracks.length) {
      $("needle").style.left = "0%";
      $("needle").hidden = left > 0;
      return;
    }
    $("lanes").querySelectorAll("canvas").forEach((canvas, i) => {
      canvas.width = Math.min(4096, Math.max(300, width * 2));
      canvas.height = canvas.clientHeight * 2;
      waveform(canvas, tracks[i], i, total, zoom, left, i === lane ? index : -1, i === lane && preview);
    });
    tick(false);
  }
  function tick(follow) {
    if (!tracks.length || $("arrangement").hidden) return;
    const clip = selection().clip, now = position();
    const outside = now - clip.start < 1 / 48000 || end(clip) - now < 1 / 48000;
    for (const action of ["split", "trimIn", "trimOut"]) {
      const disabled = outside || (action === "split" && clipsFor(tracks[lane]).length >= 64);
      if ($(action).disabled !== disabled) $(action).disabled = disabled;
    }
    const point = now / span() * zoom;
    if ((point >= left && point < left + 1) || now < last || now - last > .5) away = false;
    last = now;
    if (follow && !drag && !away && (point < left || point >= left + 1) && left !== clamp(point)) {
      left = clamp(point);
      paint();
      return;
    }
    $("needle").style.left = Math.min(99.8, point - left < 0 ? 0 : (point - left) * 100) + "%";
    $("needle").hidden = point < left || point > left + 1;
  }
  function sync() {
    if (tracks.length !== labels.childElementCount) return;
    syncAudition();
    [...labels.children].forEach((row, i) => {
      const track = tracks[i];
      const volume = row.querySelector("input");
      volume.value = Math.round(track.gain * 100);
      volume.style.setProperty("--level", volume.value / 1.5 + "%");
      volume.setAttribute("aria-valuetext", decibels(track.gain) + " dB");
      row.querySelector("output").textContent = decibels(track.gain);
      for (const key of ["mute", "solo"]) row.querySelector("." + key).setAttribute("aria-pressed", track[key]);
      $("lanes").children[i].classList.toggle("silent", !level(track));
    });
    paintMaster();
  }
  function reset(next = []) {
    if (tracks.length === next.length && tracks.length && tracks.every((t, i) => t === next[i])) {
      mark();
      sync();
      paint();
      return;
    }
    tracks = next.slice();
    if (!tracks.length) localTempo = defaultTempo;
    away = false;
    last = 0;
    previous = [];
    future = [];
    lane = index = 0;
    drag = preview = undefined;
    mode(false);
    left = 0;
    zoom = 1;
    labels.replaceChildren();
    $("lanes").replaceChildren();
    $("ruler").replaceChildren();
    $("needle").hidden = true;
    $("needle").style.removeProperty("left");
    $("scale").textContent = "";
    $("arrangement").classList.toggle("empty", !tracks.length);
    tracks.forEach((track, i) => {
      const row = document.createElement("div");
      row.innerHTML = '<div class="name">' + audioIcon + '<strong></strong></div><div class="row"><button class="mute"><b></b><span>M</span></button><button class="solo">S</button>' +
        '<label><input type="range" min="0" max="150"><output></output></label></div><span class="meter" aria-hidden="true"><i class="signal"></i><i class="signal"></i></span>';
      row.querySelector("strong").textContent = trackName(track);
      row.querySelector("strong").title = track.name;
      row.querySelector("b").textContent = i + 1;
      row.onpointerdown = () => select(i, "lane");
      const volume = row.querySelector("input");
      volume.setAttribute("aria-label", "Track level for " + track.name);
      volume.oninput = () => setLevel(i, volume.value);
      volume.ondblclick = () => setLevel(i, 100);
      for (const key of ["mute", "solo"]) {
        const button = row.querySelector("." + key);
        button.title = key === "mute" ? "Mute" : "Solo";
        button.setAttribute("aria-label", button.title + " " + track.name);
        button.onclick = () => toggle(i, key);
      }
      labels.append(row);
      const canvas = document.createElement("canvas");
      $("lanes").append(canvas);
    });
    describe();
    sync();
    paint();
  }
  function resize(factor) {
    // Center the playhead.
    const next = Math.max(1, Math.min(zoomLimit(span()), zoom * factor));
    look({ zoom: next, left: Math.max(0, Math.min(next - 1, position() / span() * next - .5)) });
  }
  $("inward").onclick = () => resize(2);
  $("outward").onclick = () => resize(.5);
  $("earlier").onclick = () => look({ left: left - .5 });
  $("later").onclick = () => look({ left: left + .5 });
  function across(event) {
    const box = stage.getBoundingClientRect();
    return Math.min(1, Math.max(0, (event.clientX - box.left) / box.width));
  }
  const at = event => (left + across(event)) * span() / zoom;
  stage.addEventListener("wheel", event => {
    if ($("desk").disabled) return;
    const pixels = event.deltaMode ? 33 : 1;
    const sideways = event.shiftKey && !event.deltaX ? event.deltaY : event.deltaX;
    if (event.ctrlKey || event.metaKey) {
      event.preventDefault();
      if (!drag) look(zoomAt({ zoom, left }, across(event), Math.exp(-event.deltaY * pixels / 200), zoomLimit(span())));
    } else if (Math.abs(sideways) > Math.abs(event.shiftKey ? 0 : event.deltaY)) {
      event.preventDefault();
      if (!drag) look({ left: left + sideways * pixels / stage.clientWidth });
    }
  }, { passive: false });
  stage.onpointerdown = event => {
    if (event.target.closest("button") || !event.isPrimary || event.button !== 0 || $("desk").disabled) return;
    const ruler = $("ruler").contains(event.target);
    if (!tracks.length && !ruler) return;
    check();
    stage.focus({ preventScroll: true });
    if (ruler) {
      // The first direction decides between zoom and scrub, as on the desktop.
      stage.setPointerCapture(event.pointerId);
      drag = { id: event.pointerId, ruler, x: event.clientX, y: event.clientY, zoom, left, anchor: across(event), time: at(event) };
      return;
    }
    const i = [...$("lanes").children].indexOf(event.target);
    const time = at(event);
    const j = i < 0 ? -1 : clipsFor(tracks[i]).findIndex(c => c.start <= time && time < end(c));
    if (i >= 0) {
      lane = i;
      index = j >= 0 ? j : Math.min(index, clipsFor(tracks[i]).length - 1);
      describe();
      revealLane("lane");
      paint();
    }
    stage.setPointerCapture(event.pointerId);
    drag = { id: event.pointerId, time, move: moving && j >= 0 };
    if (!drag.move) go(time);
  };
  stage.onpointermove = event => {
    if (drag?.id !== event.pointerId || $("desk").disabled) return;
    check();
    if (drag.ruler) {
      const dx = event.clientX - drag.x, dy = event.clientY - drag.y;
      if (!drag.axis && Math.max(Math.abs(dx), Math.abs(dy)) < 4) return;
      drag.axis ??= Math.abs(dy) > Math.abs(dx) ? "zoom" : "scrub";
      stage.classList.toggle("zooming", drag.axis === "zoom");
      // Always from the press, so that dragging back restores the view.
      if (drag.axis === "zoom") return look(zoomAt(drag, drag.anchor, rulerFactor(dy), zoomLimit(span())));
      return tracks.length ? go(at(event)) : undefined;
    }
    if (!drag.move) return go(at(event));
    const clips = clipsFor(tracks[lane]);
    const min = index ? end(clips[index - 1]) : 0;
    const max = (clips[index + 1]?.start ?? secondsLimit) - clips[index].length;
    const value = Math.round((clips[index].start + at(event) - drag.time) * 100) / 100;
    preview = editedClips(tracks[lane], index, "move", Math.max(min, Math.min(max, value)));
    paint();
  };
  stage.onpointerup = event => {
    if (drag?.id !== event.pointerId) return;
    if (drag.ruler && !drag.axis && tracks.length) go(drag.time);
    if (preview) edit("move", preview[index].start);
    else drag = undefined;
  };
  stage.onlostpointercapture = () => {
    drag = preview = undefined;
    stage.classList.remove("zooming");
    paint();
  };
  new ResizeObserver(paint).observe(stage);
  return { reset, sync, tick, paint, edit, undo, redo, selection, select };
}
