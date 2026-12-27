// SPDX-License-Identifier: GPL-3.0-or-later
import { budget, trackLimit, inspect, encode } from "./wav.mjs";

const $ = id => document.getElementById(id);
const say = message => $("message").textContent = message;
const channel = new BroadcastChannel("pressure-session");
let owner, expiry, generation = 0, timer, dirty, busy;
let previousLevels, savedControls;
let rows = [], tracks = [], slot, revision, audio, playing, offset = 0, start;
const duration = () => Math.max(0, ...tracks.map(t => t.buffer.duration));
const position = () => playing ? audio.currentTime - start : offset;
const bytesUsed = () => tracks.reduce((sum, t) => sum + t.size, 0);
const discard = () => !dirty || confirm("Discard unsaved changes?");
const expired = () => !owner || Date.now() >= expiry || !navigator.onLine;

function pause(reset = false) {
  offset = reset ? 0 : position();
  if (playing) for (const { source } of playing) source.stop();
  playing = null;
  $("play").textContent = "Play";
}
function lock(message = "") {
  generation++;
  clearTimeout(timer);
  pause(true);
  audio?.close();
  audio = owner = slot = revision = undefined;
  rows = []; tracks = [];
  previousLevels = savedControls = undefined;
  edit(false);
  $("now").textContent = $("summary").textContent = "";
  dirty = busy = false;
  $("tracks").replaceChildren();
  $("projects").replaceChildren();
  $("account").textContent = $("space").textContent = $("clock").textContent = "";
  $("title").value = $("files").value = "";
  $("seek").max = $("seek").value = 0;
  $("desk").hidden = $("out").hidden = true;
  $("login").hidden = false;
  $("signin").reset();
  say(message);
}
function check(epoch) {
  if (epoch !== generation) throw Error();
  if (expired()) { lock("Session ended. Reconnect and sign in."); throw Error(); }
}
async function api(action, fields = {}) {
  const epoch = generation;
  let response, data;
  try {
    response = await fetch("/v1/mobile" + (action === "save" ? "/save" : ""), {
      method: "POST", cache: "no-store", redirect: "error", credentials: "same-origin",
      signal: AbortSignal.timeout(action === "save" || action === "load" ? 55000 : 8000),
      headers: { "Content-Type": "application/json", "X-Pressure-Owner": owner || "" },
      body: JSON.stringify({ action, ...fields }),
    });
    data = await response.json();
  } catch {
    if (epoch === generation) lock("Connection lost. Reconnect to continue.");
    throw Error();
  }
  if (epoch !== generation) throw Error();
  if (response.status === 401 || response.status >= 500) {
    lock(owner ? "Session unavailable. Sign in again." : "");
    throw Error();
  }
  if (!response.ok) throw Error(response.status === 409 ? "Mix changed elsewhere. Export your edits before reloading." :
    response.status === 429 ? "Too many attempts. Try later." :
    data.error === "code" ? "Check your code or request another." : "Request failed. Please try again.");
  return data;
}
async function verify() {
  const epoch = generation;
  const identity = await api("status");
  if (epoch !== generation) throw Error();
  if (owner && owner !== identity.owner) { lock("Account changed."); throw Error(); }
  owner = identity.owner;
  expiry = identity.expires;
  check(epoch);
  clearTimeout(timer);
  timer = setTimeout(() => verify().catch(() => {
    if (generation === epoch) lock("Session unavailable.");
  }), Math.min(5000, expiry - Date.now()));
  return identity;
}
async function run(work, authenticate = true) {
  if (busy) return;
  const epoch = generation;
  busy = $("desk").disabled = $("send").disabled = $("again").disabled = true;
  say("");
  try {
    if (authenticate) { await verify(); check(epoch); }
    await work(epoch);
  } catch (error) {
    if (epoch === generation) say(error.message || "Unable to complete this action.");
  } finally {
    if (epoch === generation) busy = $("desk").disabled = $("send").disabled = $("again").disabled = false;
  }
}
async function list(epoch) {
  const result = await api("list");
  check(epoch);
  rows = result;
  $("projects").replaceChildren(...rows.map(row => new Option(row.name, row.slot)));
  if (slot !== undefined) $("projects").value = slot;
  $("open").disabled = !rows.length;
}
async function enter(epoch) {
  const identity = await verify();
  await list(epoch);
  check(epoch);
  $("account").textContent = identity.email;
  $("login").hidden = true;
  $("desk").hidden = document.hidden;
  $("out").hidden = false;
  $("signin").reset();
  setMix();
}
$("signin").onreset = () => {
  $("challenge").hidden = $("again").hidden = true;
  $("code").required = $("email").readOnly = false;
  $("send").textContent = "Email me a code";
  $("send").disabled = $("again").disabled = false;
};
$("signin").onsubmit = event => {
  event.preventDefault();
  run(async epoch => {
    const email = $("email").value.trim();
    if ($("challenge").hidden) {
      await api("request", { email });
      $("challenge").hidden = $("again").hidden = false;
      $("email").readOnly = $("code").required = true;
      $("send").textContent = "Sign in";
      $("code").focus();
      say("Check your inbox. Your code expires in five minutes.");
    } else {
      await api("verify", { email, code: $("code").value });
      channel.postMessage("changed");
      await enter(epoch);
    }
  }, false);
};
$("out").onclick = async () => {
  if (!discard()) return;
  // Block session restoration before sending the request. This non-secret
  // marker outlives the session even if the network drops or the tab closes.
  document.cookie = "__Host-pressure-logout=1; Secure; Path=/; SameSite=Strict; Max-Age=2678400";
  lock("Signing out…");
  channel.postMessage("changed");
  $("send").disabled = true;
  try { await api("logout"); say("Signed out."); }
  catch { say("Workspace cleared. Remote sign-out unconfirmed."); }
  finally { $("send").disabled = false; }
};
channel.onmessage = () => lock("Session changed in another window.");
window.onoffline = () => lock("Offline. Reconnect to sign in.");
window.onpagehide = () => lock();
window.onpageshow = event => { if (event.persisted) run(enter, false); };
document.onvisibilitychange = () => {
  if (!owner) return;
  if (document.hidden) { pause(); $("desk").hidden = true; }
  else {
    const epoch = generation;
    verify().then(() => {
      check(epoch);
      if (!document.hidden) $("desk").hidden = false;
    }).catch(() => { if (epoch === generation) lock("Sign in again."); });
  }
};

