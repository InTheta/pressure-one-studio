// SPDX-License-Identifier: GPL-3.0-or-later
import { analyzeAudio, warpAudio, adjustTempo } from "./analysis.mjs";
import { mountSuno } from "./suno.mjs";
import { mountReturns, finishTail } from "./returns.mjs";
import { mountMidi } from "./midi-editor.mjs";
import { importIssues } from "./suno-actions.mjs";
import { trackColor, trackName, decibels, audioIcon, timeline, waveform, trackEnd, schedule } from "./arrange.mjs";
import { effects } from "./effects.mjs";
import { stripFlacTags, budget, trackLimit, inspectAudio, secondsLimit, encode } from "./wav.mjs";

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
  if (portraitPhone.matches) field("write").click();
  field("target").value = "song";
  if (field("context-toggle").getAttribute("aria-expanded") !== "true") field("context-toggle").click();
  context.value = next;
  context.dispatchEvent(new Event("input"));
  const prefill = (name, selector, value) => {
    const input = $("create").querySelector('[data-field="' + name + '"] ' + selector);
    if (input && !input.value.trim() && typeof value === "string" && value.trim()) {
      input.value = value.trim();
      input.dispatchEvent(new Event("input"));
    }
  };
  prefill("title", "input", song.title);
  prefill("style", "textarea", song.style);
  context.focus();
  say("Suno song details added to Context and empty Draft fields. Review before filling or saving.");
}, async (id,title,format="mp3")=>{
  let issue;
  await run(async epoch=>{
    if (tracks.length >= trackLimit || bytesUsed() >= budget)
      throw Error("This mix is full. Open a new mix before importing.");
    if (format !== "mp3" && format !== "wav") throw Error("Choose MP3 or WAV.");
    say("Checking Suno for " + (format === "wav" ? "a WAV" : "an MP3") + " you can download…");
    const result = await api("sunoImport",{id, format});
    check(epoch);
    if (!result.audio || result.format !== format) {
      issue = !result.audio && Object.hasOwn(importIssues,result.issue) ? result.issue : "unavailable";
      throw Error(importIssues[issue]);
    }
    if (tracks.some(t=>t.audio===result.audio)) return say("Already in this mix.");
    const bytes=Uint8Array.from(atob(result.audio),c=>c.charCodeAt(0));
    const info = inspectAudio(bytes);
    if (format === "mp3" ? !info.mp3 : info.mp3 || info.flac) throw Error("Suno returned a different audio format.");
    const file = new File([bytes], (title || "Suno").slice(0,74) + "." + format,
      {type: format === "wav" ? "audio/wav" : "audio/mpeg"});
    await importAudio([file],epoch);
    view(portraitPhone.matches?"edit":"arrange");
    say("Added to the mix. Save to keep this audio in your cloud project.");
  });
  return issue;
});
const say = message => {
  $("message").classList.toggle("compact", message === "Unsaved changes");
  $("message").textContent = message;
};
const channel = new BroadcastChannel("pressure-session");
let owner, expiry, generation = 0, timer, dirty, busy;
let previousLevels, savedControls, releaseCreate, createAvailable;
let rows = [], tracks = [], slot, revision, audio, playing, auditionEnd, offset = 0, start;
// The studio shell shows every panel at once. Smaller screens show one view.
const studio = matchMedia("(min-width: 720px) and (min-height: 541px)");
const inline = matchMedia("(min-width: 1024px) and (min-height: 541px)");
const taller = pixels => matchMedia("(min-height: " + pixels + "px)").matches;
const portraitPhone = matchMedia("(orientation: portrait) and (max-width: 719px)");
const duration = () => Math.max(0, ...tracks.map(trackEnd));
const clock = () => playing ? audio.currentTime - start : offset;
const position = () => Math.min(clock(), duration());
let projectTempo = 120;
const bytesUsed = () => tracks.reduce((sum, t) => sum + t.size, 0);
const discard = () => !(dirty || midi.pending()) || confirm("Discard unsaved changes?");
const expired = () => !owner || Date.now() >= expiry;
// An open workspace survives an interruption in this tab's memory. A sign-in in progress does not.
const working = () => !!owner && $("login").hidden;

function pause(reset = false) {
  offset = reset ? 0 : position();
  if (playing) for (const { sources } of playing) for (const source of sources) source.stop();
  returns.stop();
  $("masterAudio").pause();
  if (playing) for (const meter of document.querySelectorAll("#workbench .signal")) meter.style.setProperty("--peak", "0%");
  playing = null;
  auditionEnd = undefined;
  $("play").textContent = "Play";
  $("play").classList.remove("running");
}
// Hide the workspace until the server confirms the same account. Keep the mix in memory:
// only sign-out, expiry, a rejected session or another account clears it, through lock().
let interruptions = 0, suspended = false;
function suspend(message) {
  interruptions++;
  suspended = true;
  pause();
  $("desk").hidden = true;
  say(message);
}
function interrupted(message) {
  suspend(message);
  verify().catch(() => { /* A rejected session has already locked the workspace. */ });
}
function lock(message = "") {
  generation++;
  $("nativeCopies").open = false;
  copies?.reset();
  $("nativeNotice").textContent = "";
  suspended = false;
  clearTimeout(timer);
  resetAnalysis();
  loadMaster({},[]);
  spliceReset();
  pause(true);
  if (audio && audio.state !== "closed") audio.close();
  audio = owner = slot = revision = undefined;
  clearMasterPreview();
  rows = []; tracks = [];
  midi.reset();
  returns.load();
  projectTempo = 120;
  // Hide first so that the empty timeline is not redrawn for a locked session.
  $("desk").hidden = $("out").hidden = true;
  $("find").value = $("matches").textContent = "";
  $("results").replaceChildren();
  scope = "All";
  $("browser").open = inline.matches;
  previousLevels = savedControls = undefined;
  mixer = taller(640);
  docked = false;
  view("edit");
  arrangement.reset();
  $("now").textContent = $("summary").textContent = "";
  dirty = busy = false;
  $("tracks").replaceChildren();
  $("projects").replaceChildren();
  $("mixRows").replaceChildren();
  $("profileName").textContent = $("syncState").textContent = $("accountChip").title = "";
  $("accountChip").removeAttribute("aria-label");
  $("tabs").replaceChildren();
  $("peak").textContent = "";
  $("account").textContent = $("space").textContent = $("clock").textContent = "";
  $("title").value = $("files").value = "";
  $("seek").max = $("seek").value = 0;
  $("login").hidden = false;
  $("signin").reset();
  clearSettings();
  suno.reset();
  $("setupSuno").hidden = $("library").hidden = true;
  $("setupAgent").hidden = $("compose").hidden = $("create").hidden = true;
  const cleanup = releaseCreate;
  releaseCreate = undefined;
  try { cleanup?.(); } catch { /* Do not block session teardown. */ }
  $("create").replaceChildren();
  say(message);
}
function check(epoch) {
  if (epoch !== generation) throw Error();
  if (expired()) { lock("Session ended. Reconnect and sign in."); throw Error(); }
}
async function api(action, fields = {}) {
  const epoch = generation;
  const provider = /^(suno|splice|agent)/.test(action);
  // The identity check retries by itself. Any other failed request starts one.
  const unavailable = message => {
    if (!working()) lock(message);
    else if (action !== "status") interrupted("Connection interrupted. Your mix is still in this tab. Reconnecting…");
    throw Object.assign(Error("Request interrupted. Your mix is still in this tab. Try again."), { interrupted: true });
  };
  let response, data;
  try {
    response = await fetch("/v1/mobile" + (action === "save" ? "/save" : ""), {
      method: "POST", cache: "no-store", redirect: "error", credentials: "same-origin",
      signal: AbortSignal.timeout(action === "sunoImport" ? 68000 : action === "sunoCommit" ? 45000 : action === "save" || action === "load" ? 55000 : /^(spliceFinish|sunoLibrary|sunoCapabilities|sunoInfo|sunoStems|sunoReview|sunoCommit)$/.test(action) ? 18000 : 8000),
      headers: { "Content-Type": "application/json", "X-Pressure-Owner": owner || "" },
      body: JSON.stringify({ action, ...fields }),
    });
    data = response.status === 429 ? {} : await response.json();
  } catch {
    if (epoch !== generation || provider) throw Error();
    unavailable("Connection lost. Reconnect to continue.");
  }
  if (epoch !== generation) throw Error();
  if (response.status === 401) {
    lock(owner ? "Session unavailable. Sign in again." : "");
    throw Error();
  }
  if (response.status >= 500 && !provider) unavailable(owner ? "Session unavailable. Sign in again." : "");
  if (response.status === 429) throw Object.assign(Error("Too many attempts. Try later."), { limited:true });
  if (response.status === 409) throw Object.assign(Error("Mix changed elsewhere. Use Save a copy to keep your edits."), { conflict:true });
  if (!response.ok) throw Error(
    action === "password" ? "Check your email and password, or use Forgot password." :
    data.error === "code" ? "Check your code or request another." : "Request failed. Please try again.");
  return data;
}
let spliceEpoch = 0, spliceConnected = false;
function spliceReset() {
  spliceEpoch++;
  spliceConnected = false;
  $("spliceConnect").classList.remove("linked");
  $("providerConnections").open = false;
  $("spliceConnect").querySelector("span").textContent = "Connect Splice";
  $("spliceLink").hidden = true;
  $("spliceLink").removeAttribute("href");
  $("spliceState").textContent = "Verify Splice MCP tools for this session. No samples downloaded or credits spent.";
}
async function spliceAction(action) {
  if (!owner) return;
  const active = ++spliceEpoch;
  $("spliceConnect").disabled = true;
  try {
    const result = await api(action);
    if (active !== spliceEpoch) return;
    $("spliceLink").hidden = true;
    $("spliceLink").removeAttribute("href");
    spliceConnected = !!result.connected;
    $("spliceConnect").classList.toggle("linked", spliceConnected);
    $("spliceConnect").querySelector("span").textContent = spliceConnected ? "Disconnect Splice" : "Connect Splice";
    if (result.url) {
      $("spliceLink").href = result.url;
      $("spliceLink").hidden = false;
      $("spliceState").textContent = "Approve access in the new tab within five minutes.";
    } else {
      $("spliceState").textContent = spliceConnected
        ? "Splice connected · " + result.tools.length + " MCP tools verified. Import a licensed file from your device with + Add stems on a phone or + Audio track on a larger screen."
        : "Checks Splice MCP access for this session. No sample downloads or credit use.";
    }
  } catch {
    if (active === spliceEpoch) $("spliceState").textContent = "Could not verify Splice. Try connecting again.";
  } finally {
    if (active === spliceEpoch) $("spliceConnect").disabled = false;
  }
}
$("spliceConnect").onclick = () => spliceAction(spliceConnected ? "spliceDisconnect" : "spliceStart");
$("providerConnections").ontoggle = () => { if ($("providerConnections").open) spliceAction("spliceStatus"); };
const spliceUpdates = new BroadcastChannel("pressure-splice");
spliceUpdates.onmessage = () => spliceAction("spliceStatus");

