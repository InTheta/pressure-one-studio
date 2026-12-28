// SPDX-License-Identifier: GPL-3.0-or-later
// The pattern editor: a dialog over the studio with a piano roll, MIDI file import and
// audio slices. MIDI files are read here and never uploaded. Only a rendered stem joins the mix.
import { clipsFor } from "./arrange.mjs";
import { budget, secondsLimit, trackLimit } from "./wav.mjs";
import { ppq, noteLimit, fileLimit, firstPad, sounds, meters, barTicks, patternTicks, patternSeconds, barsFit,
  pitchName, rowName, isSlice, blank, validatePattern, parseMidi, soundFor, importNotes, fingerprint, equalSlices,
  transientSlices, fitTempo, layOut, renderPattern, encodePattern, encodedSize, patternOf } from "./midi.mjs";

const lengths = [["1 bar", 0], ["1/2", 192], ["1/4", 96], ["1/8", 48], ["1/8 T", 32], ["1/16", 24], ["1/16 T", 16], ["1/32", 12]];
const ruler = 22, gutter = 64;
const icon = path => '<svg aria-hidden="true" viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" stroke-linecap="round"><path d="' + path + '"/></svg>';
const options = rows => rows.map(([text, value]) => '<option value="' + value + '">' + text + "</option>").join("");
const markup = `
<div class="midi-bar">
<select data-midi="pattern" aria-label="Pattern to edit"></select>
<button type="button" data-midi="import">${icon("M12 3v11m-4-4 4 4 4-4M4 16v4h16v-4")}<span>Import MIDI</span></button>
<input type="file" data-midi="file" accept=".mid,.midi,audio/midi,audio/x-midi" hidden>
<button type="button" data-midi="close" aria-label="Close pattern editor" title="Close. Your pattern stays in this tab.">${icon("M6 6l12 12M18 6 6 18")}</button>
</div>
<div class="midi-bar" data-midi="part-row" hidden>
<label>MIDI part<select data-midi="part"></select></label>
<label>From bar<input data-midi="from" type="number" min="1" max="1" step="1" value="1"></label>
</div>
<div class="midi-bar midi-transport">
<button type="button" data-midi="play" class="primary">Play</button>
<label>Sound<select data-midi="sound">${options(Object.entries(sounds).map(([id, name]) => [name, id]))}</select></label>
<label>BPM<input data-midi="bpm" type="number" min="20" max="400" step="any"></label>
<label>Bars<input data-midi="bars" type="number" min="1" max="64" step="1"></label>
<label>Meter<select data-midi="meter">${options(meters.map(m => [m, m]))}</select></label>
</div>
<div class="midi-slices" data-midi="slices" hidden>
<div class="midi-bar">
<label>Audio source<select data-midi="source"></select></label>
<label>Cut into<select data-midi="cut">${options([4, 8, 16, 32].map(n => [n + " equal slices", "equal " + n])
  .concat([8, 16, 32].map(n => ["Up to " + n + " hits", "hits " + n])))}</select></label>
<label>Slice<select data-midi="slice"></select></label>
<label>Starts at (s)<input data-midi="slice-start" type="number" min="0" max="360" step="0.001"></label>
<button type="button" data-midi="fit" title="Set the tempo so the source fills whole bars">Fit tempo</button>
<button type="button" data-midi="lay" title="Replace the notes with every slice in its original order">Lay out slices</button>
</div>
<canvas data-midi="wave" aria-hidden="true"></canvas>
</div>
<div class="midi-bar">
<label>Grid<select data-midi="grid">${options(lengths.slice(2).map(([text, ticks]) => [text, ticks]))}</select></label>
<label>Note length<select data-midi="length">${options(lengths)}<option value="other" hidden>Other</option></select></label>
<label class="midi-velocity">Velocity <output data-midi="velocity-value"></output><input data-midi="velocity" type="range" min="1" max="127" value="100"></label>
<button type="button" data-midi="all">Select all</button>
<button type="button" data-midi="delete">Delete</button>
<button type="button" data-midi="undo" aria-label="Undo pattern edit" title="Undo">&#8630;</button>
<button type="button" data-midi="redo" aria-label="Redo pattern edit" title="Redo">&#8631;</button>
<button type="button" data-midi="out" aria-label="Zoom pattern out">&#8722;</button>
<button type="button" data-midi="in" aria-label="Zoom pattern in">+</button>
</div>
<div class="midi-roll" data-midi="scroller"><div data-midi="content">
<canvas data-midi="roll" tabindex="0" role="application" aria-label="Piano roll" aria-describedby="midi-keys"></canvas>
</div></div>
<p id="midi-keys">Tap an empty cell to add a note. Drag a note to move it, or its right edge to change its length. Keyboard: arrows move the cursor, Enter adds a note, Alt with arrows moves the selection, Shift with left or right changes its length, Delete removes it and Space plays.</p>
<output data-midi="cell" class="midi-hidden" role="status"></output>
<div class="midi-bar midi-foot">
<div><output data-midi="status" role="status"></output><small data-midi="info"></small></div>
<button type="button" data-midi="another" hidden>Save as new track</button>
<button type="button" data-midi="render" class="primary">Add as track</button>
</div>`;

