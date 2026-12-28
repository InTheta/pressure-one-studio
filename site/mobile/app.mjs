// SPDX-License-Identifier: GPL-3.0-or-later
import { mountSuno } from "./suno.mjs";
import { timeline, waveform, trackEnd, schedule } from "./arrange.mjs";
import { budget, trackLimit, inspectAudio, secondsLimit, encode } from "./wav.mjs";

const $ = id => document.getElementById(id);
const suno = mountSuno($("suno"), api, song => {
  check(generation);
  const field = id => $("create").querySelector('[data-id="' + id + '"]');
  const context = field("context");
  if (!context) return say("Create is unavailable. Try again when the editor has loaded.");
  const notes = [song.title, song.style, song.duration ? Math.round(song.duration) + " seconds" : ""]
    .filter(Boolean).join(" · ");
  const next = [context.value.trim(), notes].filter(Boolean).join("\n");
  if (next.length > context.maxLength) return say("Make room in Create’s Context field first.");
  view("compose");
  if (field("mode").value !== "song") {
    field("mode").value = "song";
    field("mode").dispatchEvent(new Event("change"));
  }
  field("target").value = "song";
  if (field("context-toggle").getAttribute("aria-expanded") !== "true") field("context-toggle").click();
  context.value = next;
  context.dispatchEvent(new Event("input"));
  context.focus();
  say("Review the song details in Context before sending them to your writing model.");
});
const say = message => {
  $("message").classList.toggle("compact", message === "Unsaved changes");
  $("message").textContent = message;
};
const channel = new BroadcastChannel("pressure-session");
let owner, expiry, generation = 0, timer, dirty, busy;
let previousLevels, savedControls, releaseCreate, createAvailable;
let rows = [], tracks = [], slot, revision, audio, playing, auditionEnd, offset = 0, start;
const duration = () => Math.max(0, ...tracks.map(trackEnd));
const position = () => playing ? audio.currentTime - start : offset;
const bytesUsed = () => tracks.reduce((sum, t) => sum + t.size, 0);
const discard = () => !dirty || confirm("Discard unsaved changes?");
const expired = () => !owner || Date.now() >= expiry || !navigator.onLine;

