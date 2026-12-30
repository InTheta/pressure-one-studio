// SPDX-License-Identifier: GPL-3.0-or-later
// P1COPY1 is the desktop worker's binary envelope. Never interpret device state,
// extract paths or load plug-ins. Only read arrangement metadata for display.
const limit = 256 * 1024 * 1024, chunk = 16 * 1024 * 1024;
const validId = id => typeof id === "string" && /^[0-9a-f]{24}$/.test(id);
const validSize = n => Number.isSafeInteger(n) && n >= 12 && n <= limit;
const validName = s => typeof s === "string" && s.trim() && !/[\p{Cc}\p{Cf}/\\]/u.test(s) &&
  new TextEncoder().encode(s).length <= 255;
const valid = p => validId(p?.id) && validSize(p.bytes) && validName(p.name) &&
  typeof p.sha256 === "string" && /^[0-9a-f]{64}$/.test(p.sha256);
const size = n => (n / 1048576).toFixed(2) + " MiB";
const list = a => Array.isArray(a) ? a : [];
const digest = async data => Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", data)),
  n => n.toString(16).padStart(2, "0")).join("");
class Problem extends Error {}
const invalid = () => { throw new Problem("Invalid desktop copy. Choose a .p1copy archive from Pressure One."); };

export function inspectCopy(data) {
  if (!validSize(data.byteLength)) invalid();
  const view = new DataView(data.buffer, data.byteOffset, data.byteLength);
  const text = new TextDecoder("utf-8", {fatal:true});
  if (text.decode(data.subarray(0, 8)) !== "P1COPY1\n") invalid();
  let at = 8;
  function block() {
    if (at + 4 > data.length) invalid();
    const length = view.getUint32(at, true);
    at += 4;
    if (!length || at + length > data.length) invalid();
    const bytes = data.subarray(at, at + length);
    at += length;
    return bytes;
  }
  const raw = block(), counts = [0,0,0];
  let samples = 0;
  while (at < data.length) {
    const kind = data[at++];
    if (kind < 1 || kind > 3 || ++samples > 2048) invalid();
    const b = block();
    if (b.length <= 44) invalid();
    const tag = (i, s) => [...s].every((c, j) => b[i + j] === c.charCodeAt(0));
    const offset = kind === 2 ? b.subarray(0,4097).findIndex(byte => byte !== 0) : 0;
    const ok = kind === 1 ? tag(0, "RIFF") && tag(8, "WAVE") :
      kind === 2 ? offset >= 0 && (tag(offset, "ID3") || (b.length - offset >= 4 && b[offset] === 255 && (b[offset+1] & 224) === 224)) :
      tag(0, "fLaC") && !(b[4] & 127) && !b[5] && !b[6] && b[7] === 34;
    if (!ok) invalid();
    counts[kind - 1]++;
  }
  // Large documents may include opaque state. Still allow verified transfer.
  if (raw.length > 16 * 1024 * 1024) return null;
  let doc;
  try { doc = JSON.parse(text.decode(raw)); } catch { invalid(); }
  const p = doc?.project;
  if (doc?.format !== "suhina" || !Number.isSafeInteger(doc.version) || doc.version < 0 ||
      !Array.isArray(p?.contents)) invalid();
  const tracks = list(p.tracks), channels = list(p.channels);
  const byTrack = new Map(), devices = new Map();
  let total = 0, end = 0;
  for (const lane of list(p.arrangement?.lanes)) {
    const clips = byTrack.get(lane.track) ?? [];
    for (const clip of list(lane.clips)) {
      if (!Number.isFinite(clip.start) || !Number.isFinite(clip.length) || clip.length <= 0 ||
          !Number.isFinite(clip.start + clip.length)) continue;
      end = Math.max(end, clip.start + clip.length);
      total++;
      clips.push(clip);
    }
    byTrack.set(lane.track, clips);
  }
  for (const channel of channels) devices.set(channel.id, list(channel.devices).length);
  const names = ["WAV","MP3","FLAC"];
  const tempo = p.transport?.tempo_bpm;
  return {
    total, end, tempo: Number.isFinite(tempo) ? tempo : null, tracks: tracks.length,
    devices: channels.reduce((n,c) => n + list(c.devices).length, 0),
    notes: p.contents.reduce((n,c) => n + list(c.lanes).reduce((sum,l) => sum + list(l.notes).length, 0), 0),
    samples: counts.map((n,i) => n ? n + " " + names[i] : "").filter(Boolean).join(", "),
    rows: tracks.slice(0,64).map((t,i) => ({
      name: typeof t.name === "string" ? t.name.slice(0,100) : "Track " + (i + 1),
      midi: t.notes === true, devices: devices.get(t.channel) ?? 0,
      clips: byTrack.get(t.id) ?? [],
    })),
  };
}