function decode(track) {
  const bytes = Uint8Array.from(atob(track.audio), c => c.charCodeAt(0));
  const { channels, rate, frames, view, start } = inspect(bytes);
  const buffer = new AudioBuffer({ length: frames, numberOfChannels: channels, sampleRate: rate });
  for (let c = 0; c < channels; c++) {
    const samples = buffer.getChannelData(c);
    for (let i = 0; i < frames; i++) samples[i] = view.getInt16(start + 2 * (i * channels + c), true) / 32768;
  }
  return { ...track, buffer, size: bytes.length };
}
function level(track) {
  return track.mute || (!track.solo && tracks.some(t => t.solo)) ? 0 : track.gain;
}
function connect(context, from) {
  const when = context.currentTime;
  const nodes = tracks.map(track => {
    const source = context.createBufferSource(), gain = context.createGain();
    source.buffer = track.buffer;
    gain.gain.value = level(track);
    source.connect(gain).connect(context.destination);
    if (from < track.buffer.duration) source.start(when, from);
    else source.start(when, 0, 0);
    return { source, gain };
  });
  return { nodes, when };
}
// Compare only the editable controls. A changed stem list invalidates the
// baseline without retaining a second copy of the private audio.
function controls() {
  return JSON.stringify([$("title").value, tracks.map(t => [t.gain, t.mute, t.solo])]);
}
function changed() {
  dirty = savedControls !== controls();
  say(dirty ? "Unsaved changes" : "");
  playing?.forEach(({ gain }, i) => gain.gain.setTargetAtTime(level(tracks[i]), audio.currentTime, .008));
  $("save").disabled = !tracks.length || !$("title").value.trim();
}
function edit(open) {
  $("desk").classList.toggle("editing", open);
  $("edit").setAttribute("aria-expanded", String(open));
  $("edit").textContent = open ? "Hide mixer" : "Edit mix";
}
$("edit").onclick = () => edit(!$("desk").classList.contains("editing"));