function pause(reset = false) {
  offset = reset ? 0 : position();
  if (playing) for (const { sources } of playing) for (const source of sources) source.stop();
  playing = null;
  auditionEnd = undefined;
  $("play").textContent = "Play";
  $("play").classList.remove("running");
}
function lock(message = "") {
  generation++;
  clearTimeout(timer);
  pause(true);
  if (audio && audio.state !== "closed") audio.close();
  audio = owner = slot = revision = undefined;
  rows = []; tracks = [];
  previousLevels = savedControls = undefined;
  view("edit");
  arrangement.reset();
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
  clearSettings();
  suno.reset();
  $("library").hidden = true;
  $("compose").hidden = true;
  $("create").replaceChildren();
  const cleanup = releaseCreate;
  releaseCreate = undefined;
  try { cleanup?.(); } catch { /* Do not block session teardown. */ }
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
    if (epoch === generation && !action.startsWith("suno")) lock("Connection lost. Reconnect to continue.");
    throw Error();
  }
  if (epoch !== generation) throw Error();
  if (response.status === 401 || (response.status >= 500 && !action.startsWith("suno"))) {
    lock(owner ? "Session unavailable. Sign in again." : "");
    throw Error();
  }
  if (!response.ok) throw Error(response.status === 409 ? "Mix changed elsewhere. Export your edits before reloading." :
    response.status === 429 ? "Too many attempts. Try later." :
    action === "password" ? "Check your email and password, or use Forgot password." :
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
  if (!rows.length) $("projects").add(new Option("No saved mixes", ""));
  $("projects").disabled = !rows.length;
  if (slot !== undefined) $("projects").value = slot;
  $("open").disabled = !rows.length;
}
async function enter(epoch) {
  const identity = await verify();
  await list(epoch);
  check(epoch);
  clearSettings();
  showIdentity(identity);
  $("login").hidden = true;
  $("desk").hidden = document.hidden;
  $("out").hidden = false;
  $("signin").reset();
  setMix();
  suno.load().then(() => {
    if (epoch === generation && owner) $("library").hidden = $("suno").hidden;
  });
  if (!createAvailable) return;
  import("/assistant.mjs").then(({ mount }) => {
    check(epoch);
    $("compose").hidden = false;
    releaseCreate = mount($("create"), { run, api, say, check, arrangement,
      readTracks: () => tracks, commitMix: () => { previousLevels = undefined; changed(); draw(); } });
  }).catch(() => {
    if (epoch === generation && owner) $("create").textContent = "Create unavailable.";
  });
}
let accountEmail = "", addressAction;
function showIdentity(identity) {
  accountEmail = identity.email;
  $("account").textContent = [identity.name, identity.email].filter(Boolean).join(" · ");
  $("name").value = identity.name || "";
}
function clearSettings() {
  accountEmail = "";
  $("settings").open = false;
  for (const id of ["profile", "address", "credentials"]) $(id).reset();
  $("resetFields").hidden = true;
  $("newPassword").required = $("resetCode").required = false;
  $("changePassword").textContent = "Email me a password reset code";
}
function loginMode(mode) {
  $("challenge").hidden = $("again").hidden = true;
  $("method").disabled = $("code").required = $("email").readOnly = false;
  $("password").value = $("code").value = "";
  $("secret").hidden = mode !== "password";
  $("password").required = mode === "password";
  $("password").autocomplete = mode === "forgot" ? "new-password" : "current-password";
  $("send").textContent = ({ password: "Sign in", forgot: "Send reset code",
    signup: "Send activation code" })[mode] || "Email me a code";
  $("send").disabled = $("again").disabled = false;
}
$("method").onchange = () => { loginMode($("method").value); say(""); };
$("signin").onreset = () => loginMode("code");
function passwordDone() {
  lock("Password saved. Sign in again.");
  channel.postMessage("changed");
  $("method").value = "password";
  loginMode("password");
}
$("signin").onsubmit = event => {
  event.preventDefault();
  run(async epoch => {
    const email = $("email").value.trim(), mode = $("method").value;
    if (mode !== "password" && $("challenge").hidden) {
      $("method").disabled = $("email").readOnly = true;
      try { await api(mode === "forgot" ? "forgot" : "request", { email }); }
      catch (error) { $("method").disabled = $("email").readOnly = false; throw error; }
      $("challenge").hidden = $("again").hidden = false;
      $("code").required = true;
      $("send").textContent = "Sign in";
      if (mode === "forgot") {
        $("secret").hidden = false;
        $("password").required = true;
        $("send").textContent = "Reset password";
      }
      if (mode === "signup") $("send").textContent = "Activate account";
      $("code").focus();
      say(mode === "forgot" ? "If your account exists, check your inbox for a reset code." :
        "Check your inbox. Your code expires in five minutes.");
      return;
    }
    if (mode === "forgot") {
      await api("reset", { email, code: $("code").value, password: $("password").value });
      return passwordDone();
    }
    await api(mode === "password" ? "password" : "verify",
      mode === "password" ? { email, password: $("password").value } : { email, code: $("code").value });
    channel.postMessage("changed");
    await enter(epoch);
    if (mode === "signup") {
      $("settings").open = true;
      say("Account activated. You can set a password in Manage account.");
    }
  }, false);
};
$("google").onclick = () => run(async () => {
  const result = await api("google");
  location.assign(result.url);
}, false);