function overview(root, project, info) {
  root.replaceChildren();
  root.hidden = false;
  const add = (tag, value) => {
    const el = document.createElement(tag);
    el.textContent = value;
    root.append(el);
    return el;
  };
  add("strong", project.name + " · Read only · Archived");
  if (!info) return add("p", "Large document. Restore in the desktop app to inspect it.");
  const { total, end, tempo, tracks, devices, notes, samples, rows } = info;
  add("p", [tempo && tempo + " BPM", tracks + " tracks", total + " arrangement clips", notes + " MIDI notes",
    devices + " devices", samples || "No bundled samples"].filter(Boolean).join(" · "));
  if (end) add("small", "Arrangement · 0 to " + Number(end.toFixed(2)) + " beats");
  for (const row of rows) {
    add("strong", row.name);
    add("small", (row.midi ? "MIDI · " : "") + row.clips.length + " clips · " + row.devices + " devices");
    if (!end) continue;
    const canvas = add("canvas", "");
    canvas.width = 720;
    canvas.height = 24;
    canvas.setAttribute("aria-hidden", "true");
    const context = canvas.getContext("2d");
    for (const clip of row.clips.slice(0,2000)) {
      context.fillStyle = clip.enabled === false ? "#62686a" : row.midi ? "#4fe0a6" : "#ff9939";
      context.fillRect(720 * (clip.start / end), 2, Math.max(1, 720 * (clip.length / end) - 2), 20);
    }
  }
  if (tracks > rows.length) add("small", "Showing the first " + rows.length + " tracks.");
}