export function mountMidi(desk, { run, readTracks, importAudio, pause, selection = () => undefined, tempo = () => 120 }) {
  const dialog = document.createElement("dialog");
  dialog.id = "midi";
  dialog.setAttribute("aria-label", "Pattern editor");
  dialog.innerHTML = markup;
  desk.append(dialog);
  const parts = Object.fromEntries([...dialog.querySelectorAll("[data-midi]")].map(node => [node.dataset.midi, node]));
  const button = document.createElement("button");
  button.id = "patterns";
  button.type = "button";
  button.title = "Pattern editor";
  button.innerHTML = icon("M3 5h18v14H3zM6 9h5M12 12h4M8 15.5h6") + "<span>Pattern</span>";
  const views = desk.querySelector("nav");
  views?.insertBefore(button, views.querySelector("#library, #save"));

  // Patterns and notes are never changed in place, so undo keeps them by reference.
  let pattern, bound, edited, chosen, previous, future, midi, imported, region, slice, cursor;
  let newLength, newVelocity, perQuarter, drag, scrolled, rendered, seen = 0;
  const coarse = matchMedia("(pointer: coarse)");
  const row = () => coarse.matches ? 28 : 18;
  const grid = () => Number(parts.grid.value);
  const scale = () => perQuarter / ppq;
  const tell = message => { parts.status.textContent = message; };
  const plural = (n, word) => n + " " + word + (n === 1 ? "" : "s");
  const stored = new WeakMap(), prints = new WeakMap();
  const patternIn = track => {
    if (!stored.has(track)) stored.set(track, patternOf(track.audio));
    return stored.get(track);
  };

  function clear() {
    pattern = blank(startTempo());
    bound = midi = imported = region = drag = rendered = undefined;
    edited = scrolled = false;
    chosen = new Set();
    previous = [];
    future = [];
    slice = 0;
    cursor = { pitch: 60, tick: 0 };
    newLength = 24;
    newVelocity = 100;
    perQuarter = coarse.matches ? 128 : 96;
    seen++;
    parts.grid.value = "24";
    parts["part-row"].hidden = true;
    parts.part.replaceChildren();
    parts.cell.textContent = "";
    tell("");
  }
  function startTempo() {
    const bpm = Number(tempo());
    return bpm >= 20 && bpm <= 400 ? bpm : 120;
  }

  // Playback. The preview loops the same samples that become the stem.
  let context, playing, starting = 0, refresh;
  function stop() {
    starting++;
    clearTimeout(refresh);
    playing?.source.stop();
    playing = undefined;
    parts.play.textContent = "Play";
  }
  async function output() {
    if (!context || context.state === "closed") {
      const made = context = new AudioContext();
      made.onstatechange = () => { if (made === context && made.state !== "running") stop(); };
    }
    if (context.state === "running") return;
    let timer;
    const failed = () => Error("Audio unavailable. Check your output and tap Play again.");
    try {
      await Promise.race([context.resume(), new Promise((_, reject) => { timer = setTimeout(() => reject(failed()), 5000); })]);
    } finally { clearTimeout(timer); }
  }
  function audible(buffer) {
    const copy = context.createBuffer(buffer.numberOfChannels, buffer.length, buffer.sampleRate);
    for (let c = 0; c < buffer.numberOfChannels; c++) copy.copyToChannel(buffer.getChannelData(c), c);
    return copy;
  }
  async function samples(alive) {
    if (rendered?.pattern !== pattern) {
      const wanted = pattern, buffer = await renderPattern(wanted, sourceTrack()?.buffer, alive);
      if (!buffer) return;
      rendered = { pattern: wanted, buffer };
    }
    return rendered.buffer;
  }
  const elapsed = () => playing ? (context.currentTime - playing.start) % playing.seconds : 0;
  async function play() {
    const turn = ++starting, epoch = seen;
    const alive = () => turn === starting && epoch === seen && dialog.open && !document.hidden;
    try {
      pause();
      if (!playing) tell("Preparing the sound…");
      // Resume inside the tap, before the render gives up the event.
      const [, buffer] = await Promise.all([output(), samples(alive)]);
      if (!buffer || !alive()) return;
      const source = context.createBufferSource(), gain = context.createGain();
      source.buffer = audible(buffer);
      source.loop = true;
      source.connect(gain).connect(context.destination);
      const now = context.currentTime, seconds = buffer.length / buffer.sampleRate, { bpm } = rendered.pattern;
      // Keep the musical position when the tempo changes.
      const from = playing ? elapsed() * playing.bpm / bpm % seconds : 0;
      if (playing) {
        // Swap an edited loop in time, without a click.
        gain.gain.setValueAtTime(0, now);
        gain.gain.linearRampToValueAtTime(1, now + .01);
        playing.gain.gain.setValueAtTime(1, now);
        playing.gain.gain.linearRampToValueAtTime(0, now + .01);
        playing.source.stop(now + .01);
      }
      source.start(now, from);
      playing = { source, gain, start: now - from, seconds, bpm };
      parts.play.textContent = "Stop";
      if (parts.status.textContent.startsWith("Preparing")) tell("");
      follow();
    } catch (error) {
      if (turn !== starting) return;
      stop();
      tell(error.message);
    }
  }
  function follow() {
    if (!playing) return drawRoll();
    drawRoll();
    requestAnimationFrame(follow);
  }
  let single;
  async function audition(pitch, velocity = newVelocity) {
    if (playing || (pattern.sound === "slices" && !isSlice(pattern, pitch))) return;
    const epoch = seen, slicing = pattern.sound === "slices", bounds = pattern.slices?.bounds;
    const seconds = slicing ? Math.min(6, bounds[pitch - firstPad + 1] - bounds[pitch - firstPad]) : .4;
    const ticks = Math.max(1, Math.ceil(seconds * 2 * ppq));
    const one = { ...pattern, bpm: 120, beats: 4, unit: 4, bars: Math.ceil((ticks + ppq) / (4 * ppq)),
      notes: [[pitch, 0, ticks, velocity]] };
    try {
      const [, buffer] = await Promise.all([output(), renderPattern(one, sourceTrack()?.buffer)]);
      if (epoch !== seen || playing || !dialog.open) return;
      single?.stop();
      const source = single = context.createBufferSource();
      source.buffer = audible(buffer);
      source.connect(context.destination);
      source.start();
    } catch { /* The missing source is already explained in the slices row. */ }
  }

  // Edits
  function commit(next, message = "", select = []) {
    try { next = validatePattern(next); }
    catch { tell(next.notes?.length > noteLimit ? "Use up to " + noteLimit + " notes." : "That does not fit a six minute pattern."); update(); return false; }
    previous.push(pattern);
    if (previous.length > 64) previous.shift();
    future = [];
    apply(next, message, select);
    return true;
  }
  function apply(next, message, select = []) {
    pattern = next;
    edited = true;
    // Validation copies notes. Find the selected ones again by their values.
    const wanted = new Set(select.map(String));
    chosen = new Set(pattern.notes.filter(note => wanted.has(String(note))));
    tell(message);
    if (playing) { clearTimeout(refresh); refresh = setTimeout(play, 90); }
    update();
  }
  function travel(from, to) {
    if (!from.length) return;
    to.push(pattern);
    // Select what the step brought back, ready for another edit.
    const before = new Set(pattern.notes.map(String)), next = from.pop();
    apply(next, "", next.notes.filter(note => !before.has(String(note))));
  }
  const undo = () => travel(previous, future), redo = () => travel(future, previous);
  // Replaces the chosen notes and keeps them inside the pattern.
  function change(make, message) {
    if (!chosen.size) return;
    const notes = [], select = [];
    for (const note of pattern.notes) {
      const next = chosen.has(note) ? make(note) : note;
      notes.push(next);
      if (chosen.has(note)) select.push(next);
    }
    if (notes.every((note, i) => String(note) === String(pattern.notes[i]))) return;
    commit({ ...pattern, notes }, message, select);
  }
  function moved(notes, ticks, pitches) {
    const end = patternTicks(pattern);
    ticks = Math.max(-Math.min(...notes.map(n => n[1])), Math.min(end - Math.max(...notes.map(n => n[1] + n[2])), ticks));
    pitches = Math.max(-Math.min(...notes.map(n => n[0])), Math.min(127 - Math.max(...notes.map(n => n[0])), pitches));
    return note => [note[0] + pitches, note[1] + ticks, note[2], note[3]];
  }
  const resized = ticks => note => [note[0], note[1], Math.max(Math.min(grid(), note[2]),
    Math.min(patternTicks(pattern) - note[1], note[2] + ticks)), note[3]];
  function add(pitch, start, length = newLength) {
    const end = patternTicks(pattern);
    start = Math.max(0, Math.min(end - 1, start));
    const note = [pitch, start, Math.min(length || barTicks(pattern), end - start), newVelocity];
    if (!commit({ ...pattern, notes: [...pattern.notes, note] }, "", [note])) return;
    if (pattern.sound === "slices" && !isSlice(pattern, pitch)) tell("There is no slice on this row, so the note is silent.");
    audition(pitch);
    return note;
  }
  function remove() {
    if (!chosen.size) return;
    const count = chosen.size;
    commit({ ...pattern, notes: pattern.notes.filter(note => !chosen.has(note)) }, plural(count, "note") + " deleted.");
  }
  function resize(change) {
    const next = { ...pattern, ...change }, end = patternTicks(next);
    // Imported notes come back when an untouched import gets more bars.
    if (midi && pattern === imported && change.bars) return importPart(change.bars);
    next.notes = pattern.notes.filter(note => note[1] < end).map(note => note[1] + note[2] > end ? [note[0], note[1], end - note[1], note[3]] : note);
    const lost = pattern.notes.length - next.notes.length;
    commit(next, lost ? plural(lost, "note") + " past the end removed. Undo restores them." : "");
  }

  // MIDI files
  async function importFile(file) {
    if (desk.disabled) return;
    if (!dialog.open) open(false);
    const epoch = seen;
    try {
      if (file.size > fileLimit) throw Error("Choose a MIDI file up to 1 MB.");
      const found = parseMidi(new Uint8Array(await file.arrayBuffer()));
      if (epoch !== seen) return;
      const melodic = found.parts.filter(part => !part.drums);
      found.choices = found.parts.map((part, i) => ({ ...part, name: (i + 1) + " · " + part.name + (part.drums && !/drum/i.test(part.name) ? " (drums)" : "") }));
      if (melodic.length > 1) found.choices.unshift({ ...melodic[0], name: "All melodic parts", notes: melodic.flatMap(part => part.notes) });
      midi = found;
      parts.part.replaceChildren(...found.choices.map((part, i) => new Option(part.name + " · " + plural(part.notes.length, "note"), i)));
      parts.from.value = 1;
      // An imported part is a new track. Undo still returns to the pattern before it.
      imported = bound = undefined;
      parts["part-row"].hidden = false;
      importPart();
    } catch (error) { if (epoch === seen) tell(error.message); }
  }
  function importPart(bars) {
    const part = midi.choices[Number(parts.part.value)];
    const next = { ...pattern, bpm: imported ? pattern.bpm : midi.bpm, beats: midi.beats, unit: midi.unit, bars: 1 };
    if (!pattern.slices || pattern.sound !== "slices") next.sound = soundFor(part);
    const total = Math.max(1, Math.ceil(Math.max(...part.notes.map(note => note[1] + 1)) / barTicks(next)));
    parts.from.max = total;
    const first = Math.max(1, Math.min(total, Math.round(parts.from.valueAsNumber) || 1));
    parts.from.value = first;
    // Offer as many bars as the mix still has room for.
    const free = room(bound), each = patternSeconds(next);
    const fits = Math.floor(Math.min(free.seconds, free.bytes / 96000 - .5) / each);
    next.bars = bars ?? Math.max(1, Math.min(total - first + 1, barsFit(next), Math.max(1, fits)));
    const { notes, skipped } = importNotes(part.notes, next, first);
    next.notes = notes;
    const message = "Imported " + plural(notes.length, "note") + ", bars " + first + " to " + (first + next.bars - 1) + " of " + total + "." +
      (skipped ? " " + plural(skipped, "note") + " outside these bars." : "") +
      (midi.changes ? " Tempo and meter changes in this file are not used." : "");
    if (commit(next, message)) { imported = pattern; scrolled = false; update(); }
  }

  // Slices
  function sourceTrack() {
    const wanted = pattern.slices?.source;
    return wanted && readTracks().find(track => track !== bound && prints.get(track) === wanted);
  }
  async function identify() {
    const epoch = seen;
    await Promise.all(readTracks().filter(track => !prints.has(track)).map(async track => prints.set(track, await fingerprint(track.audio))));
    if (epoch === seen && dialog.open) update();
  }
  function listSources() {
    const rows = [], current = sourceTrack();
    readTracks().forEach((track, i) => {
      if (track === bound) return;
      const name = (i + 1) + " · " + track.name;
      rows.push(new Option(name, i));
      if (track.clips) clipsFor(track).forEach((clip, j) => rows.push(new Option(name + " · Clip " + (j + 1), i + "," + j)));
    });
    if (!current) rows.unshift(new Option(pattern.slices ? "Source not in this mix" : rows.length ? "Choose audio…" : "Add audio to the mix first", ""));
    const before = parts.source.value;
    parts.source.replaceChildren(...rows);
    const lane = String(readTracks().indexOf(current));
    parts.source.value = !current ? "" : before.split(",")[0] === lane && rows.some(o => o.value === before) ? before : lane;
  }
  async function chooseSource(value) {
    const [lane, clip] = value.split(",").map(Number), track = readTracks()[lane];
    if (!value || !track) return;
    const { offset, length } = clip === undefined ? { offset: 0, length: track.buffer.duration } : clipsFor(track)[clip];
    const epoch = seen;
    if (!prints.has(track)) prints.set(track, await fingerprint(track.audio));
    if (epoch !== seen) return;
    region = [offset, offset + length];
    cut(track, value);
  }
  function cut(track = sourceTrack(), value) {
    if (!track) return tell("Choose an audio source first.");
    const [from, to] = region ?? [pattern.slices.bounds[0], pattern.slices.bounds.at(-1)];
    const [kind, count] = parts.cut.value.split(" ");
    try {
      const bounds = (kind === "hits" ? transientSlices : equalSlices)(...(kind === "hits" ? [track.buffer] : []), from, Math.min(to, track.buffer.duration), Number(count));
      slice = 0;
      if (value) { parts.source.append(new Option("", value)); parts.source.value = value; }
      commit({ ...pattern, sound: "slices", slices: { source: prints.get(track), bounds } },
        kind === "hits" && bounds.length === 2 ? "No clear hits found. Try equal slices." :
          "Cut into " + plural(bounds.length - 1, "slice") + ". Tap the waveform to hear one, or lay them out.");
      scrolled = false;
      update();
    } catch (error) { tell(error.message); update(); }
  }
  function moveBound(index, at) {
    const bounds = pattern.slices.bounds.slice(), track = sourceTrack();
    bounds[index] = at;
    if (!track || !(at >= (bounds[index - 1] ?? -.005) + .005 && at <= (bounds[index + 1] ?? track.buffer.duration + .005) - .005)) return;
    return { ...pattern, slices: { ...pattern.slices, bounds } };
  }

  // Adding to the mix
  function room(replace) {
    const others = readTracks().filter(track => track !== replace);
    return { tracks: trackLimit - others.length, bytes: budget - others.reduce((sum, t) => sum + t.size, 0),
      seconds: secondsLimit - others.reduce((sum, t) => sum + t.seconds, 0) };
  }
  function blocked(replace) {
    if (!pattern.notes.length) return "Add notes to hear the pattern.";
    const source = sourceTrack();
    if (pattern.sound === "slices") {
      if (!source) return "Choose the audio to slice.";
      if (!pattern.notes.some(note => isSlice(pattern, note[0]))) return "No note plays a slice. Slices start at C1.";
    }
    const free = room(replace);
    if (free.tracks < 1) return "This mix has eight tracks. Remove one first.";
    if (patternSeconds(pattern) > free.seconds + 1e-6) return "The mix has " + Math.max(0, free.seconds).toFixed(0) + " s left. Use fewer bars.";
    if (encodedSize(pattern, source?.buffer) > free.bytes) return "The mix has " + (free.bytes / 1048576).toFixed(1) + " MiB left. Use fewer bars.";
  }
  function render(replace) {
    const epoch = seen;
    return run(async session => {
      stop();
      try {
        const reason = blocked(replace);
        if (reason) throw Error(reason);
        const made = pattern, buffer = await samples(() => epoch === seen);
        if (!buffer || epoch !== seen) return;
        const name = (made.sound === "slices" ? sourceTrack().name.replace(/\.\w+$/, "").slice(0, 44) + " slices" : sounds[made.sound] + " pattern") +
          " · " + Math.round(made.bpm * 10) / 10 + " BPM.wav";
        const index = replace ? readTracks().indexOf(replace) : readTracks().length;
        await importAudio([new File([encodePattern(buffer, made)], name, { type: "audio/wav" })], session, replace);
        if (epoch !== seen) return;
        bound = readTracks()[index];
        edited = pattern !== made;
        update();
        tell((replace ? "Track " + (index + 1) + " updated." : "Added as track " + (index + 1) + ".") + " Save the mix to keep it.");
      } catch (error) {
        if (epoch === seen) tell(error.message || "Could not add this pattern.");
        throw error;
      }
    }).then(() => { if (dialog.open) parts.render.focus({ preventScroll: true }); });
  }

  // Drawing
  function colors() {
    const style = getComputedStyle(dialog);
    return Object.fromEntries(["bg", "panel", "text", "accent", "warm"].map(name => [name, style.getPropertyValue("--" + name).trim()]));
  }
  function fit(canvas, width, height) {
    const ratio = Math.min(2, devicePixelRatio || 1);
    if (canvas.width !== Math.round(width * ratio)) canvas.width = Math.round(width * ratio);
    if (canvas.height !== Math.round(height * ratio)) canvas.height = Math.round(height * ratio);
    const paint = canvas.getContext("2d");
    paint.setTransform(ratio, 0, 0, ratio, 0, 0);
    paint.clearRect(0, 0, width, height);
    return paint;
  }
  const shown = () => drag?.preview ?? pattern;
  function drawRoll() {
    const { scroller, roll } = parts, width = scroller.clientWidth, height = scroller.clientHeight;
    if (!dialog.open || !width || !height) return;
    roll.style.width = width + "px";
    roll.style.height = height + "px";
    const paint = fit(roll, width, height), ink = colors(), now = shown();
    const left = scroller.scrollLeft, top = scroller.scrollTop, tall = row(), wide = scale();
    const x = tick => gutter + tick * wide - left, y = pitch => ruler + (127 - pitch) * tall - top;
    const block = (color, alpha, ...box) => { paint.globalAlpha = alpha; paint.fillStyle = color; paint.fillRect(...box); };
    const end = patternTicks(now), bar = barTicks(now), beat = ppq * 4 / now.unit;
    block(ink.bg, 1, 0, 0, width, height);
    const high = Math.min(127, 127 - Math.floor(top / tall)), low = Math.max(0, high - Math.ceil(height / tall));
    for (let pitch = high; pitch >= low; pitch--) {
      const black = [1, 3, 6, 8, 10].includes(pitch % 12);
      const quiet = now.sound === "slices" && !isSlice(now, pitch);
      if (now.sound === "slices" || now.sound === "drums" ? !quiet && pitch % 2 : !black) block(ink.text, .05, gutter, y(pitch), width, tall - 1);
      if (quiet) block(ink.bg, .5, gutter, y(pitch), width, tall);
      if (pitch % 12 === 0) block(ink.text, .16, gutter, y(pitch) + tall - 1, width, 1);
    }
    const step = grid();
    for (let tick = Math.floor(Math.max(0, left / wide) / step) * step; tick <= end && x(tick) < width; tick += step)
      if (step * wide >= 6 && tick % beat) block(ink.text, .07, x(tick), ruler, 1, height);
    for (let tick = 0; tick <= end; tick += beat) if (x(tick) >= gutter && x(tick) < width) block(ink.text, tick % bar ? .16 : .4, x(tick), ruler, 1, height);
    if (x(end) < width) block(ink.panel, .8, x(end) + 1, ruler, width, height);
    paint.font = "600 11px Manrope, system-ui";
    paint.textBaseline = "middle";
    for (const note of now.notes) {
      const from = Math.max(gutter - 6, x(note[1])), size = Math.min(width + 6, x(note[1] + note[2])) - from - 1;
      if (size <= 0 || y(note[0]) > height || y(note[0]) + tall < ruler) continue;
      const on = chosen.has(note) || drag?.picked?.has(note), silent = now.sound === "slices" && !isSlice(now, note[0]);
      paint.globalAlpha = silent ? .3 : .45 + .55 * note[3] / 127;
      paint.fillStyle = on ? ink.warm : ink.accent;
      paint.beginPath();
      paint.roundRect(from, y(note[0]) + 1, Math.max(3, size), tall - 3, 3);
      paint.fill();
      if (on) { paint.globalAlpha = 1; paint.strokeStyle = ink.text; paint.lineWidth = 1.5; paint.stroke(); }
      if (size > 12) block(ink.bg, .45, from + size - 4, y(note[0]) + 4, 2, tall - 9);
    }
    if (document.activeElement === roll) {
      paint.globalAlpha = 1;
      paint.strokeStyle = ink.text;
      paint.lineWidth = 2;
      paint.strokeRect(x(cursor.tick), y(cursor.pitch), Math.max(4, step * wide), tall - 1);
    }
    if (playing) {
      const at = x(elapsed() / patternSeconds(now) * end);
      if (at >= gutter) block(ink.text, 1, at, ruler, 2, height);
    }
    block(ink.panel, 1, 0, 0, gutter, height);
    for (let pitch = high; pitch >= low; pitch--) {
      const melodic = now.sound !== "slices" && now.sound !== "drums", black = [1, 3, 6, 8, 10].includes(pitch % 12);
      if (melodic) block(ink.text, black ? .06 : .8, 0, y(pitch), gutter - 2, tall - 1);
      paint.globalAlpha = now.sound === "slices" && !isSlice(now, pitch) ? .35 : 1;
      paint.fillStyle = melodic && !black ? ink.bg : ink.text;
      if (!melodic || pitch % 12 === 0 || coarse.matches) paint.fillText(rowName(now, pitch), 5, y(pitch) + tall / 2, gutter - 8);
    }
    block(ink.panel, 1, 0, 0, width, ruler);
    paint.fillStyle = ink.text;
    const every = Math.max(1, Math.ceil(34 / (bar * wide)));
    for (let i = 0; i < now.bars; i += every) if (x(i * bar) >= gutter - 1 && x(i * bar) < width) {
      paint.globalAlpha = .8;
      paint.fillText(i + 1, x(i * bar) + 4, ruler / 2);
    }
    paint.globalAlpha = 1;
  }
  const outlines = new WeakMap();
  function drawWave() {
    const canvas = parts.wave, track = sourceTrack(), width = canvas.clientWidth, height = canvas.clientHeight;
    if (!width || parts.slices.hidden) return;
    const paint = fit(canvas, width, height), ink = colors();
    if (!track) return;
    const { bounds } = shown().slices, { buffer } = track;
    const from = pattern.slices.bounds[0], to = pattern.slices.bounds.at(-1);
    const key = [from, to, width].join();
    // Dragging a marker redraws often. Read the samples only when the view changes.
    let outline = outlines.get(buffer);
    if (outline?.key !== key) {
      const peaks = new Float32Array(Math.ceil(width / 2)), data = buffer.getChannelData(0);
      const size = (to - from) * buffer.sampleRate / peaks.length;
      peaks.forEach((_, i) => {
        const first = Math.floor(from * buffer.sampleRate + i * size), last = Math.min(data.length, Math.ceil(first + size));
        const skip = Math.max(1, Math.floor((last - first) / 400));
        for (let j = first; j < last; j += skip) peaks[i] = Math.max(peaks[i], Math.abs(data[j]));
      });
      outlines.set(buffer, outline = { key, peaks });
    }
    const x = at => (at - from) / (to - from) * width;
    paint.fillStyle = ink.warm;
    paint.globalAlpha = .25;
    paint.fillRect(x(bounds[slice]), 0, x(bounds[slice + 1]) - x(bounds[slice]), height);
    paint.globalAlpha = .9;
    outline.peaks.forEach((peak, i) => paint.fillRect(i * 2, height / 2 - peak * height * .46, 1.5, Math.max(1, peak * height * .92)));
    paint.fillStyle = ink.text;
    bounds.slice(1, -1).forEach(at => { paint.fillRect(x(at) - 1, 0, 2, height); paint.fillRect(x(at) - 4, 0, 8, 6); });
    paint.globalAlpha = 1;
  }
  function describe() {
    const under = noteAt(cursor.pitch, cursor.tick);
    parts.cell.textContent = rowName(pattern, cursor.pitch) + ", bar " + (Math.floor(cursor.tick / barTicks(pattern)) + 1) + ", beat " +
      +((cursor.tick % barTicks(pattern)) / (ppq * 4 / pattern.unit) + 1).toFixed(2) + (under ? ", note, velocity " + under[3] : ", empty");
  }
  const noteAt = (pitch, tick) => pattern.notes.findLast(note => note[0] === pitch && note[1] <= tick && tick < note[1] + note[2]);

  function listPatterns() {
    const tracks = readTracks();
    const rows = [new Option("New pattern", "new"), ...tracks.flatMap((track, i) =>
      patternIn(track) ? [new Option("Track " + (i + 1) + " · " + track.name.replace(/\.wav$/i, ""), i)] : [])];
    if (!bound && (edited || pattern.notes.length)) rows.unshift(new Option("Pattern not in the mix yet", "draft"));
    parts.pattern.replaceChildren(...rows);
    parts.pattern.value = bound ? tracks.indexOf(bound) : rows[0].value;
  }
  function update() {
    if (bound && !readTracks().includes(bound)) bound = undefined;
    if (!dialog.open) return;
    listPatterns();
    listSources();
    const slicing = pattern.sound === "slices" || parts.sound.dataset.wanted === "slices", source = sourceTrack();
    parts.slices.hidden = !slicing;
    parts.wave.hidden = !source;
    parts.sound.value = slicing ? "slices" : pattern.sound;
    for (const field of ["bpm", "bars"]) if (document.activeElement !== parts[field] || Number(parts[field].value) !== pattern[field]) parts[field].value = pattern[field];
    parts.bars.max = barsFit(pattern);
    const meter = pattern.beats + "/" + pattern.unit;
    if (![...parts.meter.options].some(option => option.value === meter)) parts.meter.add(new Option(meter, meter));
    parts.meter.value = meter;
    const count = pattern.slices ? pattern.slices.bounds.length - 1 : 0;
    slice = Math.max(0, Math.min(slice, count - 1));
    parts.slice.replaceChildren(...Array.from({ length: count }, (_, i) => new Option(i + 1 + " · " + pitchName(firstPad + i), i)));
    parts.slice.value = slice;
    parts["slice-start"].value = count ? +pattern.slices.bounds[slice].toFixed(3) : "";
    for (const id of ["slice", "slice-start", "fit", "lay"]) parts[id].disabled = !source;
    parts.cut.disabled = !source;
    const [only] = chosen;
    if (chosen.size === 1) { newLength = only[2]; newVelocity = only[3]; }
    const length = newLength === barTicks(pattern) ? 0 : newLength;
    parts.length.value = lengths.some(([, ticks]) => ticks === length) ? length : "other";
    parts.velocity.value = newVelocity;
    parts["velocity-value"].textContent = newVelocity;
    parts.delete.disabled = !chosen.size;
    parts.all.disabled = !pattern.notes.length;
    parts.undo.disabled = !previous.length;
    parts.redo.disabled = !future.length;
    parts.out.disabled = perQuarter <= 24;
    parts.in.disabled = perQuarter >= 384;
    const reason = blocked(bound);
    parts.play.disabled = !pattern.notes.length || (pattern.sound === "slices" && !source);
    parts.render.disabled = !!reason || (!!bound && !edited);
    parts.render.textContent = bound ? "Update track" : "Add as track";
    parts.another.hidden = !bound;
    parts.another.disabled = !!blocked();
    const silent = pattern.sound === "slices" ? pattern.notes.filter(note => !isSlice(pattern, note[0])).length : 0;
    const size = pattern.sound === "slices" && !source ? "" : " · " + (encodedSize(pattern, source?.buffer) / 1048576).toFixed(1) + " MiB";
    parts.info.textContent = plural(pattern.notes.length, "note") + " · " + plural(pattern.bars, "bar") + " · " + patternSeconds(pattern).toFixed(1) + " s" + size +
      (silent ? " · " + silent + " outside the slices, silent" : "") + (reason ? " · " + reason : "");
    parts.content.style.width = gutter + patternTicks(pattern) * scale() + 24 + "px";
    parts.content.style.height = ruler + 128 * row() + "px";
    if (!scrolled) showNotes();
    drawWave();
    drawRoll();
  }
  function showNotes() {
    const { scroller } = parts;
    if (!scroller.clientHeight) return;
    const playable = pattern.notes.map(note => note[0]);
    const middle = pattern.sound === "slices" ? firstPad + 5 : playable.length ? (Math.min(...playable) + Math.max(...playable)) / 2 :
      { bass: 40, drums: 42 }[pattern.sound] ?? 63;
    scroller.scrollTop = (127 - middle) * row() - scroller.clientHeight / 2 + ruler;
    scroller.scrollLeft = 0;
    cursor = { pitch: Math.round(middle), tick: 0 };
    scrolled = true;
  }

  function load(track) {
    const kept = track && patternIn(track);
    const step = parts.grid.value;
    clear();
    parts.grid.value = step;
    if (kept) { pattern = kept; bound = track; }
    delete parts.sound.dataset.wanted;
    update();
  }
  function open(follow = true) {
    if (desk.disabled || desk.hidden) return;
    pause();
    if (!dialog.open) dialog.showModal();
    // Start with the selected track's own pattern unless another one is in progress.
    const track = readTracks()[selection()?.lane];
    if (follow && !edited && track && track !== bound && patternIn(track)) load(track);
    update();
    identify().catch(() => tell("Could not check the audio sources. Close and reopen the editor."));
  }

  // Controls
  const on = (id, event, handler) => { parts[id]["on" + event] = handler; };
  button.onclick = () => open();
  on("close", "click", () => dialog.close());
  on("import", "click", () => parts.file.click());
  on("file", "change", () => {
    const [file] = parts.file.files;
    parts.file.value = "";
    if (file) importFile(file);
  });
  on("part", "change", () => importPart());
  on("from", "change", () => importPart());
  on("pattern", "change", () => {
    const { value } = parts.pattern;
    if (value === "draft" || (edited && !confirm("Discard the pattern edits that are not in the mix?"))) return listPatterns();
    stop();
    load(readTracks()[Number(value)]);
  });
  on("play", "click", () => playing ? stop() : play());
  on("sound", "change", () => {
    const { value } = parts.sound;
    delete parts.sound.dataset.wanted;
    scrolled = false;
    if (value !== "slices") return commit({ ...pattern, sound: value });
    if (pattern.slices) return commit({ ...pattern, sound: "slices" });
    // The clip selected in the arrangement is the likely source.
    parts.sound.dataset.wanted = "slices";
    update();
    const { lane, index } = selection() ?? {}, tracks = readTracks();
    if (tracks[lane] && tracks[lane] !== bound) chooseSource(tracks[lane].clips ? lane + "," + index : String(lane)).catch(() => tell("Could not read this audio."));
    else tell(tracks.some(track => track !== bound) ? "Choose the audio to slice." : "Add audio to the mix first, then slice it here.");
  });
  const number = (id, make) => on(id, "change", () => {
    const field = parts[id];
    if (!field.value || !field.checkValidity()) { tell("Use " + field.min + " to " + field.max + "."); return update(); }
    make(field.valueAsNumber);
  });
  number("bpm", bpm => commit({ ...pattern, bpm: Math.round(bpm * 1000) / 1000 }));
  number("bars", bars => resize({ bars }));
  on("meter", "change", () => {
    const [beats, unit] = parts.meter.value.split("/").map(Number);
    resize({ beats, unit });
  });
  on("source", "change", () => chooseSource(parts.source.value).catch(() => tell("Could not read this audio.")));
  on("cut", "change", () => cut());
  on("slice", "change", () => { slice = Number(parts.slice.value); update(); audition(firstPad + slice); });
  number("slice-start", at => {
    const next = moveBound(slice, at);
    if (next) commit(next, "Slice " + (slice + 1) + " moved.");
    else { tell("Keep the slice start between its neighbours."); update(); }
  });
  on("fit", "click", () => {
    const next = fitTempo(pattern);
    if (!next) return tell("This source is too long or short to fit whole bars.");
    commit({ ...pattern, bpm: next.bpm }, next.bpm + " BPM makes the source " + plural(next.bars, "bar") + " long. Lay out the slices to hear it.");
  });
  on("lay", "click", () => {
    const next = layOut(pattern), missing = pattern.slices.bounds.length - 1 - next.notes.length;
    commit(next, missing ? "Six minutes hold " + plural(next.notes.length, "slice") + "." : "Slices laid out in their original order.");
  });
  on("grid", "change", () => { newLength = grid(); if (chosen.size === 1) chosen.clear(); update(); });
  on("length", "change", () => {
    newLength = Number(parts.length.value) || barTicks(pattern);
    change(note => [note[0], note[1], Math.min(newLength, patternTicks(pattern) - note[1]), note[3]]);
    update();
  });
  on("velocity", "input", () => { newVelocity = Number(parts.velocity.value); parts["velocity-value"].textContent = newVelocity; });
  on("velocity", "change", () => change(note => [note[0], note[1], note[2], newVelocity]));
  const selectAll = () => { chosen = new Set(pattern.notes); update(); tell(plural(chosen.size, "note") + " selected."); };
  on("all", "click", selectAll);
  on("delete", "click", () => { remove(); parts.roll.focus({ preventScroll: true }); });
  on("undo", "click", undo);
  on("redo", "click", redo);
  function zoom(factor) {
    const middle = (parts.scroller.scrollLeft + (parts.scroller.clientWidth - gutter) / 2) / perQuarter;
    perQuarter = Math.max(24, Math.min(384, perQuarter * factor));
    update();
    parts.scroller.scrollLeft = middle * perQuarter - (parts.scroller.clientWidth - gutter) / 2;
  }
  on("in", "click", () => zoom(2));
  on("out", "click", () => zoom(.5));
  on("render", "click", () => render(bound));
  on("another", "click", () => render());
  on("scroller", "scroll", () => { if (!playing) requestAnimationFrame(drawRoll); });

  // Pointer edits. On touch screens an empty area scrolls and a tap adds a note.
  function place(event) {
    const box = parts.roll.getBoundingClientRect(), x = event.clientX - box.left, y = event.clientY - box.top;
    const at = { x, y, tick: (x - gutter + parts.scroller.scrollLeft) / scale(),
      pitch: 127 - Math.floor((y - ruler + parts.scroller.scrollTop) / row()) };
    if (y < ruler || at.pitch < 0 || at.pitch > 127) return { x, y };
    if (x < gutter) return { ...at, key: true };
    at.note = noteAt(at.pitch, at.tick);
    if (at.note) {
      const right = (at.note[1] + at.note[2] - at.tick) * scale();
      at.edge = right < Math.min(coarse.matches ? 14 : 7, at.note[2] * scale() / 3);
    }
    return at;
  }
  // Claim a touch only when it starts on a note or key. Everything else stays a scroll.
  parts.roll.addEventListener("touchstart", event => {
    if (event.touches.length > 1 || desk.disabled) return;
    const at = place(event.touches[0]);
    if ((at.note || at.key) && event.cancelable) event.preventDefault();
  }, { passive: false });
  on("roll", "pointerdown", event => {
    if (!event.isPrimary || event.button || desk.disabled) return;
    const at = place(event);
    if (at.pitch === undefined) return;
    parts.roll.focus({ preventScroll: true });
    if (at.key) return audition(at.pitch);
    const free = event.shiftKey || event.ctrlKey || event.metaKey;
    cursor = { pitch: at.pitch, tick: Math.min(patternTicks(pattern) - 1, Math.floor(at.tick / grid()) * grid()) };
    if (at.note) {
      if (free && chosen.has(at.note)) { chosen.delete(at.note); return update(); }
      if (!free && !chosen.has(at.note)) chosen.clear();
      chosen.add(at.note);
      audition(at.note[0], at.note[3]);
      update();
      drag = { id: event.pointerId, x: at.x, y: at.y, edge: at.edge };
    } else {
      if (at.tick >= patternTicks(pattern)) return;
      if (event.pointerType === "touch") { drag = { id: event.pointerId, x: at.x, y: at.y, tap: true }; return; }
      if (free) return;
      if (!add(cursor.pitch, cursor.tick)) return;
      drag = { id: event.pointerId, x: at.x, y: at.y, edge: true };
    }
    drag.notes = [...chosen];
    parts.roll.setPointerCapture(event.pointerId);
  });
  on("roll", "pointermove", event => {
    const at = place(event);
    if (drag?.id !== event.pointerId) {
      if (event.pointerType === "mouse") parts.roll.style.cursor = at.note ? at.edge ? "ew-resize" : "grab" : at.key ? "pointer" : "crosshair";
      return;
    }
    if (drag.tap) { if (Math.hypot(at.x - drag.x, at.y - drag.y) > 9) drag = undefined; return; }
    if (Math.hypot(at.x - drag.x, at.y - drag.y) < 4 && !drag.preview) return;
    const ticks = Math.round((at.x - drag.x) / scale() / grid()) * grid();
    const make = drag.edge ? resized(ticks) : moved(drag.notes, ticks, -Math.round((at.y - drag.y) / row()));
    drag.picked = new Set();
    drag.preview = { ...pattern, notes: pattern.notes.map(note => {
      if (!chosen.has(note)) return note;
      const next = make(note);
      drag.picked.add(next);
      return next;
    }) };
    drawRoll();
  });
  on("roll", "pointerup", event => {
    if (drag?.id !== event.pointerId) return;
    const { tap, preview, picked } = drag;
    drag = undefined;
    if (tap) return void add(cursor.pitch, cursor.tick);
    if (!preview || preview.notes.every((note, i) => String(note) === String(pattern.notes[i]))) return drawRoll();
    commit(preview, "", [...picked]);
  });
  const cancel = event => { if (drag?.id === event.pointerId) { drag = undefined; drawRoll(); drawWave(); } };
  for (const id of ["roll", "wave"]) { on(id, "pointercancel", cancel); on(id, "lostpointercapture", cancel); }

  on("wave", "pointerdown", event => {
    const track = sourceTrack();
    if (!event.isPrimary || event.button || !track || desk.disabled) return;
    const { bounds } = pattern.slices, width = parts.wave.clientWidth;
    const at = bounds[0] + event.offsetX / width * (bounds.at(-1) - bounds[0]);
    const reach = (coarse.matches ? 14 : 6) / width * (bounds.at(-1) - bounds[0]);
    let marker = 0;
    for (let i = 1; i < bounds.length - 1; i++) if (Math.abs(bounds[i] - at) < Math.min(reach, marker ? Math.abs(bounds[marker] - at) : reach)) marker = i;
    slice = marker || Math.max(0, bounds.findIndex(bound => bound > at) - 1);
    update();
    drag = { id: event.pointerId, marker, x: event.offsetX };
    parts.wave.setPointerCapture(event.pointerId);
    audition(firstPad + slice);
  });
  on("wave", "pointermove", event => {
    if (drag?.id !== event.pointerId || !drag.marker || Math.abs(event.offsetX - drag.x) < 3 && !drag.preview) return;
    const { bounds } = pattern.slices;
    drag.preview = moveBound(drag.marker, bounds[0] + event.offsetX / parts.wave.clientWidth * (bounds.at(-1) - bounds[0])) ?? drag.preview;
    drawWave();
  });
  on("wave", "pointerup", event => {
    if (drag?.id !== event.pointerId) return;
    const { preview, marker } = drag;
    drag = undefined;
    if (preview) { commit(preview, "Slice " + (marker + 1) + " moved."); audition(firstPad + marker); }
  });

  on("roll", "focus", () => drawRoll());
  on("roll", "blur", () => drawRoll());
  function reveal() {
    const { scroller } = parts, x = cursor.tick * scale(), y = (127 - cursor.pitch) * row();
    if (x < scroller.scrollLeft) scroller.scrollLeft = x;
    const right = x + grid() * scale() + gutter - scroller.clientWidth;
    if (right > scroller.scrollLeft) scroller.scrollLeft = right;
    if (y < scroller.scrollTop) scroller.scrollTop = y;
    const bottom = y + row() + ruler - scroller.clientHeight;
    if (bottom > scroller.scrollTop) scroller.scrollTop = bottom;
  }
  on("roll", "keydown", event => {
    if (desk.disabled || drag) return;
    const key = event.key.toLowerCase(), command = event.ctrlKey || event.metaKey;
    const arrow = { arrowleft: [-1, 0], arrowright: [1, 0], arrowup: [0, 1], arrowdown: [0, -1] }[key];
    if (command) {
      if (key === "a") selectAll();
      else return;
    } else if (arrow) {
      const [ticks, pitches] = [arrow[0] * grid(), arrow[1]];
      if (event.altKey || event.shiftKey) {
        if (!chosen.size) return tell("Select a note first.");
        const notes = [...chosen];
        change(event.altKey ? moved(notes, ticks, pitches) : resized(ticks));
        if (event.altKey && chosen.size === 1) { const [note] = chosen; cursor = { pitch: note[0], tick: note[1] }; }
      } else {
        cursor = { pitch: Math.max(0, Math.min(127, cursor.pitch + pitches)),
          tick: Math.max(0, Math.min(patternTicks(pattern) - 1, Math.floor(cursor.tick / grid()) * grid() + ticks)) };
        const under = noteAt(cursor.pitch, cursor.tick);
        chosen = new Set(under ? [under] : []);
        if (pitches) audition(cursor.pitch);
      }
      update();
      reveal();
      describe();
    } else if (key === "enter") {
      if (!event.repeat && !noteAt(cursor.pitch, cursor.tick)) { add(cursor.pitch, cursor.tick); describe(); }
    } else if (key === "delete" || key === "backspace") { remove(); describe(); }
    else if (key === " ") { if (!event.repeat) parts.play.click(); }
    else return;
    event.preventDefault();
  });
  // Studio shortcuts belong to the page behind this dialog.
  dialog.addEventListener("keydown", event => {
    event.stopPropagation();
    const command = event.ctrlKey || event.metaKey, typing = event.target.matches("input:not([type=range])");
    if (!command || typing || desk.disabled || !["z", "y"].includes(event.key.toLowerCase())) return;
    event.preventDefault();
    (event.key.toLowerCase() === "y" || event.shiftKey ? redo : undo)();
  });
  for (const type of ["dragover", "drop"]) dialog.addEventListener(type, event => {
    if (!event.dataTransfer?.types.includes("Files")) return;
    event.preventDefault();
    event.stopPropagation();
    if (type === "dragover") { event.dataTransfer.dropEffect = "copy"; return; }
    const file = [...event.dataTransfer.files].find(({ name }) => /\.midi?$/i.test(name));
    if (file) importFile(file); else tell("Drop a .mid file here. Close this editor to add audio.");
  });
  dialog.onclose = () => { stop(); single?.stop(); drag = undefined; button.focus({ preventScroll: true }); };
  document.addEventListener("visibilitychange", () => { if (document.hidden) stop(); });
  new MutationObserver(() => { if (desk.hidden) stop(); }).observe(desk, { attributes: true, attributeFilter: ["hidden"] });
  new ResizeObserver(() => { drawRoll(); drawWave(); }).observe(parts.scroller);
  coarse.onchange = () => { scrolled = false; update(); };

  // Call on sign-out and when another mix opens. Nothing of the last pattern stays behind.
  function reset() {
    if (dialog.open) dialog.close();
    stop();
    clear();
    delete parts.sound.dataset.wanted;
    parts.pattern.replaceChildren();
    parts.source.replaceChildren();
    parts.info.textContent = "";
    for (const id of ["roll", "wave"]) parts[id].width = parts[id].height = 0;
    if (context && context.state !== "closed") context.close();
    context = undefined;
  }
  clear();
  return { open, importFile, reset, pending: () => edited && pattern.notes.length > 0 };
}