$("profile").onsubmit = event => {
  event.preventDefault();
  run(async epoch => {
    await api("profile", { name: $("name").value });
    const identity = await verify();
    check(epoch);
    showIdentity(identity);
    say("Display name saved.");
  });
};
$("address").onreset = () => {
  addressAction = "confirmAddress";
  $("addressStep").hidden = true;
  $("newEmail").readOnly = $("addressCode").required = false;
  $("changeEmail").textContent = "Verify current email";
};
$("address").onsubmit = event => {
  event.preventDefault();
  run(async epoch => {
    await api(addressAction, { email: $("newEmail").value.trim(), code: $("addressCode").value });
    check(epoch);
    if (addressAction === "replaceAddress") {
      const identity = await verify();
      check(epoch);
      showIdentity(identity);
      $("address").reset();
      channel.postMessage("changed");
      say("Email changed. Other sessions have ended.");
      return;
    }
    const current = addressAction === "confirmAddress";
    addressAction = current ? "newAddress" : "replaceAddress";
    $("addressStep").hidden = false;
    $("newEmail").readOnly = $("addressCode").required = true;
    $("addressCode").value = "";
    $("addressPrompt").textContent = current ? "Code from current email" : "Code from new email";
    $("changeEmail").textContent = current ? "Verify new email" : "Change email";
    $("addressCode").focus();
  });
};
$("credentials").onsubmit = event => {
  event.preventDefault();
  if (!discard()) return;
  run(async epoch => {
    if ($("resetFields").hidden) {
      await api("forgot", { email: accountEmail });
      check(epoch);
      $("resetFields").hidden = false;
      $("newPassword").required = $("resetCode").required = true;
      $("changePassword").textContent = "Set new password";
      $("resetCode").focus();
    } else {
      await api("reset", { email: accountEmail, code: $("resetCode").value, password: $("newPassword").value });
      check(epoch);
      passwordDone();
    }
  });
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

async function decode(track, seconds, bytes) {
  if (!bytes) {
    const raw = atob(track.audio);
    bytes = new Uint8Array(raw.length);
    for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i);
  }
  let info;
  try { info = inspectAudio(bytes); }
  catch { throw Error("Choose a complete MP3 or 16/24-bit PCM WAV at 44.1 or 48 kHz, up to six minutes."); }
  const { channels, rate, frames, view, start, stride } = info;
  const length = frames / rate;
  if (seconds + length > secondsLimit) throw Error("Use at most six minutes across all stems.");
  let buffer;
  if (info.mp3) {
    // Pass only verified frame ranges, never embedded artwork or other metadata.
    try {
      const decoder = new OfflineAudioContext(2, 1, rate);
      buffer = await decoder.decodeAudioData(bytes.slice(start, info.end).buffer);
      if (buffer.length > frames || buffer.numberOfChannels > 2) throw Error();
    } catch { throw Error("Cannot decode this MP3. Try a PCM WAV instead."); }
  } else {
    buffer = new AudioBuffer({ length: frames, numberOfChannels: channels, sampleRate: rate });
    for (let c = 0; c < channels; c++) {
      const samples = buffer.getChannelData(c);
      for (let i = 0; i < frames; i++) {
        const pos = start + stride * (i * channels + c);
        samples[i] = stride === 2 ? view.getInt16(pos, true) / 32768 :
          (view.getInt16(pos + 1, true) * 256 + view.getUint8(pos)) / 8388608;
      }
    }
  }
  return { ...track, buffer, size: bytes.length, seconds: length };
}
function level(track) {
  return track.mute || (!track.solo && tracks.some(t => t.solo)) ? 0 : track.gain;
}
function connect(context, from, only, clip) {
  const when = context.currentTime;
  const nodes = tracks.map(track => {
    const gain = context.createGain();
    gain.gain.value = level(track);
    gain.connect(context.destination);
    const sources = only && only !== track ? [] :
      schedule(context, clip ? { ...track, clips: [clip] } : track, gain, when, from);
    return { sources, gain };
  });
  return { nodes, when };
}
// Compare only the editable controls. A changed stem list invalidates the
// baseline without retaining a second copy of the private audio.
function controls() {
  return JSON.stringify([$("title").value, tracks.map(t => [t.gain, t.mute, t.solo, t.clips])]);
}
function changed() {
  dirty = savedControls !== controls();
  arrangement.sync();
  say(dirty ? "Unsaved changes" : "");
  playing?.forEach(({ gain }, i) => gain.gain.setTargetAtTime(level(tracks[i]), audio.currentTime, .008));
  $("save").disabled = !tracks.length || !$("title").value.trim();
}
const portraitPhone = matchMedia("(orientation: portrait) and (max-width: 719px)");
const arrangement = timeline({ position, duration, level, seek,
  audition(track, clip) {
    check(generation);
    if (!tracks.includes(track)) return;
    pause();
    offset = clip.start;
    startPlayback(track, clip);
  }, check: () => check(generation),
  edited() {
    $("seek").max = duration();
    seek(position());
    changed();
    $("tracks").querySelectorAll("canvas").forEach((canvas, i) => waveform(canvas, tracks[i], i, duration()));
  },
  toggle: (i, key) => $("tracks").children[i].querySelector("." + key).click() });