function setMix(mix = { name: "Untitled mix", tracks: [] }) {
  const next = mix.tracks.map(decode);
  pause(true);
  tracks = next;
  previousLevels = undefined;
  edit(false);
  slot = mix.slot;
  revision = mix.revision || "";
  $("title").value = mix.name;
  savedControls = controls();
  dirty = false;
  draw();
}
function draw() {
  $("now").textContent = $("title").value || "Untitled mix";
  $("summary").textContent = tracks.length ? tracks.length + (tracks.length === 1 ? " stem" : " stems") :
    rows.length ? "Open a cloud mix or start a new one." : "Choose New to add your first stems.";
  $("copy").disabled = slot === undefined || rows.length >= 8 || !tracks.length || !$("title").value.trim();
  $("balance").disabled = tracks.length < 2;
  $("undo").disabled = !previousLevels;
  $("seek").max = duration();
  $("save").disabled = !tracks.length || !$("title").value.trim();
  $("remove").disabled = slot === undefined;
  $("play").disabled = $("wav").disabled = $("seek").disabled = !tracks.length;
  $("add").disabled = tracks.length >= trackLimit || bytesUsed() >= budget;
  $("space").textContent = tracks.length + " / 8 stems · " + (bytesUsed() / 1048576).toFixed(2) + " / 10 MiB";
  $("tracks").replaceChildren(...tracks.map((track, i) => {
    const card = document.createElement("article");
    card.innerHTML = '<div class="row"><strong></strong><button>Remove</button></div><canvas width="560" height="60"></canvas><div class="row"><button>Mute</button><button>Solo</button><label>Level <output></output><input type="range" min="0" max="150"></label></div>';
    card.querySelector("strong").textContent = track.name;
    const [remove, mute, solo] = card.querySelectorAll("button");
    remove.onclick = () => run(() => { pause(true); previousLevels = savedControls = undefined; tracks.splice(i, 1); changed(); draw(); });
    for (const [button, key] of [[mute, "mute"], [solo, "solo"]]) {
      button.setAttribute("aria-pressed", track[key]);
      button.onclick = () => run(() => {
        track[key] = !track[key];
        button.setAttribute("aria-pressed", track[key]);
        changed();
      });
    }
    const slider = card.querySelector("input"), value = card.querySelector("output");
    slider.value = Math.round(track.gain * 100);
    value.textContent = slider.value + "%";
    slider.oninput = () => {
      check(generation);
      track.gain = slider.value / 100;
      value.textContent = slider.value + "%";
      changed();
    };
    const ctx = card.querySelector("canvas").getContext("2d");
    ctx.fillStyle = i % 2 ? "#ffac76" : "#84d6be";
    const samples = track.buffer.getChannelData(0);
    const step = Math.max(1, Math.ceil(samples.length * duration() / track.buffer.duration / 140));
    for (let j = 0; j < samples.length; j += step) {
      let peak = 0;
      for (let k = j; k < Math.min(j + step, samples.length); k++) peak = Math.max(peak, Math.abs(samples[k]));
      ctx.fillRect(j / step * 4, 29 - peak * 29, 3, 2 + peak * 58);
    }
    return card;
  }));
}
$("title").oninput = () => {
  check(generation);
  $("now").textContent = $("title").value || "Untitled mix";
  $("copy").disabled = slot === undefined || rows.length >= 8 || !tracks.length || !$("title").value.trim();
  changed();
};
$("fresh").onclick = () => { if (discard()) run(() => { setMix(); edit(true); }); };
$("open").onclick = () => {
  if (discard()) run(async epoch => {
    const mix = await api("load", { slot: Number($("projects").value) });
    check(epoch);
    setMix(mix);
  });
};
$("balance").onclick = () => run(() => {
  // Match RMS without raising the sum of absolute sample peaks above 0.95.
  const stats = tracks.map(({ buffer }) => {
    let energy = 0, peak = 0;
    for (let c = 0; c < buffer.numberOfChannels; c++) {
      const channel = buffer.getChannelData(c);
      for (const sample of channel) {
        energy += sample * sample;
        peak = Math.max(peak, Math.abs(sample));
      }
    }
    const rms = Math.sqrt(energy / (buffer.length * buffer.numberOfChannels));
    return { peak, gain: rms ? Math.min(1.5, 0.125 / rms) : 0 };
  });
  const trim = 0.95 / Math.max(0.95, stats.reduce((sum, s) => sum + s.gain * s.peak, 0));
  previousLevels = tracks.map(t => t.gain);
  tracks.forEach((t, i) => { t.gain = Math.floor(stats[i].gain * trim * 100) / 100; });
  changed();
  draw();
  say("Balance ready. Listen before saving.");
});
$("undo").onclick = () => run(() => {
  if (!previousLevels) return;
  tracks.forEach((t, i) => { t.gain = previousLevels[i]; });
  previousLevels = undefined;
  changed();
  draw();
});