export function mountCopies(panel, { session, check, signOut }) {
  const el = name => panel.querySelector("#native" + name);
  const notice = text => { el("Notice").textContent = text; };
  let active, allowance, projects = [];
  const selected = () => projects.find(p => p.id === el("List").value);
  const buttons = () => {
    for (const button of el("Rows").children) button.disabled = !!active;
    el("Busy").hidden = !active;
    el("Refresh").disabled = el("File").disabled = !!active;
    el("List").disabled = !!active || !projects.length;
    el("Inspect").disabled = el("Download").disabled = !!active || !selected();
    el("Upload").disabled = !!active || !el("File").files.length;
  };
  const clearOverview = () => {
    el("Overview").hidden = true;
    el("Overview").replaceChildren();
  };
  function show(items, quota) {
    if (!Array.isArray(items) || items.length > 100 || !items.every(valid)) throw new Problem("Unexpected cloud copy list.");
    const last = el("List").value;
    projects = items;
    const {maxCopies, maxBytes, maxProjectBytes, usedBytes, pendingBytes, pendingCount} = quota ?? {};
    const known = [maxCopies, maxBytes, maxProjectBytes, usedBytes, pendingBytes, pendingCount]
      .every(n => Number.isSafeInteger(n) && n >= 0);
    allowance = known ? quota : undefined;
    el("Quota").textContent = known
      ? items.length + "/" + maxCopies + " copies · " + size(usedBytes) + " of " + size(maxBytes) +
        " · " + size(maxProjectBytes) + " per copy" +
        (pendingCount ? " · " + pendingCount + " pending (" + size(pendingBytes) + ")" : "")
      : "";
    el("Rows").replaceChildren(...items.map(project => {
      const button = document.createElement("button");
      button.textContent = "Preview · " + project.name + " · " + size(project.bytes) + " · " + project.id.slice(-6);
      button.onclick = () => {
        el("List").value = project.id;
        el("Inspect").click();
      };
      return button;
    }));
    el("List").replaceChildren(...items.map(p => new Option(p.name + " · " + size(p.bytes) + " · " + p.id.slice(-6), p.id)));
    if (!items.length) el("List").add(new Option("No desktop copies", ""));
    if (items.some(p => last === p.id)) el("List").value = last;
  }
  const task = work => async () => {
    if (active) return;
    const { epoch, owner } = session();
    const controller = active = new AbortController();
    const guard = () => { controller.signal.throwIfAborted(); check(epoch); };
    const request = async (path, body, type = "application/octet-stream") => {
      guard();
      const response = await fetch("/v1/mobile/" + path, {
        method: !body ? "GET" : type === "application/json" ? "POST" : "PUT", body,
        headers: { "X-Pressure-Owner":owner, ...(body ? {"Content-Type":type} : {}) },
        cache: "no-store", redirect: "error", credentials: "same-origin", referrerPolicy: "same-origin",
        signal: AbortSignal.any([controller.signal, AbortSignal.timeout(120000)]),
      });
      guard();
      if (response.status === 401) { signOut(); throw Error(); }
      if (!response.ok) {
        const stage = path === "uploads" ? "Starting upload" : path.startsWith("uploads/") ?
          "Uploading part " + (Number(path.split("/").pop()) + 1) : path === "projects" ? "Listing copies" : "Downloading copy";
        throw new Problem(({
        404:"Copy unavailable. Refresh the list.", 409:"Cloud limit or upload conflict. Refresh before uploading again.",
        413:"This copy exceeds the cloud size limit.", 422:"Verification failed. Check the archive and refresh.",
        503:"Cloud storage unavailable. Refresh before trying again.",
        })[response.status] || stage + " failed (HTTP " + response.status + "). Refresh before trying again.");
      }
      return response;
    };
    buttons();
    el("Progress").removeAttribute("value");
    try {
      guard();
      await work(request, guard);
    } catch (error) {
      if (active === controller) notice(controller.signal.aborted ? "Transfer stopped. Refresh to check the cloud." :
        error instanceof Problem ? error.message : "Could not verify the transfer. Refresh before trying again.");
    } finally {
      if (active === controller) { active = null; buttons(); }
    }
  };
  const refresh = task(async (request, guard) => {
    notice("Checking private copies…");
    const data = await (await request("projects")).json();
    guard();
    clearOverview();
    show(data.projects, data.quota);
    notice(projects.length ? "Choose a copy to preview or download." : "Save a cloud copy on desktop or upload a .p1copy file here.");
  });
  el("List").onchange = () => { clearOverview(); notice(""); };
  el("Cancel").onclick = () => active?.abort();
  el("Refresh").onclick = refresh;
  el("File").onchange = () => { buttons(); notice(""); };
  el("Upload").onclick = task(async (request, guard) => {
    const file = el("File").files[0];
    if (!file || !validSize(file.size) || !/\.p1copy$/i.test(file.name)) invalid();
    if (allowance && file.size > allowance.maxProjectBytes)
      throw new Problem("This account allows " + size(allowance.maxProjectBytes) + " per copy. Choose a smaller archive.");
    const name = file.name.slice(0,-7).trim();
    if (!validName(name)) throw new Problem("Choose a shorter file name without special characters.");
    notice("Checking archive…");
    const bytes = new Uint8Array(await file.arrayBuffer());
    guard();
    inspectCopy(bytes);
    const sha256 = await digest(bytes);
    const { id } = await (await request("uploads", JSON.stringify({name,bytes:bytes.length,sha256}), "application/json")).json();
    if (!validId(id)) throw Error();
    const progress = el("Progress");
    progress.max = bytes.length;
    progress.value = 0;
    for (let start = 0; start < bytes.length; start += chunk) {
      const end = Math.min(start + chunk, bytes.length);
      notice("Uploading part " + (1 + start / chunk) + " of " + Math.ceil(bytes.length / chunk) + "…");
      const answer = await (await request("uploads/" + id + "/" + start / chunk, bytes.subarray(start,end))).json();
      guard();
      if (answer.received !== end) throw Error();
      progress.value = end;
      if (end === bytes.length) {
        const p = answer.project;
        if (!valid(p) || p.sha256 !== sha256 || p.bytes !== bytes.length) throw Error();
        clearOverview();
        const previous = projects.find(other => other.id === p.id);
        show([p,...projects.filter(other => other.id !== p.id)].slice(0,100),
          allowance && {...allowance, usedBytes:allowance.usedBytes + p.bytes - (previous?.bytes ?? 0)});
        el("List").value = p.id;
        el("File").value = "";
        notice("Private copy saved and verified.");
      }
    }
  });
  const receive = download => task(async (request, guard) => {
    const project = selected();
    clearOverview();
    notice("Receiving " + size(project.bytes) + "…");
    const response = await request("projects/" + project.id);
    if (Number(response.headers.get("content-length")) !== project.bytes ||
        response.headers.get("x-project-sha256") !== project.sha256) throw Error();
    const progress = el("Progress"), reader = response.body.getReader();
    progress.max = project.bytes;
    progress.value = 0;
    const bytes = new Uint8Array(project.bytes);
    let at = 0;
    for (;;) {
      const { done, value } = await reader.read();
      guard();
      if (done) break;
      if (at + value.length > project.bytes) { await reader.cancel(); throw Error(); }
      bytes.set(value, at);
      at += value.length;
      progress.value = at;
    }
    notice("Verifying copy…");
    if (at !== project.bytes || await digest(bytes) !== project.sha256)
      throw new Problem("Verification failed. The file was not opened or downloaded.");
    guard();
    if (!download) {
      overview(el("Overview"), project, inspectCopy(bytes));
      if (panel.open && panel.closest("#menu").open) {
        el("Overview").focus({preventScroll:true});
        el("Overview").scrollIntoView({block:"start"});
      }
      notice("Verified preview. No plug-ins or samples run in the browser.");
    } else {
      if (document.hidden) throw Error();
      const link = document.createElement("a");
      link.href = URL.createObjectURL(new Blob([bytes], {type:"application/octet-stream"}));
      link.download = project.name + ".p1copy";
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 1000);
      notice("Verified. Download started.");
    }
  });
  el("Inspect").onclick = receive(false);
  el("Download").onclick = receive(true);
  return { refresh, reset() {
    active?.abort();
    active = null;
    projects = [];
    allowance = undefined;
    clearOverview();
    el("File").value = "";
    el("Quota").textContent = "";
    el("Rows").replaceChildren();
    el("List").replaceChildren();
    notice("");
    buttons();
  } };
}
