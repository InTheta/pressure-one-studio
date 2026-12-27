// SPDX-License-Identifier: GPL-3.0-or-later
const $ = id => document.getElementById(id);
const peaks = new WeakMap();
const colors = ["#55dfaf", "#95baff", "#dcb1ff", "#f6c47e", "#87dbe7", "#e798ab"];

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

export function waveform(canvas, buffer, index, total, zoom = 1, left = 0) {
  const ctx = canvas.getContext("2d");
  const bins = envelope(buffer);
  const width = canvas.width, mid = canvas.height / 2;
  const span = width * zoom * buffer.duration / total;
  ctx.clearRect(0, 0, width, canvas.height);
  ctx.fillStyle = colors[index % colors.length];
  ctx.globalAlpha = .12;
  ctx.fillRect(0, 0, Math.max(0, span - left * width), canvas.height);
  ctx.globalAlpha = 1;
  const step = bins.length / span;
  for (let x = 0; x < width; x += 3) {
    const from = (x + left * width) * step;
    if (from >= bins.length) break;
    let peak = 0;
    const end = Math.min(bins.length, Math.ceil(from + step * 3));
    for (let j = Math.floor(from); j < end; j++) peak = Math.max(peak, bins[j]);
    const height = Math.max(1, Math.sqrt(peak) * (mid - 3));
    ctx.fillRect(x, mid - height, 2, height * 2);
  }
}

export function timeline({ position, duration, seek, check, toggle, level }) {
  let tracks = [], zoom = 1, left = 0, drag;
  const stage = $("stage"), labels = $("laneLabels");
  const clamp = x => Math.max(0, Math.min(x, zoom - 1));
  function paint() {
    if (!tracks.length || $("arrangement").hidden) return;
    const total = duration();
    $("scale").textContent = zoom + "×";
    $("outward").disabled = zoom === 1;
    $("inward").disabled = zoom === 8;
    $("earlier").disabled = left <= 0;
    $("later").disabled = left >= zoom - 1;
    const count = stage.clientWidth < 480 ? 4 : 8;
    $("ruler").replaceChildren(...Array.from({length:count}, (_, i) => {
      const label = document.createElement("span");
      const seconds = (left + i / count) * total / zoom;
      label.textContent = seconds.toFixed(total / zoom < 8 ? 2 : 1) + "s";
      return label;
    }));
    stage.style.setProperty("--step", 100 / count + "%");
    stage.querySelectorAll("canvas").forEach((canvas, i) => {
      canvas.width = Math.min(3000, Math.max(300, stage.clientWidth * 2));
      waveform(canvas, tracks[i].buffer, i, total, zoom, left);
    });
    tick(false);
  }
  function tick(follow) {
    if (!tracks.length || $("arrangement").hidden) return;
    const point = position() / duration() * zoom;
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
    [...labels.children].forEach((row, i) => {
      const track = tracks[i];
      row.querySelector("output").textContent = Math.round(track.gain * 100) + "%";
      for (const key of ["mute", "solo"]) row.querySelector("." + key).setAttribute("aria-pressed", track[key]);
      $("lanes").children[i].classList.toggle("silent", !level(track));
    });
  }
  function reset(next = []) {
    tracks = next;
    drag = undefined;
    left = 0;
    zoom = 1;
    labels.replaceChildren();
    $("lanes").replaceChildren();
    $("ruler").replaceChildren();
    $("needle").hidden = true;
    $("needle").style.removeProperty("left");
    $("scale").textContent = "";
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
      canvas.height = 146;
      $("lanes").append(canvas);
    });
    sync();
    paint();
  }
  function resize(factor) {
    const anchor = position() / duration();
    zoom = Math.max(1, Math.min(8, zoom * factor));
    left = clamp(anchor * zoom - .5);
    paint();
  }
  $("inward").onclick = () => resize(2);
  $("outward").onclick = () => resize(.5);
  $("earlier").onclick = () => { left = clamp(left - .5); paint(); };
  $("later").onclick = () => { left = clamp(left + .5); paint(); };
  function scrub(event) {
    if (drag !== event.pointerId || $("desk").disabled || !tracks.length) return;
    check();
    const box = stage.getBoundingClientRect();
    const fraction = Math.min(1, Math.max(0, (event.clientX - box.left) / box.width));
    seek((left + fraction) * duration() / zoom);
    tick(false);
  }
  stage.onpointerdown = event => {
    if (!event.isPrimary || event.button !== 0 || $("desk").disabled) return;
    stage.setPointerCapture(event.pointerId);
    drag = event.pointerId;
    scrub(event);
  };
  stage.onpointermove = scrub;
  stage.onlostpointercapture = () => { drag = undefined; };
  new ResizeObserver(paint).observe(stage);
  return { reset, sync, tick, paint };
}