$("save").onclick = () => save(false);
$("copy").onclick = () => save(true);
function save(copy) {
  return run(async epoch => {
    const target = (copy ? undefined : slot) ?? Array.from({length: 8}, (_, i) => i).find(i => !rows.some(r => r.slot === i));
    if (target === undefined) throw Error("Eight mixes saved. Delete one to free up space.");
    const title = $("title").value.trim();
    const name = copy ? title.slice(0, 73) + " (copy)" : title;
    const result = await api("save", { slot: target, revision: copy ? "" : revision, name,
      tracks: tracks.map(({ buffer, size, ...track }) => track) });
    check(epoch);
    $("title").value = name;
    revision = result.revision;
    slot = target;
    savedControls = controls();
    dirty = false;
    await list(epoch);
    say("Saved to your cloud.");
    draw();
  });
}
$("remove").onclick = () => {
  if (confirm("Permanently delete this cloud mix and discard its edits?")) run(async epoch => {
    await api("delete", { slot, revision });
    check(epoch);
    setMix();
    await list(epoch);
  });
};
$("add").onclick = () => { check(generation); $("files").click(); };
$("files").onchange = () => {
  const files = [...$("files").files];
  $("files").value = "";
  if (!files.length) return;
  run(async epoch => {
    if (tracks.length + files.length > trackLimit || files.reduce((n, f) => n + f.size, bytesUsed()) > budget)
      throw Error("Use up to eight stems and 10 MiB per mix.");
    const additions = [];
    for (const file of files) {
      const bytes = new Uint8Array(await file.arrayBuffer());
      check(epoch);
      try { inspect(bytes); } catch { throw Error("Choose a 16-bit PCM WAV at 44.1 or 48 kHz."); }
      let audio = "";
      for (let i = 0; i < bytes.length; i += 24576)
        audio += btoa(String.fromCharCode(...bytes.subarray(i, i + 24576)));
      additions.push(decode({ name: file.name.slice(0, 80), gain: 1, mute: false, solo: false, audio }));
    }
    pause(true);
    previousLevels = savedControls = undefined;
    tracks.push(...additions);
    changed();
    draw();
  });
};
$("play").onclick = () => {
  if (playing) return pause();
  audio ??= new AudioContext();
  const ready = audio.resume();
  run(async epoch => {
    await ready;
    check(epoch);
    if (document.hidden) return;
    if (offset >= duration()) offset = 0;
    const { nodes, when } = connect(audio, offset);
    playing = nodes;
    start = when - offset;
    $("play").textContent = "Pause";
  });
};
$("seek").oninput = () => {
  check(generation);
  pause();
  offset = Number($("seek").value);
};
const time = t => Math.floor(t / 60) + ":" + String(Math.floor(t % 60)).padStart(2, "0");
setInterval(() => {
  if (!owner) return;
  if (expired()) return lock("Session ended.");
  if (playing && position() >= duration()) pause(true);
  $("seek").value = position();
  $("clock").textContent = time(position()) + " / " + time(duration());
}, 100);
$("wav").onclick = () => run(async epoch => {
  pause();
  const offline = new OfflineAudioContext(2, Math.ceil(duration() * 48000), 48000);
  connect(offline, 0);
  const bytes = encode(await offline.startRendering());
  check(epoch);
  await verify();
  check(epoch);
  const link = document.createElement("a");
  link.download = "Pressure One.wav";
  link.href = URL.createObjectURL(new Blob([bytes], { type: "audio/wav" }));
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 1000);
});
navigator.serviceWorker?.register("/sw.js").catch(() => say("Installation unavailable."));
run(enter, false);