function view(active) {
  if (active === "arrange" && portraitPhone.matches) active = "edit";
  for (const [id, panel] of Object.entries({edit:"editor", arrange:"arrangement", compose:"create", library:"connections"})) {
    $(id).setAttribute("aria-pressed", String(active === id));
    $(panel).hidden = active !== id;
  }
  if (active === "arrange") arrangement.paint();
  if (active === "compose" && $("create").firstElementChild) $("create").firstElementChild.open = true;
}
for (const id of ["edit", "arrange", "compose", "library"]) $(id).onclick = () => {
  check(generation);
  view(id);
};
portraitPhone.onchange = () => {
  if (portraitPhone.matches && !$("arrangement").hidden) view("edit");
};

function setMix(mix = { name: "Untitled mix" }, next = []) {
  pause(true);
  $("create").dispatchEvent(new Event("mixchange"));
  tracks = next;
  previousLevels = undefined;
  view("edit");
  arrangement.reset();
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
    rows.length ? "Open a cloud mix or start a new one." : "Add your first stems below.";
  $("copy").disabled = slot === undefined || rows.length >= 8 || !tracks.length || !$("title").value.trim();
  $("balance").disabled = tracks.length < 2;
  $("undo").disabled = !previousLevels;
  $("seek").max = duration();
  $("save").disabled = !tracks.length || !$("title").value.trim();
  $("remove").disabled = slot === undefined;
  $("arrange").disabled = $("rewind").disabled = $("play").disabled = $("wav").disabled = $("seek").disabled = !tracks.length;
  $("add").disabled = tracks.length >= trackLimit || bytesUsed() >= budget;
  $("space").textContent = tracks.length + " / 8 stems · " + (bytesUsed() / 1048576).toFixed(2) + " / 10 MiB";
  $("tracks").replaceChildren(...tracks.map((track, i) => {
    const card = document.createElement("article");
    card.innerHTML = '<div class="row"><strong></strong><button>Remove</button></div><canvas width="560" height="60"></canvas><div class="row"><button class="mute">Mute</button><button class="solo">Solo</button><label>Level <output></output><input type="range" min="0" max="150"></label></div>';
    card.querySelector("strong").textContent = track.name;
    card.setAttribute("aria-label", track.name);
    card.querySelector("input").setAttribute("aria-label", "Level for " + track.name);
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
    waveform(card.querySelector("canvas"), track, i, duration());
    return card;
  }));
  arrangement.reset(tracks);
  refreshClock();
}
$("title").oninput = () => {
  check(generation);
  $("now").textContent = $("title").value || "Untitled mix";
  $("copy").disabled = slot === undefined || rows.length >= 8 || !tracks.length || !$("title").value.trim();
  changed();
};
$("fresh").onclick = () => { if (discard()) run(() => { setMix(); }); };
$("open").onclick = () => {
  if (discard()) run(async epoch => {
    const mix = await api("load", { slot: Number($("projects").value) });
    check(epoch);
    const next = [];
    let seconds = 0;
    for (const track of mix.tracks) {
      const decoded = await decode(track, seconds);
      check(epoch);
      next.push(decoded);
      seconds += decoded.seconds;
    }
    setMix(mix, next);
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
      tracks: tracks.map(({ buffer, size, seconds, ...track }) => track) });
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
    let seconds = tracks.reduce((sum, t) => sum + t.seconds, 0);
    for (const file of files) {
      const bytes = new Uint8Array(await file.arrayBuffer());
      check(epoch);
      let audio = "";
      for (let i = 0; i < bytes.length; i += 24576)
        audio += btoa(String.fromCharCode(...bytes.subarray(i, i + 24576)));
      const decoded = await decode({ name: file.name.slice(0, 80), gain: 1, mute: false, solo: false, audio }, seconds, bytes);
      check(epoch);
      additions.push(decoded);
      seconds += decoded.seconds;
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
  startPlayback();
};
function startPlayback(only, clip) {
  run(async epoch => {
    check(epoch);
    if (!audio || audio.state === "closed") {
      const context = audio = new AudioContext();
      context.onstatechange = () => {
        if (context !== audio || !playing || context.state === "running") return;
        pause();
        refreshClock();
        say("Audio interrupted. Tap Play to resume.");
      };
    }
    // Resume within the gesture. Start sources only after session validation.
    const message = "Audio unavailable. Check your output and tap Play again.";
    let timeout;
    try {
      const ready = Promise.race([
        audio.resume().catch(() => { throw Error(message); }),
        new Promise((_, reject) => { timeout = setTimeout(() => reject(Error(message)), 5000); }),
      ]);
      await Promise.all([verify(), ready]);
    } finally {
      clearTimeout(timeout);
    }
    check(epoch);
    if (document.hidden) return;
    if (audio.state !== "running") throw Error(message);
    resumePlayback(only, clip);
  }, false);
};
function resumePlayback(only, clip) {
  if (offset >= duration()) offset = 0;
  const { nodes, when } = connect(audio, offset, only, clip);
  auditionEnd = clip ? clip.start + clip.length : undefined;
  playing = nodes;
  start = when - offset;
  $("play").textContent = "Pause";
  $("play").classList.add("running");
}
function seek(seconds) {
  check(generation);
  const resume = !!playing;
  pause();
  offset = Math.min(duration(), Math.max(0, seconds));
  if (resume && offset < duration()) resumePlayback();
  arrangement.tick(true);
  refreshClock();
}
$("rewind").onclick = () => seek(0);
$("seek").oninput = () => seek(Number($("seek").value));
const time = t => Math.floor(t / 60) + ":" + String(Math.floor(t % 60)).padStart(2, "0");
function refreshClock() {
  if (!owner) return;
  if (expired()) return lock("Session ended.");
  if (playing && auditionEnd !== undefined && position() >= auditionEnd) {
    const end = auditionEnd;
    pause();
    offset = end;
  } else if (playing && position() >= duration()) pause(true);
  $("seek").value = position();
  const text = time(position()) + " / " + time(duration());
  if ($("clock").textContent !== text) $("clock").textContent = text;
  arrangement.tick(!!playing);
}
setInterval(refreshClock, 50);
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
const loginResult = new URLSearchParams(location.search).get("login");
if (loginResult) history.replaceState(null, "", "/");
if (loginResult === "google") channel.postMessage("changed");
run(async epoch => {
  const options = await api("options");
  $("google").hidden = !options.google;
  createAvailable = options.create;
  if (createAvailable) {
    const style = document.createElement("link");
    style.rel = "stylesheet";
    style.href = "/create.css";
    document.head.append(style);
  }
  if (loginResult === "failed") return lock("Google sign-in failed. Try an email code.");
  await enter(epoch);
}, false);