// Focus, transport and the session timer can request the same identity together.
// Never reuse a pending check after logout or an account change.
let checking;
function verify() {
  if (checking?.epoch === generation) return checking.promise;
  const work = { epoch: generation };
  checking = work;
  work.promise = verifySession().finally(() => { if (checking === work) checking = undefined; });
  return work.promise;
}
async function verifySession() {
  const epoch = generation;
  let identity, delay = 2000;
  // Retry only read-only identity checks. Never replay a save or a provider call.
  for (;;) {
    const seen = interruptions;
    try {
      if (!navigator.onLine) throw Error("Offline");
      identity = await api("status");
      if (!navigator.onLine) throw Error("Offline");
      // An interruption during this request needs a newer answer.
      if (epoch === generation && seen !== interruptions) continue;
      break;
    } catch (error) {
      if (!working() || generation !== epoch) throw error;
      if (expired()) { lock("Session ended. Sign in again."); throw Error(); }
      suspend(navigator.onLine ? "Checking session again shortly. Your changes are still in this tab."
        : "Offline. Your changes are still in this tab. Keep it open and reconnect.");
      await new Promise(resolve => {
        const wake = () => { clearTimeout(wait); window.removeEventListener("online", wake); resolve(); };
        const wait = setTimeout(wake, Math.min(delay, expiry-Date.now()));
        window.addEventListener("online", wake);
      });
      if (epoch !== generation) throw Error();
      if (expired()) { lock("Session ended. Sign in again."); throw Error(); }
      delay = Math.min(delay*2, 30000);
    }
  }
  if (epoch !== generation) throw Error();
  if (owner && owner !== identity.owner) { lock("Account changed."); throw Error(); }
  if (suspended) {
    suspended = false;
    $("desk").hidden = document.hidden;
    say(dirty ? "Unsaved changes" : "");
  }
  owner = identity.owner;
  expiry = identity.expires;
  $("cloudOutput").hidden = $("nativeRender").hidden = !identity.nativeRender;
  check(epoch);
  clearTimeout(timer);
  scheduleCheck(epoch);
  return identity;
}
function scheduleCheck(epoch) {
  clearTimeout(timer);
  timer = setTimeout(() => {
    if (epoch !== generation) return;
    if (expired()) { lock("Session ended. Reconnect and sign in."); return; }
    // A background tab is already hidden and must revalidate before becoming visible.
    if (document.hidden) { scheduleCheck(epoch); return; }
    verify().catch(() => {
      if (generation === epoch) lock("Session unavailable.");
    });
  }, Math.min(document.hidden ? 60000 : 5000, expiry - Date.now()));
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
  $("mixRows").replaceChildren(...rows.map(row => {
    const button = document.createElement("button");
    button.textContent = "Edit · " + row.name;
    button.onclick = () => {
      $("projects").value = row.slot;
      $("open").click();
    };
    return button;
  }));
  if (!rows.length) $("mixRows").textContent = "No saved web mixes yet.";
  $("projects").replaceChildren(...rows.map(row => new Option(row.name, row.slot)));
  if (!rows.length) $("projects").add(new Option("No saved mixes", ""));
  $("projects").disabled = !rows.length;
  if (rows.some(row => row.slot === slot)) $("projects").value = slot;
  $("open").disabled = !rows.length;
  drawTabs();
  browse();
}
// Refresh the list only. A save from another client must never replace the
// local revision, playback or edits until the user explicitly opens it.
$("refreshProjects").onclick = async () => {
  const epoch = generation;
  await run(async current => {
    say("Checking cloud projects…");
    await list(current);
    $("copy").disabled = slot === undefined || rows.length >= 8 || !tracks.length || !$("title").value.trim();
    const saved = rows.find(row => row.slot === slot);
    if (slot !== undefined && saved?.revision !== revision) {
      clearMasterPreview();
      say(saved ? "This mix changed elsewhere. Open the cloud version or save a copy to keep your edits." :
        "This mix was removed elsewhere. Save a copy to keep it.");
    } else say(rows.length ? "Cloud projects refreshed. Your mix is unchanged." : "No saved cloud projects yet.");
  });
  if (generation === epoch && !$("desk").hidden && document.activeElement === document.body)
    $("refreshProjects").focus();
};
// Saved cloud mixes as project tabs, after an unsaved mix when one is open.
function drawTabs() {
  const tab = (name, current, open) => {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = button.title = name;
    if (current) button.setAttribute("aria-current", "true");
    else button.onclick = open;
    return button;
  };
  const title = $("title").value || "Untitled mix";
  const current = rows.find(row => row.slot === slot && row.revision === revision);
  const tabs = rows.map(row => tab(row === current ? title : row.name, row === current, () => {
    $("projects").value = row.slot;
    $("open").click();
  }));
  if (!current) tabs.unshift(tab(slot === undefined ? title : title + " · This tab", true));
  $("tabs").replaceChildren(...tabs);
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
    if (epoch !== generation || !owner) return;
    $("setupSuno").hidden = $("library").hidden = $("suno").hidden;
    if (location.hash === "#suno" && !$("suno").hidden) {
      history.replaceState(null, "", "/");
      view("library");
    }
  });
  if (!createAvailable) return;
  import("/assistant.mjs").then(({ mount }) => {
    check(epoch);
    $("compose").hidden = false;
    releaseCreate = mount($("create"), { run, api, say, check, owner, mcp: !$("mcpGrants").hidden, arrangement, readPattern, writePattern,
      reviewSuno: async draft => { view("library"); await suno.reviewDraft(draft); }, sunoModels: () => suno.models(),
      readTracks: () => tracks, commitMix: () => { previousLevels = undefined; changed(); draw(); } });
    mountSampler();
    mountPrompt();
    $("setupAgent").hidden = false;
    // Returning from Suno may already have opened the library on a tablet.
    const library = $("browser").open;
    layout();
    $("browser").open = library;
  }).catch(() => {
    if (epoch === generation && owner) $("create").textContent = "Create unavailable.";
  });
}
let copies;
function showSheet(id) {
  $("menu").open = $(id).open = true;
  const summary = $(id).querySelector("summary");
  summary.focus({preventScroll:true});
  summary.scrollIntoView({block:"start"});
}
$("nativeShortcut").onclick = () => showSheet("nativeCopies");
$("accountChip").onclick = $("showProfile").onclick = () => showSheet("settings");
$("profileSetup").onclick = $("showSetup").onclick = () => showSheet("providerConnections");
$("setupSuno").onclick = () => startWith(() => view("library"));
$("setupAgent").onclick = () => startWith(() => {
  view("compose");
  $("create").querySelector('[data-id="assist"]')?.click();
});
function updateProfile() {
  if (!accountEmail) return;
  const state = dirty || midi.pending() ? "Unsaved edits" : slot === undefined ? "New mix" : "Saved";
  if ($("syncState").textContent === state) return;
  $("syncState").textContent = state;
  $("accountChip").title = "Account · " + accountEmail + " · " + state;
  $("accountChip").setAttribute("aria-label", $("accountChip").title);
}
$("nativeCopies").addEventListener("toggle", async () => {
  if (!$("nativeCopies").open || !working()) return;
  const epoch = generation;
  try {
    const { mountCopies } = await import("./native-copies.mjs");
    check(epoch);
    if (!$("nativeCopies").open) return;
    copies ??= mountCopies($("nativeCopies"), {
      session: () => ({ owner, epoch: generation }), check,
      signOut: () => lock("Session ended. Sign in again."),
    });
    copies.refresh();
  } catch {
    if (epoch === generation) $("nativeNotice").textContent = "Cloud copies unavailable. Close and reopen to try again.";
  }
});
let accountEmail = "", addressAction;
function showIdentity(identity) {
  accountEmail = identity.email;
  $("profileName").textContent = "Cloud · " + accountEmail;
  $("syncState").textContent = "";
  updateProfile();
  $("account").textContent = [identity.name, identity.email].filter(Boolean).join(" · ");
  $("name").value = identity.name || "";
}
function clearSettings() {
  accountEmail = "";
  $("menu").open = $("settings").open = $("firstMix").open = false;
  for (const lesson of $("firstMix").querySelectorAll("details")) lesson.open = false;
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
      showQuickStart();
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
channel.onmessage = () => {
  if (!working()) return lock("Session changed in another window.");
  // Another tab may have signed out, switched account or only refreshed this one.
  suspend("Session changed in another window. Checking your account…");
  const epoch = generation;
  verify().then(identity => { if (epoch === generation) showIdentity(identity); })
    .catch(() => { /* A rejected session has already locked the workspace. */ });
};
window.addEventListener("focus", () => {
  if (owner && !document.hidden) suno.refresh();
});
window.onoffline = () => working()
  ? interrupted("Offline. Your changes are still in this tab. Keep it open and reconnect.")
  : lock("Offline. Reconnect to sign in.");
window.onbeforeunload = event => { if (working() && (dirty || midi.pending())) event.preventDefault(); };
// Safari can leave without the warning above and restore the page on Back.
window.onpagehide = event => {
  if (event.persisted && working() && (dirty || midi.pending())) suspend("Checking your session…");
  else lock();
};
window.onpageshow = event => {
  if (!event.persisted) return;
  if (working()) interrupted("Checking your session…");
  else run(enter, false);
};
document.onvisibilitychange = () => {
  if (!owner) return;
  if (document.hidden) { pause(); $("desk").hidden = true; }
  else {
    const epoch = generation;
    verify().then(() => {
      check(epoch);
      if (!document.hidden && !suspended && navigator.onLine) {
        $("desk").hidden = false;
        suno.refresh();
      }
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
  catch { throw Error("Choose a complete MP3 or 16/24-bit FLAC or PCM WAV at 44.1 or 48 kHz, up to six minutes."); }
  const { channels, rate, frames, view, start, stride } = info;
  const length = frames / rate;
  if (seconds + length > secondsLimit) throw Error("Use at most six minutes across all stems.");
  let buffer;
  if (info.mp3 || info.flac) {
    // Pass only verified frame ranges, never embedded artwork or other metadata.
    try {
      const decoder = new OfflineAudioContext(2, 1, rate);
      buffer = await decoder.decodeAudioData(bytes.slice(start, info.end).buffer);
      if (info.flac && (buffer.length !== frames || buffer.numberOfChannels !== channels)) throw Error();
      if (buffer.length > frames || buffer.numberOfChannels > 2) throw Error();
    } catch { throw Error("Cannot decode this MP3 or FLAC. Try a PCM WAV instead."); }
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
let mainMeters, mainPeak = 0;
function connect(context, from, only, clip) {
  const live = context === audio;
  // Meters tap the live signal in stereo. Exports never pass through them.
  const tap = node => {
    node.channelCount = 2;
    node.channelCountMode = "explicit";
    const split = context.createChannelSplitter(2);
    node.connect(split);
    return [0, 1].map(channel => {
      const analyser = context.createAnalyser();
      analyser.fftSize = 2048;
      split.connect(analyser, channel);
      return analyser;
    });
  };
  const main = live ? context.createGain() : context.destination;
  if (live) {
    main.connect(context.destination);
    mainMeters = tap(main);
    mainPeak = 0;
  }
  const gains = tracks.map(track => {
    const gain = context.createGain();
    gain.gain.value = level(track);
    gain.connect(main);
    return gain;
  });
  returns.connect(context, gains, main, live);
  // Prepare convolution before scheduling so the first hit reaches every send.
  const when = context.currentTime;
  const nodes = tracks.map((track, i) => {
    const gain = gains[i];
    const sources = only && only !== track ? [] :
      schedule(context, clip ? { ...track, clips: [clip] } : track, gain, when, from);
    return live ? { sources, gain, meters: tap(gain) } : { sources, gain };
  });
  return { nodes, when };
}
// Compare only the editable controls. A changed stem list invalidates the
// baseline without retaining a second copy of the private audio.
const returns = mountReturns($("returns"), { readTracks: () => tracks, check: () => check(generation), changed });
let inserts = [];
$("effectType").replaceChildren(...effects.map(d=>new Option(d.name,d.id)));
function referenceOptions(select, index, list) {
  select.replaceChildren(new Option("Choose a reference…",""),
    ...list.map((t,i)=>new Option((i+1)+" · "+t.name,i)));
  select.value = list[index] ? String(index) : "";
}
function drawInserts() {
  $("addEffect").disabled = inserts.length >= 12;
  $("inserts").replaceChildren(...inserts.map((item,i)=>{
    const device = effects.find(d=>d.id===item.id);
    const panel = document.createElement("details");
    const title = document.createElement("summary");
    title.textContent = (i+1)+". "+device.name+(item.bypass?" · bypassed":"");
    panel.append(title);
    const row = document.createElement("div");
    row.className = "row";
    const action = (label,fn,disabled=false)=>{
      const b = document.createElement("button");
      b.type="button"; b.textContent=label; b.disabled=disabled;
      b.onclick=()=>{ fn(); drawInserts(); changed(); };
      row.append(b);
    };
    action(item.bypass?"Enable":"Bypass",()=>{item.bypass=!item.bypass;});
    action("Up",()=>inserts.splice(i-1,0,...inserts.splice(i,1)),i===0);
    action("Down",()=>inserts.splice(i+1,0,...inserts.splice(i,1)),i===inserts.length-1);
    action("Remove",()=>inserts.splice(i,1));
    panel.append(row);
    if (item.id === "match-eq") {
      const label = document.createElement("label");
      label.textContent = "Reference track · after fader";
      const select = document.createElement("select");
      select.dataset.reference = i;
      referenceOptions(select,item.reference,tracks);
      select.onchange = () => {
        if (select.value === "") delete item.reference;
        else item.reference = Number(select.value);
        changed();
      };
      label.append(select);
      panel.append(label);
    }
    if (item.id === "lfo") {
      const label = document.createElement("label");
      label.textContent = "Modulate · linked Utility";
      const target = document.createElement("select");
      target.replaceChildren(new Option("Unmapped",""), new Option("Stereo balance","balance"),
        new Option("Gain","gain"), new Option("Stereo width","width"));
      target.value = item.modulate ?? "";
      target.onchange = () => {
        if (target.value) item.modulate = target.value;
        else delete item.modulate;
        changed();
      };
      label.append(target);
      panel.append(label);
    }
    panel.ontoggle=()=>{
      if (!panel.open || panel.dataset.ready) return;
      panel.dataset.ready = "true";
      for (const p of device.params) {
        const label=document.createElement("label");
        label.textContent=[p.group,p.name].filter(Boolean).join(" · ");
        const input=document.createElement(p.choices.length?"select":"input");
        if (p.choices.length) input.replaceChildren(...p.choices.map((s,n)=>new Option(s,n)));
        else { input.type="number"; input.min=p.min; input.max=p.max; input.step=p.integer?1:"any"; input.required=true; }
        input.value=item.params[p.id]??p.default;
        input.oninput=()=>{ item.params[p.id]=input.value===""?null:Number(input.value); changed(); };
        label.append(input); panel.append(label);
      }
    };
    return panel;
  }));
}
$("addEffect").onclick=()=>{
  if(inserts.length>=12)return;
  const id = $("effectType").value;
  inserts.push({id,params:{},bypass:false,...(id==="match-eq" ? {reference:0} : id==="lfo" ? {modulate:"balance"} : {})});
  drawInserts(); $("inserts").lastElementChild.open=true; changed();
};
function masterSettings() {
  const settings={};
  if(inserts.length)settings.chain=inserts;
  if($("masterWidth").checked)settings.imager={width:Number($("widthAmount").value)};
  if($("masterMax").checked)settings.maximizer={threshold:Number($("maxThreshold").value),ceiling:Number($("maxCeiling").value)};
  if($("masterDuck").checked)settings.sidechain={source:Number($("duckKey").value),target:Number($("duckTarget").value),threshold:Number($("duckThreshold").value)};
  return Object.keys(settings).length ? settings : undefined;
}
function loadMaster(m={},list=tracks){
  inserts=structuredClone(m.chain??[]); drawInserts();
  $("masterPanel").open=false;
  $("masterWidth").checked=!!m.imager;
  $("widthAmount").value=m.imager?.width??1.1;
  $("masterMax").checked=!!m.maximizer;
  $("maxThreshold").value=m.maximizer?.threshold??-6;
  $("maxCeiling").value=m.maximizer?.ceiling??-1;
  $("masterDuck").checked=!!m.sidechain;
  $("duckThreshold").value=m.sidechain?.threshold??-24;
  refreshBus(list,m.sidechain);
}
function refreshBus(list,sidechain){
  for (const select of $("inserts").querySelectorAll("[data-reference]"))
    referenceOptions(select, inserts[select.dataset.reference].reference, list);
  for(const [id,value] of [["duckKey",sidechain?.source??1],["duckTarget",sidechain?.target??0]]){
    $(id).replaceChildren(...list.map((t,i)=>new Option(t.name,i)));
    if(list[value])$(id).value=value;
  }
  $("masterDuck").disabled=list.length<2;
  $("mainFx").hidden=$("masterPanel").hidden=!list.length||$("nativeRender").hidden;
}
$("masterPanel").onchange=e=>{if(e.target!==$("effectType"))changed();};
function controls() {
  return JSON.stringify([$("title").value, masterSettings(), projectTempo, returns.settings(), tracks.map(t => [t.gain, t.mute, t.solo, t.clips, t.sends])]);
}
function changed() {
  clearMasterPreview();
  returns.sync();
  dirty = savedControls !== controls();
  arrangement.sync();
  say(dirty ? "Unsaved changes" : "");
  playing?.forEach(({ gain }, i) => gain.gain.setTargetAtTime(level(tracks[i]), audio.currentTime, .008));
  $("save").disabled = !tracks.length || !$("title").value.trim();
  if ($("firstMix").open) updateLessons();
}
const arrangement = timeline({ position, duration, level, seek,
  tempo: () => projectTempo,
  setTempo(bpm) {
    check(generation);
    if (!Number.isFinite(bpm) || bpm < 20 || bpm > 400 || bpm === projectTempo) return;
    projectTempo = bpm;
    if (tracks.length) changed();
  },
  // Leave room after the last clip for moving it later.
  span: () => (duration() || 60) * (studio.matches && tracks.length ? 1.25 : 1),
  audition(track, clip) {
    check(generation);
    if (!tracks.includes(track)) return;
    pause();
    offset = clip.start;
    startPlayback(track, clip);
  }, check: () => check(generation),
  edited() {
    browse();
    $("seek").max = duration();
    seek(position());
    changed();
    $("tracks").querySelectorAll("canvas").forEach((canvas, i) => waveform(canvas, tracks[i], i, duration()));
  },
  setLevel(i, value) {
    const slider = $("tracks").children[i].querySelector("input");
    slider.value = value;
    slider.dispatchEvent(new Event("input"));
  },
  toggle: (i, key) => $("tracks").children[i].querySelector("." + key).click() });
const midi = mountMidi($("desk"), { run, readTracks: () => tracks, importAudio, pause,
  selection: () => arrangement.selection(), tempo: () => projectTempo });
const agentHint = "Try “mute 2”, “track 1 80%” or “split 4s”";
let scope = "All", center = "edit", mixer = true, docked = false, arranged;
function layout() {
  const wide = studio.matches;
  placeProjects();
  if (wide !== arranged) {
    const nav = $("desk").querySelector("nav"), bar = $("desk").querySelector(".library");
    const session = $("desk").querySelector(".session"), transport = $("desk").querySelector(".transport");
    if (wide) {
      mixer = taller(640);
      bar.querySelector(".mark").after($("menu"));
      session.prepend($("wav"), $("save"));
      $("desk").querySelector(".console").before($("sidebar"));
      $("lanes").after($("add"));
      $("results").before($("connections"));
      $("stage").after($("desk").querySelector(".heads"));
      $("desk").querySelector(".laneHead").append(nav.querySelector(".zoom"));
      $("desk").querySelector(".tabbar").append($("fresh"));
      $("desk").querySelector(".status").append($("space"));
    } else {
      transport.before($("menu"));
      transport.append($("wav"));
      nav.append($("save"), $("desk").querySelector(".zoom"));
      $("stage").before($("desk").querySelector(".heads"));
      bar.append($("fresh"));
      $("editor").querySelector(".tools").append($("space"));
      $("editor").querySelector(".tools").prepend($("add"));
      $("workbench").append($("connections"));
      if (arranged) center = "arrange";
    }
    if (wide && center === "compose") docked = true;
    $("add").firstElementChild.textContent = wide ? "+ Audio track" : "+ Add stems";
    arranged = wide;
  }
  $("browser").open = inline.matches;
  view(center, false);
  browse();
}
// Reuse the real project controls in the mix sheet on upright phones.
function placeProjects() {
  const controls = [$("projects"), $("open"), $("refreshProjects")];
  if (portraitPhone.matches) $("phonePicker").append(...controls);
  else if (studio.matches) {
    $("phoneProjects").after($("projects"), $("open"));
    $("tabs").after($("refreshProjects"));
  }
  else {
    $("phonePicker").append($("projects"), $("open"));
    $("phoneProjects").after($("refreshProjects"));
  }
}
$("phoneProjects").onclick = () => {
  showSheet("nativeCopies");
  if ($("projects").disabled) $("firstMix").open = false;
  $("menu").querySelector(".sheet").scrollTop = 0;
};
function showQuickStart() {
  $("menu").open = $("firstMix").open = true;
  $("menu").querySelector(".sheet").scrollTop = 0;
  $("firstMix").querySelector("summary").focus();
}
$("phoneHelp").onclick = showQuickStart;
function previewExample() {
  const brief = $("create").querySelector("[data-id=brief]");
  return tracks.length && brief?.value === "" ? (tracks[0].mute ? "unmute 1" : "mute 1") : "";
}
function savedMaster() {
  return !dirty && slot !== undefined && !!revision && !$("masterPanel").hidden;
}
function updateLessons() {
  const example = previewExample();
  $("agentLesson").textContent = example
    ? "Try “" + example + "” in this browser. Review the change, then choose Apply edit or leave it unapplied."
    : tracks.length ? "Your brief is still here. To try a free edit, enter “mute 1” and choose Preview locally."
      : "Add a track first. In Agent, enter “mute 1” and choose Preview locally. Only Apply edit changes your mix.";
  $("startCreate").dataset.preview = example;
  $("startCreate").textContent = example ? "Preview “" + example + "” locally" : "Open Agent";
  $("masterLesson").textContent = savedMaster()
    ? "Listen to the saved mix with Main effects. Cloud export includes those effects. Local WAV skips them."
    : "Add effects to Main and save your mix. Return here to hear the saved version with its effects.";
  $("startMaster").dataset.preview = String(savedMaster());
  $("startMaster").textContent = savedMaster() ? "Play saved master" : "Open mastering";
}
$("firstMix").addEventListener("toggle", updateLessons);
$("menu").addEventListener("toggle", updateLessons);
// Quick start shares the ordinary actions and their availability. Opening a
// provider panel never initiates sign-in or submits a request.
function startWith(action) {
  $("menu").open = $("firstMix").open = false;
  action();
}
$("startStudio").onclick = () => startWith(() => $("menu").querySelector("summary").focus());
$("startImport").onclick = () => startWith(() => { view("edit"); $("add").click(); });
$("startPattern").onclick = () => startWith(() => $("patterns").click());
$("startCreate").onclick = () => startWith(() => {
  view("compose");
  $("create").querySelector('[data-id="assist"]')?.click();
  const example = previewExample();
  if (!example || $("startCreate").dataset.preview !== example) return;
  const brief = $("create").querySelector("[data-id=brief]");
  brief.value = example;
  brief.dispatchEvent(new Event("input", { bubbles: true }));
  $("create").querySelector("[data-id=local]").click();
});
$("startMaster").onclick = () => {
  const play = savedMaster() && $("startMaster").dataset.preview === "true";
  $("firstMix").open = false;
  $("mainFx").click();
  if (play) $("listenMaster").click();
};
$("startSuno").onclick = () => startWith(() => view("library"));
function view(active, focus = true) {
  const wide = studio.matches;
  if (wide) {
    if (active === "edit" && focus) mixer = true;
    if (active === "compose" && focus) {
      docked = true;
      if (!inline.matches) $("browser").open = false;
    }
    if (active === "library" && focus) {
      $("browser").scrollTop = 0;
      scope = "Suno";
      $("browser").open = true;
      browse();
    }
  } else center = active === "arrange" && portraitPhone.matches ? "edit" : active;
  if (portraitPhone.matches && focus) {
    $("browser").open = false;
    $("workspace").scrollTop = 0;
  }
  $("mixView").textContent = portraitPhone.matches ? "Stems" : "Mixer";
  const shown = wide ? { edit: mixer, arrange: true, compose: docked } :
    { edit: center === "edit", arrange: center === "arrange", compose: center === "compose", library: center === "library" };
  for (const [id, show] of Object.entries(shown)) $(id).setAttribute("aria-pressed", String(show));
  $("editor").hidden = !shown.edit;
  $("arrangement").hidden = !shown.arrange;
  if (!wide) $("connections").hidden = !shown.library;
  else $("library").setAttribute("aria-pressed",String(scope==="Suno" && $("browser").open));
  // The studio keeps a compact prompt over the timeline when the dock is closed.
  $("create").hidden = $("compose").hidden || !(wide || shown.compose);
  $("workspace").classList.toggle("docked", wide && docked);
  arrangement.paint();
  const agent = $("create").firstElementChild, brief = $("create").querySelector("[data-id=brief]");
  if (agent && shown.compose) agent.open = true;
  if (brief) {
    if (wide && !docked) {
      brief.dataset.prompt ??= brief.placeholder;
      brief.placeholder = agentHint;
    } else if (brief.dataset.prompt) {
      brief.placeholder = brief.dataset.prompt;
      delete brief.dataset.prompt;
    }
  }
  if (focus && active === "compose") {
    if (!portraitPhone.matches) brief?.focus({preventScroll:true});
    $("create").scrollTop = 0;
    if (!portraitPhone.matches) $("create").scrollIntoView({block:"nearest"});
  }
}
// The compact prompt offers local edits only. Model setup and requests stay in the dock,
// next to their target, attached context and cost notes.
function mountPrompt() {
  const composer = $("create");
  const status = composer.querySelector('[data-id="status"]');
  const placeStatus = () => {
    if (portraitPhone.matches) composer.querySelector(".phone-create").append(status);
    else composer.querySelector('[data-id="fill"]').after(status);
  };
  placeStatus();
  portraitPhone.addEventListener("change", placeStatus);
  const dispose = releaseCreate;
  releaseCreate = () => {
    portraitPhone.removeEventListener("change", placeStatus);
    dispose();
  };
  const more = document.createElement("button");
  more.id = "agentMore";
  more.type = "button";
  more.textContent = "Drafts & models →";
  more.onclick = () => view("compose");
  $("create").querySelector(".prompt-pane > .row").append(more);
  const agent = $("create").firstElementChild;
  // Start as a pill on short screens so that it does not hide the lanes.
  agent.open = taller(860) && (innerWidth > 1024 || tracks.length < 5);
  agent.ontoggle = () => {
    if (agent.open || !docked || !studio.matches) return;
    docked = false;
    view(center, false);
  };
  $("create").querySelector("[data-id=brief]").onkeydown = event => {
    if (event.key !== "Enter" || event.shiftKey || event.isComposing || docked || !studio.matches) return;
    event.preventDefault();
    $("create").querySelector("[data-id=local]").click();
  };
}
$("sidebar").onclick = () => {
  $("browser").open = !$("browser").open;
  $("sidebar").setAttribute("aria-expanded", String($("browser").open));
};
$("browser").ontoggle = () => {
  $("sidebar").setAttribute("aria-expanded", String($("browser").open));
  browse();
};
document.addEventListener("pointerdown", event => {
  if (!$("menu").contains(event.target)) $("menu").open = false;
});
// Saving a form disables it and drops focus, so listen on the document.
document.addEventListener("keydown", event => {
  if (event.key !== "Escape" || !$("menu").open) return;
  $("menu").open = false;
  $("menu").firstElementChild.focus();
});
studio.onchange = inline.onchange = layout;
layout();
function browse() {
  if (!owner) return;
  const query = $("find").value.trim().toLowerCase();
  const available = !$("suno").hidden;
  if (!available && scope === "Suno") scope = "All";
  for (const button of $("filters").children) {
    button.hidden = button.dataset.scope === "Suno" && !available;
    button.setAttribute("aria-pressed", String(scope === button.dataset.scope));
  }
  const results = $("results");
  if (studio.matches) {
    $("connections").hidden = scope !== "Suno";
    $("library").setAttribute("aria-pressed", String(scope === "Suno" && $("browser").open));
  }
  // The connected panel already lists the loaded songs.
  results.hidden = studio.matches && scope === "Suno" && !query;
  results.replaceChildren();
  let count = 0, group;
  function add(kind, label, action) {
    if ((scope !== "All" && scope !== kind) || !label.toLowerCase().includes(query)) return;
    if (group !== kind) {
      const heading = document.createElement("h3");
      heading.textContent = group = kind;
      results.append(heading);
    }
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = button.title = label;
    button.onclick = () => {
      check(generation);
      if (!inline.matches) $("browser").open = false;
      action();
    };
    results.append(button);
    count++;
  }
  if (!$("add").disabled) add("Actions", "Import audio", () => { view("edit"); $("add").click(); });
  add("Actions", "New mix", () => $("fresh").click());
  if (!$("compose").hidden) {
    add("Actions", "Create with an agent", () => view("compose"));
    add("Actions", "Step sampler", () => {
      view("compose");
      $("steps").closest("details").open = true;
      $("steps").firstElementChild.focus();
    });
  }
  for (const row of rows) add("Projects", row.name, () => {
    $("projects").value = row.slot;
    $("open").click();
  });
  tracks.forEach((track, i) => add("Tracks", (i+1) + " · " + track.name, () => {
    view("edit");
    const strip = $("tracks").children[i];
    (portraitPhone.matches ? strip : strip.querySelector("input")).focus();
  }));
  for (const option of $("clipList").options) add("Clips", option.textContent, () => {
    view("arrange");
    $("clipList").value = option.value;
    $("clipList").dispatchEvent(new Event("change"));
    if (portraitPhone.matches) say("Playhead moved. Rotate to edit the clip.");
    else $("stage").focus();
  });
  const { count: loaded, more, loading } = suno.library();
  if (!results.hidden && (scope === "Suno" || scope === "All")) {
    for (const use of $("suno").querySelectorAll(".suno-use[data-song]")) add("Suno", use.dataset.song, () => {
      view("library");
      use.focus();
    });
  }
  const searching = query && (scope === "Suno" || scope === "All");
  const matches = count ? count + (count === 1 ? " result" : " results") : "No matches";
  $("matches").textContent = results.hidden ? "" : searching && loaded
    ? matches + " · " + loaded + (loaded === 1 ? " Suno song searched" : " Suno songs searched")
    : scope === "Suno" && !loaded ? "No Suno songs loaded." : matches;
  if (searching && more) {
    const load = document.createElement("button");
    load.type = "button";
    load.textContent = loading ? "Loading more…" : "Search more Suno songs";
    load.disabled = loading;
    load.onclick = () => {
      $("find").focus();
      const epoch = generation;
      suno.searchMore(query, () => epoch === generation && $("find").value.trim().toLowerCase() === query &&
        (scope === "Suno" || scope === "All") && !document.hidden);
    };
    results.append(load);
  }
}
new MutationObserver(browse).observe($("suno"), {childList:true, subtree:true, attributes:true, attributeFilter:["hidden"]});
$("filters").onclick = event => {
  if (!event.target.dataset.scope) return;
  $("browser").scrollTop = 0;
  scope = event.target.dataset.scope;
  browse();
};
$("find").oninput = browse;
$("find").onkeydown = event => {
  if (event.key === "Enter") {
    event.preventDefault();
    $("results").querySelector("button")?.focus();
  }
};
document.addEventListener("keydown", event => {
  if (!(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== "k" || $("desk").hidden || busy) return;
  event.preventDefault();
  $("browser").open = true;
  $("find").focus();
  $("find").select();
});
for (const id of ["edit", "arrange", "compose", "library"]) $(id).onclick = () => {
  check(generation);
  if (studio.matches && $(id).getAttribute("aria-pressed") === "true") {
    // Pressing an open panel closes it.
    if (id === "edit") mixer = false;
    if (id === "compose") docked = false;
    if (id === "library") { scope = "All"; browse(); }
    return view(center, false);
  }
  view(id);
};
portraitPhone.onchange = () => {
  placeProjects();
  if (!studio.matches) view(center, false);
};

function setMix(mix = { name: "Untitled mix" }, next = []) {
  pause(true);
  $("create").dispatchEvent(new Event("mixchange"));
  resetAnalysis();
  clearMasterPreview();
  midi.reset();
  tracks = next;
  projectTempo = mix.tempo ?? 120;
  returns.load(mix.returns);
  loadMaster(mix.master);
  previousLevels = undefined;
  view("edit", false);
  arrangement.reset();
  slot = mix.slot;
  revision = mix.revision || "";
  $("title").value = mix.name;
  savedControls = controls();
  dirty = false;
  draw();
}
const scanned = new WeakMap();
let analysisWork = Promise.resolve();
function resetAnalysis() {
  $("audioAnalysis").hidden = true;
  $("scanSource").replaceChildren();
  $("scanResult").textContent = $("scanBpm").value = "";
  $("warpTarget").value = "";
  $("audioAnalysis").open = false;
}
function selectedSource() {return tracks[Number($("scanSource").value)];}
function refreshAnalysis(){
  const track = selectedSource(), data = track && scanned.get(track.buffer);
  $("scanResult").textContent = data ? [data.key || "Key unclear", data.bpm ? data.bpm.toFixed(1)+" BPM" : "Tempo unclear"].join(" · ") : "Analyzing…";
  $("scanResult").title = data?.warnings.join(" ") || "";
  $("scanBpm").value = track?.manualBpm || data?.bpm?.toFixed(1) || "";
  $("warpAdd").disabled = !track || !Number($("scanBpm").value) || !Number($("warpTarget").value);
}
function scanTracks(){
  const before = $("scanSource").value;
  $("audioAnalysis").hidden = !tracks.length;
  $("scanSource").replaceChildren(...tracks.map((t,i)=>new Option(t.name,i)));
  if(tracks[Number(before)]) $("scanSource").value = before || "0";
  for(const track of tracks){
    const buffer=track.buffer, epoch=generation;
    if(scanned.has(buffer)) continue;
    scanned.set(buffer,null);
    analysisWork=analysisWork.then(async()=>{
      if(epoch!==generation || !tracks.includes(track)) {scanned.delete(buffer);return;}
      let result;
      try{result=await analyzeAudio(buffer);}
      catch{result={warnings:["Analysis unavailable. Enter the source tempo manually."]};}
      scanned.set(buffer,result);
      if(epoch===generation && selectedSource()===track) refreshAnalysis();
    });
  }
  refreshAnalysis();
}
$("scanSource").onchange=refreshAnalysis;
$("scanBpm").oninput=$("warpTarget").oninput=()=>{
  const track=selectedSource();
  if(track)track.manualBpm=$("scanBpm").value;
  $("warpAdd").disabled=!track || !Number($("scanBpm").value)|| !Number($("warpTarget").value);
};
for(const [id,factor] of [["halfTempo",.5],["twiceTempo",2]]) $(id).onclick=()=>{
  try{$("scanBpm").value=adjustTempo(Number($("scanBpm").value),factor);$("scanBpm").oninput();}
  catch(e){say(e.message);}
};
$("warpAdd").onclick=()=>run(async epoch=>{
  const track=selectedSource(), from=Number($("scanBpm").value), to=Number($("warpTarget").value);
  if(!track||!from||!to)throw Error("Enter both tempos.");
  const length=Math.round(track.buffer.length*from/to);
  if(tracks.length>=trackLimit || bytesUsed()+44+4*length>budget)throw Error("Warped WAV exceeds the cloud mix limit. Use a shorter clip.");
  const buffer=await warpAudio(track.buffer,from,to);
  check(epoch);
  if(!tracks.includes(track))throw Error("Source changed. Select the track again.");
  const file=new File([encode(buffer)],track.name.slice(0,55)+" · "+to+" BPM.wav",{type:"audio/wav"});
  await importAudio([file],epoch);
  tracks.at(-1).mute=true;
  changed();draw();say("Added a muted warped copy. Unmute it and mute the original to compare.");
});
function draw() {
  scanTracks();
  refreshBus(tracks,masterSettings()?.sidechain);
  if ($("firstMix").open) updateLessons();
  $("now").textContent = $("title").value || "Untitled mix";
  $("summary").textContent = tracks.length ? tracks.length + (tracks.length === 1 ? " stem" : " stems") :
    rows.length ? "No stems" : "Empty";
  $("copy").disabled = slot === undefined || rows.length >= 8 || !tracks.length || !$("title").value.trim();
  $("balance").disabled = tracks.length < 2;
  $("undo").disabled = !previousLevels;
  $("seek").max = duration();
  $("save").disabled = !tracks.length || !$("title").value.trim();
  $("remove").disabled = slot === undefined;
  $("rewind").disabled = $("stop").disabled = $("play").disabled = $("wav").disabled = $("seek").disabled = !tracks.length;
  $("choose").disabled = $("add").disabled = tracks.length >= trackLimit || bytesUsed() >= budget;
  $("dropHint").hidden = !tracks.length || $("add").disabled;
  $("space").textContent = tracks.length + " / 8 stems · " + (bytesUsed() / 1048576).toFixed(2) + " / 10 MiB";
  $("tracks").replaceChildren(...tracks.map((track, i) => {
    const card = document.createElement("article");
    card.innerHTML = '<div class="row">' + audioIcon + '<strong></strong><button>Remove</button></div><canvas width="560" height="60"></canvas><div class="row"><button class="mute"><b></b><span>Mute</span></button><button class="solo"><b>S</b><span>Solo</span></button><label>Level <output></output><input type="range" min="0" max="150"></label></div>';
    card.tabIndex = -1;
    card.style.setProperty("--strip", trackColor);
    card.onpointerdown = card.onfocus = () => arrangement.select(i);
    card.querySelector(".mute b").textContent = i + 1;
    card.querySelector("strong").textContent = trackName(track);
    card.querySelector("strong").title = track.name;
    const drop = card.querySelector("button");
    drop.title = "Remove " + track.name;
    drop.setAttribute("aria-label",drop.title);
    drop.textContent = "×";
    card.setAttribute("aria-label", track.name);
    card.querySelector("input").setAttribute("aria-label", "Level for " + track.name);
    const [remove, mute, solo] = card.querySelectorAll("button");
    remove.onclick = () => run(() => { pause(true); previousLevels = savedControls = undefined; tracks.splice(i, 1);
      for (const item of inserts) {
        if (item.reference === i) { delete item.reference; item.bypass = true; }
        else if (item.reference > i) item.reference--;
      }
      $("masterDuck").checked=false; changed(); draw(); });
    for (const [button, key] of [[mute, "mute"], [solo, "solo"]]) {
      button.setAttribute("aria-pressed", track[key]);
      button.title = key === "mute" ? "Mute" : "Solo";
      button.setAttribute("aria-label", button.title + " " + track.name);
      button.onclick = () => run(() => {
        track[key] = !track[key];
        button.setAttribute("aria-pressed", track[key]);
        changed();
      });
    }
    const slider = card.querySelector("input"), value = card.querySelector("output");
    const meter = document.createElement("span");
    meter.className = "meter";
    meter.setAttribute("aria-hidden","true");
    meter.innerHTML = '<i class="signal"></i><i class="signal"></i>';
    const scale = document.createElement("span");
    scale.className = "scale";
    scale.setAttribute("aria-hidden", "true");
    scale.innerHTML = "<i>0</i><i>−6</i><i>−12</i><i>−∞</i>";
    slider.after(meter, scale);
    slider.setAttribute("aria-orientation", "vertical");
    slider.value = Math.round(track.gain * 100);
    const show = () => {
      value.textContent = decibels(track.gain);
      value.title = slider.value + "%";
      slider.setAttribute("aria-valuetext", value.textContent + " dB");
    };
    show();
    slider.ondblclick = () => { slider.value = 100; slider.oninput(); };
    slider.oninput = () => {
      check(generation);
      track.gain = slider.value / 100;
      show();
      changed();
    };
    const wave = card.querySelector("canvas");
    // The transport range provides the same seek action for keyboard users.
    wave.onclick = event => {
      if (!portraitPhone.matches || $("desk").disabled) return;
      const box = wave.getBoundingClientRect();
      seek(duration() * (event.clientX - box.left) / box.width);
    };
    waveform(wave, track, i, duration());
    return card;
  }));
  arrangement.reset(tracks);
  returns.draw();
  drawTabs();
  browse();
  refreshClock();
}
$("title").oninput = () => {
  check(generation);
  $("now").textContent = $("title").value || "Untitled mix";
  drawTabs();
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
    $("menu").open = false;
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
const same = (a, b) => a === b || (!!a && !!b && typeof a === "object" && typeof b === "object" &&
  [...new Set([...Object.keys(a), ...Object.keys(b)])].every(key => same(a[key], b[key])));
// The connection dropped before the reply. Look at the slot instead of repeating the save.
async function savedAnyway(epoch, target, base, mix) {
  await verify();
  check(epoch);
  await list(epoch);
  const row = rows.find(r => r.slot === target);
  if (row && row.revision !== base) {
    const { name, master, tracks, tempo, returns } = await api("load", { slot: target });
    check(epoch);
    if (same({ name, master, tracks, tempo, returns }, mix)) return { revision: row.revision };
  }
  throw Error("Save not confirmed. Your mix is still in this tab. Save again.");
}
function save(copy) {
  return run(async epoch => {
    const free = () => Array.from({length: 8}, (_, i) => i).find(i => !rows.some(r => r.slot === i));
    const title = $("title").value.trim();
    const name = copy ? title.slice(0, 73) + " (copy)" : title;
    if (inserts.some(item=>item.id==="match-eq" && !item.bypass && !tracks[item.reference]))
      throw Error("Choose a reference track for Match EQ or bypass it before saving.");
    const master = masterSettings();
    if(master?.sidechain && master.sidechain.source===master.sidechain.target) throw Error("Choose different sidechain tracks.");
    if(master && [...$("masterPanel").querySelectorAll("input[type=number]")].some(el=>!el.value||!el.validity.valid))throw Error("Check the mastering values.");
    const base = copy ? "" : revision;
    const mix = { master, name, tempo: projectTempo, returns: returns.settings(), tracks: tracks.map(({ buffer, size, seconds, manualBpm, ...track }) => track) };
    let target, result;
    for (let tries = 0; !result; tries++) {
      target = base ? slot : free();
      // The desktop or another tab may have used or freed a slot since the last list.
      if (target === undefined) {
        await list(epoch);
        target = free();
        if (target === undefined) throw Error("Eight mixes saved. Delete one in another tab, then save again.");
      }
      try { result = await api("save", { ...mix, slot: target, revision: base }); }
      catch (error) {
        if (epoch !== generation) throw error;
        if (error.interrupted) result = await savedAnyway(epoch, target, base, mix);
        // A new mix is only ever inserted, so a conflict means that nothing was written.
        else if (!error.conflict || base || tries >= 8) throw error;
        else await list(epoch);
      }
    }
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
$("choose").onclick = $("add").onclick = () => { check(generation); $("files").click(); };
// Accept dropped files anywhere in the studio. Always cancel the browser's
// default, which would open the file and discard unsaved edits.
const holdsFiles = event => event.dataTransfer?.types.includes("Files");
const dropping = on => $("desk").classList.toggle("dropping", on);
window.addEventListener("dragover", event => {
  if (!holdsFiles(event)) return;
  event.preventDefault();
  const ready = !!owner && !busy && !$("desk").hidden && !$("add").disabled;
  event.dataTransfer.dropEffect = ready ? "copy" : "none";
  dropping(ready);
});
window.addEventListener("dragleave", event => { if (!event.relatedTarget) dropping(false); });
window.addEventListener("drop", event => {
  if (!holdsFiles(event)) return;
  event.preventDefault();
  dropping(false);
  const files = [...event.dataTransfer.files];
  if (!owner || $("desk").hidden || !files.length) return;
  importFiles(files);
});
$("files").onchange = () => {
  const files = [...$("files").files];
  $("files").value = "";
  if (!files.length) return;
  importFiles(files);
};
function importFiles(files) {
  if (busy) return;
  if (files.some(file => /\.midi?$/i.test(file.name))) {
    if (files.length !== 1) return say("Open one MIDI file at a time, separately from audio.");
    return midi.importFile(files[0]);
  }
  run(epoch => importAudio(files, epoch));
}
async function importAudio(files, epoch, replace) {
  const index = replace ? tracks.indexOf(replace) : -1;
  if (replace && (index < 0 || files.length !== 1)) throw Error("Choose an existing pattern track.");
  if (tracks.length + files.length - Number(!!replace) > trackLimit ||
      files.reduce((n, f) => n + f.size, bytesUsed() - (replace?.size ?? 0)) > budget)
    throw Error("Use up to eight stems and 10 MiB per mix.");
  const additions = [];
  let seconds = tracks.reduce((sum, t) => sum + (t === replace ? 0 : t.seconds), 0);
  for (const file of files) {
    const bytes = stripFlacTags(new Uint8Array(await file.arrayBuffer()));
    check(epoch);
    let audio = "";
    for (let i = 0; i < bytes.length; i += 24576)
      audio += btoa(String.fromCharCode(...bytes.subarray(i, i + 24576)));
    const decoded = await decode({ name: file.name.slice(0, 80), gain: 1, mute: false, solo: false, audio }, seconds, bytes);
    check(epoch);
    additions.push(decoded);
    seconds += decoded.seconds;
  }
  if (replace) {
    if (tracks[index] !== replace) throw Error("The pattern track changed. Try again.");
    const { gain, mute, solo, clips, sends } = replace;
    if (clips?.some(c => c.offset + c.length > additions[0].seconds + 1e-9))
      throw Error("This pattern is shorter than your edits. Save as a new track instead.");
    Object.assign(additions[0], { gain, mute, solo, clips, sends });
  }
  pause(true);
  previousLevels = savedControls = undefined;
  if (replace) tracks[index] = additions[0];
  else tracks.push(...additions);
  changed();
  draw();
}

function mountSampler() {
  const sampler = document.createElement("details");
  sampler.className = "sampler";
  sampler.innerHTML = '<summary>Step sampler</summary>' +
    '<label>Source clip<select id="sampleSource"></select></label>' +
    '<label>Tempo (BPM)<input id="tempo" type="number" min="40" max="240" value="120"></label>' +
    '<p>Tap steps to trigger the dry clip. Each trigger cuts the last. One bar in 4/4.</p>' +
    '<div id="steps" role="group" aria-label="Sixteenth notes"></div>' +
    '<div class="row"><button id="renderPattern">Add pattern track</button><button id="resetSteps">Reset</button></div>' +
    '<output id="patternStatus" role="status"></output>';
  $("create").querySelector(".prompt-pane").append(sampler);
  $("sampleSource").onchange = () => {
    $("clipList").value = $("sampleSource").value;
    $("clipList").dispatchEvent(new Event("change"));
  };
  $("tempo").oninput = () => { $("patternStatus").textContent = ""; };
  for (let i = 1; i <= 16; i++) {
    const pad = document.createElement("button");
    pad.textContent = i;
    pad.setAttribute("aria-pressed", "false");
    pad.onclick = () => {
      pad.setAttribute("aria-pressed", String(pad.getAttribute("aria-pressed") !== "true"));
      $("patternStatus").textContent = "";
    };
    $("steps").append(pad);
  }
  $("resetSteps").onclick = resetPattern;
  $("renderPattern").onclick = () => run(addPattern);
  syncSampler();
}
function readPattern() {
  return {
    bpm: $("tempo").value,
    steps: [...$("steps").children].flatMap((pad,i) => pad.getAttribute("aria-pressed") === "true" ? [i+1] : []),
  };
}
function writePattern({bpm, steps}) {
  $("tempo").value = bpm;
  [...$("steps").children].forEach((pad,i) => pad.setAttribute("aria-pressed", String(steps.includes(i+1))));
  $("patternStatus").textContent = "Review the steps and add a pattern track when ready.";
  $("steps").closest("details").open = true;
  $("steps").scrollIntoView({block:"nearest"});
}
function resetPattern() {
  if (!$("steps")) return;
  for (const pad of $("steps").children) pad.setAttribute("aria-pressed", "false");
  $("tempo").value = "120";
  $("patternStatus").textContent = "";
}
function syncSampler() {
  if (!$("sampleSource")) return;
  const clips = $("clipList");
  $("sampleSource").replaceChildren(...Array.from(clips.options, option => new Option(option.text, option.value)));
  $("sampleSource").value = clips.value;
  $("sampleSource").disabled = $("renderPattern").disabled = !clips.length;
  $("patternStatus").textContent = clips.length ? "" : "Import a stem or open a mix to start.";
}
new MutationObserver(syncSampler).observe($("clipList"), {childList:true});
$("create").addEventListener("mixchange", resetPattern);

// Render one dry bar. A short release avoids clicks at the next trigger.
async function addPattern(epoch) {
  const selected = arrangement.selection();
  if (!selected || $("sampleSource").value !== selected.lane + "," + selected.index)
    throw Error("Choose a source clip first.");
  const steps = readPattern().steps.map(step => step - 1);
  const bpm = $("tempo").valueAsNumber;
  if (!steps.length || !Number.isInteger(bpm) || bpm < 40 || bpm > 240) {
    $("patternStatus").textContent = "Select steps and a whole tempo from 40 to 240 BPM.";
    return;
  }
  const { clip, lane } = selected;
  const { buffer, name } = tracks[lane];
  const rate = buffer.sampleRate;
  const frames = Math.round(rate * 240 / bpm);
  const bar = new AudioBuffer({length:frames, sampleRate:rate, numberOfChannels:2});
  const at = step => Math.round(frames * step / 16);
  const offset = Math.round(clip.offset * rate);
  for (let channel = 0; channel < 2; channel++) {
    const input = buffer.getChannelData(channel % buffer.numberOfChannels);
    const output = bar.getChannelData(channel);
    steps.forEach((step, i) => {
      const start = at(step);
      const length = Math.min(at(steps[i+1] ?? 16) - start, Math.floor(rate * clip.length), input.length - offset);
      for (let n = 0; n < length; n++)
        output[start+n] = input[offset+n] * Math.min(1, (length-n-1) / (rate * .003));
    });
  }
  const file = new File([encode(bar)], bpm + " BPM · " + name.slice(0,54) + " pattern.wav", {type:"audio/wav"});
  await importAudio([file], epoch);
  view("edit");
  const added = $("tracks").lastElementChild;
  (portraitPhone.matches ? added : added.querySelector("input")).focus();
  say("Pattern added as a new track. Solo it to listen. Save to keep it.");
}
$("play").onclick = () => {
  if (playing) return pause();
  startPlayback();
};
function startPlayback(only, clip) {
  $("masterAudio").pause();
  run(async epoch => {
    check(epoch);
    const seen = interruptions;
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
    // Do not start by surprise after a long reconnection.
    if (document.hidden || seen !== interruptions) return;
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
$("stop").onclick = () => {
  check(generation);
  pause(true);
  arrangement.tick(true);
  refreshClock();
};
$("seek").oninput = () => seek(Number($("seek").value));
const time = t => Math.floor(t / 60) + ":" + String(Math.floor(t % 60)).padStart(2, "0");
const samples = new Float32Array(2048);
function peakOf(analyser) {
  analyser.getFloatTimeDomainData(samples);
  let peak = 0;
  for (const sample of samples) peak = Math.max(peak, Math.abs(sample));
  return peak;
}
function showPeaks(host, peaks) {
  host?.querySelectorAll(".signal").forEach((bar, channel) => {
    const fraction = Math.min(1, Math.max(0, 1 + Math.log10(peaks[channel]) / 3));
    bar.style.setProperty("--peak", Math.round(fraction * 100) + "%");
  });
}
function refreshClock() {
  if (!owner) return;
  if (expired()) return lock("Session ended.");
  if (playing && auditionEnd !== undefined && position() >= auditionEnd) {
    const end = auditionEnd;
    pause();
    offset = end;
  } else if (playing && clock() >= duration() + returns.tail()) pause(true);
  if (playing && !portraitPhone.matches) {
    playing.forEach(({ meters }, i) => {
      const peaks = meters.map(peakOf);
      showPeaks($("tracks").children[i], peaks);
      showPeaks($("laneLabels").children[i], peaks);
    });
    const peaks = mainMeters.map(peakOf);
    showPeaks($("main"), peaks);
    mainPeak = Math.max(mainPeak, ...peaks);
    $("peak").textContent = decibels(mainPeak);
    $("peak").classList.toggle("over", mainPeak > 1);
  }
  $("seek").value = position();
  if (portraitPhone.matches && tracks.length) {
    const at = (100 * position() / (duration() || 1)).toFixed(3) + "%";
    if ($("tracks").style.getPropertyValue("--at") !== at) $("tracks").style.setProperty("--at", at);
  }
  updateProfile();
  $("desk").classList.toggle("dirty", !!dirty);
  const text = time(position()) + " / " + time(duration());
  if ($("clock").textContent !== text) $("clock").textContent = text;
  arrangement.tick(!!playing);
}
setInterval(refreshClock, 50);
$("mainFx").onclick = () => {
  check(generation);
  $("menu").open = true;
  $("masterPanel").open = true;
  $("masterPanel").scrollIntoView({block:"nearest"});
  $("effectType").focus({preventScroll:true});
};
function clearMasterPreview() {
  const player = $("masterAudio");
  if (player.hasAttribute("src")) {
    player.pause();
    URL.revokeObjectURL(player.src);
    player.removeAttribute("src");
    player.load();
  }
  player.hidden = true;
  $("masterNotice").textContent = "";
}
$("masterAudio").onplay = () => {
  if (!working() || suspended || expired() || document.hidden || dirty) return clearMasterPreview();
  if (playing) pause();
};
$("masterPanel").addEventListener("toggle", () => {
  if (!$("masterPanel").open) $("masterAudio").pause();
});
$("menu").addEventListener("toggle", () => {
  if (!$("menu").open) $("masterAudio").pause();
});
async function renderSaved(epoch, format) {
  if (dirty || slot === undefined || !revision) throw Error("Save the mix before rendering it in the cloud.");
  say("Rendering saved mix on Pressure One…");
  const response = await fetch("/v1/mobile", {
    method: "POST", cache: "no-store", redirect: "error", credentials: "same-origin",
    headers: { "Content-Type": "application/json", "X-Pressure-Owner": owner },
    body: JSON.stringify({ action: "render", slot, revision, format }), signal: AbortSignal.timeout(50000),
  });
  check(epoch);
  if (response.status === 401) return lock("Session ended. Sign in again.");
  if (response.status === 409) throw Error("Mix changed elsewhere. Reopen it before rendering.");
  if (!response.ok || response.headers.get("content-type") !== "audio/"+format)
    throw Error("Cloud render unavailable. Use Export WAV on this device.");
  const wav = await response.blob();
  check(epoch);
  await verify();
  check(epoch);
  return wav;
}
$("listenMaster").onclick = () => run(async epoch => {
  pause();
  clearMasterPreview();
  const notice = $("masterNotice");
  notice.textContent = "Rendering saved master…";
  const version = revision, seen = interruptions;
  try {
    const wav = await renderSaved(epoch, "wav");
    if (!wav || version !== revision || dirty || seen !== interruptions || document.hidden) {
      notice.textContent = "";
      return;
    }
    const player = $("masterAudio");
    player.src = URL.createObjectURL(wav);
    player.hidden = false;
    notice.textContent = "Saved master · 48 kHz stereo";
    say("Saved master ready.");
    // Some browsers only permit playback after a second gesture.
    if ($("menu").open && $("masterPanel").open) {
      try { await player.play(); } catch { if (!player.hidden) notice.textContent = "Press play to hear the saved master."; }
    }
  } catch (error) {
    if (epoch === generation) notice.textContent = error.message;
    throw error;
  }
});
$("nativeRender").onclick = () => run(async epoch => {
  $("menu").open = false;
  const format = $("cloudFormat").value;
  const wav = await renderSaved(epoch, format);
  if (!wav) return;
  const link = document.createElement("a");
  link.download = "Pressure One - Cloud."+format;
  link.href = URL.createObjectURL(wav);
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 30000);
  say("Rendered saved mix · 48 kHz stereo "+format.toUpperCase());
});
$("wav").onclick = () => run(async epoch => {
  pause();
  const frames = Math.ceil(duration() * 48000);
  const offline = new OfflineAudioContext(2, frames + Math.ceil(returns.tail() * 48000), 48000);
  connect(offline, 0);
  const bytes = encode(finishTail(await offline.startRendering(), frames));
  check(epoch);
  await verify();
  check(epoch);
  const link = document.createElement("a");
  link.download = "Pressure One.wav";
  link.href = URL.createObjectURL(new Blob([bytes], { type: "audio/wav" }));
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 1000);
  const { chain = [], ...fixed } = masterSettings() ?? {};
  if (chain.some(insert => !insert.bypass) || Object.keys(fixed).length)
    say("Exported without mastering." + ($("nativeRender").hidden ? "" : " For the mastered mix, save and use Export saved mix · Cloud in the mix menu."));
});
navigator.serviceWorker?.register("/sw.js").catch(() => say("Installation unavailable."));
const loginResult = new URLSearchParams(location.search).get("login");
if (loginResult) history.replaceState(null, "", "/");
if (loginResult === "google") channel.postMessage("changed");
run(async epoch => {
  const options = await api("options");
  $("google").hidden = !options.google;
  $("mcpGrants").hidden = !options.mcp;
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
