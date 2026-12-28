// SPDX-License-Identifier: GPL-3.0-or-later
import { validateClips, secondsLimit } from "./wav.mjs";

const $ = id => document.getElementById(id);
const peaks = new WeakMap();
const colors = ["#ff9c48", "#50deb0", "#8db6ff", "#d5a3ff", "#f4c75b", "#68d6e7", "#ff879b", "#b4dc74"];
export const trackColor = index => colors[index % colors.length];

// Bound redraw work independently of stem length and zoom. Keep both channels.
function envelope(buffer) {
  if (peaks.has(buffer)) return peaks.get(buffer);
  const bins = new Float32Array(Math.min(8192, buffer.length));
  for (let c = 0; c < buffer.numberOfChannels; c++) {
    const samples = buffer.getChannelData(c);
    const scale = bins.length / samples.length;
    for (let i = 0; i < samples.length; i++) {
      const bin = Math.floor(i * scale);
      bins[bin] = Math.max(bins[bin], Math.abs(samples[i]));
    }
  }
  peaks.set(buffer, bins);
  return bins;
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
  const bins = envelope(track.buffer);
  const width = canvas.width, height = canvas.height;
  const pixels = width * zoom / total;
  const step = bins.length / (pixels * track.buffer.duration);
  const color = trackColor(index);
  const labels = height > 80;
  ctx.clearRect(0, 0, width, height);
  (preview || clipsFor(track)).forEach((clip, i) => {
    const origin = clip.start * pixels - left * width;
    const x1 = Math.max(0, origin), x2 = Math.min(width, origin + clip.length * pixels - 1);
    if (x2 <= x1) return;
    ctx.save();
    ctx.beginPath();
    ctx.rect(x1, 0, x2 - x1, height);
    ctx.clip();
    ctx.fillStyle = color;
    ctx.globalAlpha = i === selected ? .27 : .12;
    ctx.fillRect(x1, 0, x2 - x1, height);
    ctx.globalAlpha = 1;
    const top = labels ? 36 : 0, mid = (height + top) / 2;
    for (let x = x1; x < x2; x += 3) {
      const from = (x - origin + clip.offset * pixels) * step;
      let peak = 0;
      for (let j = Math.floor(from); j < Math.min(bins.length, Math.ceil(from + step * 3)); j++)
        peak = Math.max(peak, bins[j]);
      const h = Math.max(1, Math.sqrt(peak) * (height - mid - 3));
      ctx.fillRect(x, mid - h, 2, h * 2);
    }
    if (labels) {
      ctx.globalAlpha = i === selected ? 1 : .83;
      ctx.fillRect(x1, 0, x2 - x1, top);
      ctx.globalAlpha = 1;
      ctx.fillStyle = "#10181b";
      ctx.font = "bold 22px system-ui";
      ctx.fillText((i + 1) + "   " + track.name, x1 + 12, 26);
      ctx.strokeStyle = i === selected ? "#ffffff" : color;
      ctx.lineWidth = i === selected ? 5 : 2;
      ctx.strokeRect(x1, 0, x2 - x1, height);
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
export function timeline({ position, duration, span = duration, seek, check, toggle, level, edited, audition }) {
  let tracks = [], zoom = 1, left = 0, drag;
  const stage = $("stage"), labels = $("laneLabels");
  const clamp = x => Math.max(0, Math.min(x, zoom - 1));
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
    [...labels.children].forEach((row, i) => row.classList.toggle("selected", i === lane));
  }
  $("clipList").onchange = () => {
    check();
    [lane, index] = $("clipList").value.split(",").map(Number);
    seek(selection().clip.start);
    describe();
    paint();
  };
  const snapshot = () => ({ lane, index, clips: tracks.map(t => t.clips) });
  function commit() {
    preview = drag = undefined;
    describe();
    edited();
    paint();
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
    commit();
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
  keys.textContent = "With the timeline focused, use Space to play or pause, arrows to seek, A to audition, S to split, and Ctrl or Cmd + Z to undo. Add Shift to redo.";
  $("arrangement").append(keys);
  stage.onkeydown = event => {
    if (event.altKey || $("desk").disabled || !tracks.length || drag) return;
    const key = event.key.toLowerCase();
    let action;
    if (event.metaKey || event.ctrlKey) {
      if (key === "z") action = event.shiftKey ? redo : undo;
    } else {
      const step = event.shiftKey ? 1 : .1;
      action = ({
        " ": () => $("play").click(),
        arrowleft: () => seek(position() - step),
        arrowright: () => seek(position() + step),
        home: () => seek(0),
        end: () => seek(duration()),
        a: () => $("audition").click(),
        s: () => $("split").click(),
      })[key];
    }
    if (typeof action !== "function") return;
    event.preventDefault();
    if (!event.repeat || key.startsWith("arrow")) action();
  };
  function paint() {
    const width = stage.clientWidth;
    if (!width) return $("ruler").replaceChildren();
    const total = span(), visible = total / zoom, from = left * visible;
    $("scale").textContent = zoom + "×";
    $("outward").disabled = zoom === 1;
    $("inward").disabled = zoom === 8;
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
    $("ruler").replaceChildren(...marks);
    stage.style.setProperty("--step", step * pixels + "px");
    stage.style.setProperty("--shift", -(from % (2 * step)) * pixels + "px");
    if (!tracks.length) {
      $("needle").style.left = "0%";
      $("needle").hidden = left > 0;
      return;
    }
    stage.querySelectorAll("canvas").forEach((canvas, i) => {
      canvas.width = Math.min(4096, Math.max(300, width * 2));
      canvas.height = Math.max(100, canvas.clientHeight * 2);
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
    if (follow && !drag && (point < left || point >= left + 1) && left !== clamp(point)) {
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
      row.querySelector("output").textContent = Math.round(track.gain * 100) + "%";
      for (const key of ["mute", "solo"]) row.querySelector("." + key).setAttribute("aria-pressed", track[key]);
      $("lanes").children[i].classList.toggle("silent", !level(track));
    });
  }
  function reset(next = []) {
    if (tracks.length === next.length && tracks.length && tracks.every((t, i) => t === next[i])) {
      sync();
      paint();
      return;
    }
    tracks = next.slice();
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
      row.innerHTML = '<strong></strong><div class="row"><button class="mute">M</button><button class="solo">S</button><output></output></div>';
      row.querySelector("strong").textContent = track.name;
      row.style.setProperty("--track", colors[i % colors.length]);
      for (const key of ["mute", "solo"]) {
        const button = row.querySelector("." + key);
        button.setAttribute("aria-label", key + " " + track.name);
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
    const anchor = position() / span();
    zoom = Math.max(1, Math.min(8, zoom * factor));
    left = clamp(anchor * zoom - .5);
    paint();
  }
  $("inward").onclick = () => resize(2);
  $("outward").onclick = () => resize(.5);
  $("earlier").onclick = () => { left = clamp(left - .5); paint(); };
  $("later").onclick = () => { left = clamp(left + .5); paint(); };
  function at(event) {
    const box = stage.getBoundingClientRect();
    const fraction = Math.min(1, Math.max(0, (event.clientX - box.left) / box.width));
    return (left + fraction) * span() / zoom;
  }
  stage.onpointerdown = event => {
    if (!event.isPrimary || event.button !== 0 || $("desk").disabled || !tracks.length) return;
    check();
    stage.focus({ preventScroll: true });
    const i = [...$("lanes").children].indexOf(event.target);
    const time = at(event);
    const j = i < 0 ? -1 : clipsFor(tracks[i]).findIndex(c => c.start <= time && time < end(c));
    if (j >= 0) {
      lane = i;
      index = j;
      describe();
      paint();
    }
    stage.setPointerCapture(event.pointerId);
    drag = { id: event.pointerId, time, move: moving && j >= 0 };
    if (!drag.move) seek(time);
  };
  stage.onpointermove = event => {
    if (drag?.id !== event.pointerId || $("desk").disabled) return;
    check();
    if (!drag.move) return seek(at(event));
    const clips = clipsFor(tracks[lane]);
    const min = index ? end(clips[index - 1]) : 0;
    const max = (clips[index + 1]?.start ?? secondsLimit) - clips[index].length;
    const value = Math.round((clips[index].start + at(event) - drag.time) * 100) / 100;
    preview = editedClips(tracks[lane], index, "move", Math.max(min, Math.min(max, value)));
    paint();
  };
  stage.onpointerup = event => {
    if (drag?.id === event.pointerId && preview) edit("move", preview[index].start);
  };
  stage.onlostpointercapture = () => {
    drag = preview = undefined;
    paint();
  };
  new ResizeObserver(paint).observe(stage);
  return { reset, sync, tick, paint, edit, undo, redo, selection };
}
