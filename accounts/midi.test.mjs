// SPDX-License-Identifier: GPL-3.0-or-later
import test from "node:test";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { validate } from "./mobile.mjs";
import { inspectAudio } from "../site/mobile/wav.mjs";
import { blank, parseMidi, soundFor, importNotes, validatePattern, patternSeconds, patternTicks, equalSlices, transientSlices,
  fitTempo, layOut, renderPattern, encodePattern, encodedSize, patternOf, fingerprint, noteLimit } from "../site/mobile/midi.mjs";
import { assertSameAudioString, assertSameSamples } from "./audio-assert.mjs";

const text = s => [...Buffer.from(s, "latin1")];
const u32 = n => [n >>> 24, n >> 16 & 255, n >> 8 & 255, n & 255];
const track = (...events) => [...text("MTrk"), ...u32(events.flat().length), ...events.flat()];
const file = (format, division, ...tracks) => new Uint8Array([...text("MThd"), ...u32(6), 0, format, 0, tracks.length,
  division >> 8, division & 255, ...tracks.flat()]);
const over = [0, 0xff, 0x2f, 0];
const song = file(1, 480,
  track([0, 0xff, 0x51, 3, 0x09, 0x27, 0xc0], [0, 0xff, 0x58, 4, 3, 2, 24, 8], over),
  track([0, 0xff, 0x03, 4, ...text("Bass")], [0, 0xc0, 33], [0, 0x90, 40, 100],
    // Running status, and a note on with velocity 0 as a note off.
    [0x83, 0x60, 40, 0], [0, 43, 80], [0x81, 0x70, 43, 0], over),
  track([0, 0xf0, 2, 1, 0xf7], [0, 0x99, 36, 127], [0x60, 0x89, 36, 0], over));
const pcm = (samples, sampleRate = 48000) => ({ sampleRate, length: samples.length, duration: samples.length / sampleRate,
  numberOfChannels: 1, getChannelData: () => samples });
const peak = samples => samples.reduce((most, n) => Math.max(most, Math.abs(n)), 0);

test("MIDI files keep tempo, meter, parts, running status and note lengths", () => {
  const found = parseMidi(song);
  assert.equal(found.bpm, 100);
  assert.deepEqual([found.beats, found.unit, found.changes], [3, 4, false]);
  assert.deepEqual(found.parts.map(p => [p.name, p.drums, soundFor(p), p.notes]), [
    ["Bass", false, "bass", [[40, 0, 96, 100], [43, 96, 48, 80]]],
    ["Drums", true, "drums", [[36, 0, 19, 127]]]]);
  // An unknown chunk is skipped. A held note ends with its track.
  const held = file(0, 96, [...text("XFIH"), ...u32(3), 1, 2, 3], track([0, 0x91, 60, 64], [48, 0xb1, 7, 100], over));
  assert.deepEqual(parseMidi(held).parts[0].notes, [[60, 0, 48, 64]]);
});

test("damaged and unsupported MIDI files are refused", () => {
  for (const bytes of [new Uint8Array(), new Uint8Array(20), new Uint8Array(1024 * 1024 + 1), file(2, 96, track(over)),
    file(0, 0xe728, track(over)), file(0, 0, track(over)), file(0, 96, track(over)),
    // Data without a status, an overlong delta, a system realtime byte and an oversized event.
    ...[[0, 60, 64], [255, 255, 255, 255, 0], [0, 0xf8], [0, 0xff, 1, 0x7f]].map(event => file(0, 96, track(event)))])
    assert.throws(() => parseMidi(bytes), /MIDI/);
  for (let end = 0; end < song.length; end++) {
    try { parseMidi(song.subarray(0, end)); } catch (error) { assert.match(error.message, /MIDI/); }
  }
  // Random damage never escapes as another error or hangs.
  let seed = 7;
  for (let i = 0; i < 3000; i++) {
    const bytes = song.slice();
    for (let j = 0; j < 3; j++) bytes[(seed = seed * 48271 % 2147483647) % bytes.length] = seed >> 8;
    try { parseMidi(bytes); } catch (error) { assert.match(error.message, /MIDI/); }
  }
});

test("an imported window starts at its first bar and reports what it leaves out", () => {
  const pattern = { ...blank(), bars: 1 };
  assert.deepEqual(importNotes([[60, 0, 96, 90], [62, 384, 700, 90], [64, 800, 10, 90]], pattern, 2),
    { notes: [[62, 0, 384, 90]], skipped: 2 });
});

test("saved patterns are bounded and normalized", () => {
  const good = { ...blank(), notes: [[60, 0, 24, 100]] };
  assert.deepEqual(validatePattern({ ...good, extra: 1 }), good);
  const slices = { source: "0123456789abcdef", bounds: [0, .5, 1] };
  assert.deepEqual(validatePattern({ ...good, sound: "slices", slices }).slices, slices);
  for (const bad of [{ bpm: NaN }, { bpm: 19 }, { bars: 65 }, { bars: 64, bpm: 20 }, { unit: 3 }, { beats: 0 }, { sound: "constructor" },
    { sound: "slices" }, { notes: {} }, { notes: [null] }, { notes: [[128, 0, 1, 1]] }, { notes: [[60, 768, 1, 1]] },
    { notes: [[60, 0, 769, 1]] }, { notes: [[60, 0, 1, 0]] }, { notes: [[60, .5, 1, 1]] },
    { notes: Array(noteLimit + 1).fill([60, 0, 1, 1]) }, { slices: null }, { slices: { ...slices, source: "<img>" } },
    { slices: { ...slices, bounds: [1, 0] } }, { slices: { ...slices, bounds: [0, 400] } }, { slices: { ...slices, bounds: Array.from({ length: 34 }, (_, i) => i) } }])
    assert.throws(() => validatePattern({ ...good, ...bad }), undefined, JSON.stringify(bad).slice(0, 80));
});

test("every sound renders the exact pattern length, repeatably and without clipping", async () => {
  for (const sound of ["keys", "bass", "lead", "pad", "drums"]) {
    const pattern = { ...blank(), bpm: 97, bars: 1, sound, notes: [36, 38, 42, 45, 49].flatMap(p => [[p, 0, 48, 127], [p, 192, 192, 127]]) };
    const once = await renderPattern(pattern), again = await renderPattern(pattern);
    assert.equal(once.length, Math.round(patternSeconds(pattern) * 48000));
    const samples = once.getChannelData(0);
    assert.ok(samples.every(Number.isFinite), sound);
    assert.ok(peak(samples) > .1 && peak(samples) <= .981, sound + " " + peak(samples));
    assertSameSamples(samples, again.getChannelData(0), sound);
    // The second hit starts on its beat, slowly for a pad. The loop closes on silence.
    assert.ok(peak(samples.subarray(samples.length / 2, samples.length / 2 + (sound === "pad" ? 12000 : 2400))) > .1, sound);
    assert.equal(Math.abs(samples.at(-1)), 0);
  }
  const a4 = (await renderPattern({ ...blank(), notes: [[69, 0, 384, 100]] })).getChannelData(0);
  let crossings = 0;
  for (let i = 9600; i < 57600; i++) crossings += a4[i - 1] < 0 && a4[i] >= 0;
  assert.ok(Math.abs(crossings - 440) < 3, String(crossings));
  assert.equal(await renderPattern({ ...blank(), notes: Array(400).fill([30, 0, 768, 9]) }, undefined, () => false), undefined);
});

test("slices laid out at the fitted tempo play the source unchanged", async () => {
  // Two seconds, with a level that makes any gap or doubled sample visible.
  const source = pcm(Float32Array.from({ length: 96000 }, (_, i) => .5 * Math.sin(i / 40)));
  const slices = { source: "0123456789abcdef", bounds: equalSlices(0, 2, 16) };
  let pattern = { ...blank(90), sound: "slices", slices };
  const { bpm, bars } = fitTempo(pattern);
  assert.deepEqual([bpm, bars], [120, 1]);
  pattern = layOut({ ...pattern, bpm });
  assert.deepEqual([pattern.bars, pattern.notes.length, pattern.notes[1]], [1, 16, [37, 24, 24, 100]]);
  pattern.notes = pattern.notes.map(note => [...note.slice(0, 3), 127]);
  const made = (await renderPattern(pattern, source)).getChannelData(0), wanted = source.getChannelData();
  let worst = 0;
  for (let i = 96; i < 95900; i++) worst = Math.max(worst, Math.abs(made[i] - wanted[i]));
  assert.ok(worst < 1e-6, String(worst));
  // Reordering moves exactly that audio. A note outside the slices stays silent.
  const moved = (await renderPattern({ ...pattern, notes: [[39, 0, 24, 127], [80, 96, 24, 127]] }, source)).getChannelData(0);
  assert.ok(Math.abs(moved[2000] - wanted[20000]) < 1e-6);
  assert.equal(peak(moved.subarray(7000)), 0);
  await assert.rejects(renderPattern(pattern), /not in this mix/);
  assert.throws(() => equalSlices(0, .01, 32), /too short/);
});

test("hits are cut just before each attack", () => {
  const samples = new Float32Array(96000);
  for (const at of [12000, 36000, 60000]) for (let i = 0; i < 9000; i++) samples[at + i] = .8 * Math.sin(i / 3) * Math.exp(-i / 1500);
  const cuts = transientSlices(pcm(samples), 0, 2, 8);
  assert.equal(cuts.length, 5);
  [.25, .75, 1.25].forEach((at, i) => assert.ok(cuts[i + 1] <= at && at - cuts[i + 1] < .012, String(cuts[i + 1])));
  assert.deepEqual(transientSlices(pcm(new Float32Array(48000)), 0, 1, 8), [0, 1]);
});

test("a stem carries its pattern through cloud validation and stays ordinary audio", async () => {
  // An odd and an even JSON length cover the RIFF padding byte.
  for (const velocity of [9, 90]) {
    const pattern = { ...blank(), bars: 1, notes: [[60, 0, 24, velocity]] }, buffer = await renderPattern(pattern);
    const bytes = encodePattern(buffer, pattern), info = inspectAudio(bytes);
    assert.deepEqual([info.channels, info.rate, info.frames], [1, 48000, buffer.length]);
    assert.ok(encodedSize(pattern) >= bytes.length && encodedSize(pattern) < bytes.length + 40);
    const audio = Buffer.from(bytes).toString("base64");
    const saved = validate({ name: "Mix", tracks: [{ name: "Keys.wav", gain: 1, mute: false, solo: false, audio }] });
    assertSameAudioString(saved.tracks[0].audio, audio, "validated stem audio");
    assert.deepEqual(patternOf(saved.tracks[0].audio), pattern);
    const head = Buffer.from(bytes);
    head.write("9", head.indexOf('"beats":4') + 8);
    assert.equal(patternOf(head.toString("base64")).beats, 9);
    head.write("x", 46);
    assert.equal(patternOf(head.toString("base64")), undefined);
  }
  for (const audio of ["", "@@@", "UklGRg==", Buffer.from("RIFF".padEnd(36) + "p1md\xff\xff\xff\xff", "latin1").toString("base64")])
    assert.equal(patternOf(audio), undefined);
  const mark = await fingerprint("audio");
  assert.match(mark, /^[0-9a-f]{16}$/);
  assert.notEqual(mark, await fingerprint("audio2"));
});

test("every instrument and sliced pattern survives cloud save, reopen and the desktop WAV handoff",
  { skip: !process.env.MONGOD }, async t => {
    const { isolatedMongo } = await import("./mongo-fixture.mjs");
    const { accountServer } = await import("./server.mjs");
    const { desktopStorage } = await import("./desktop.mjs");
    const { sounds } = await import("../site/mobile/midi.mjs");
    const { encode } = await import("../site/mobile/wav.mjs");
    const { once } = await import("node:events");
    const { db } = await isolatedMongo(t);
    const owner = "midi-test", origin = "https://mobile.pressureone.app";
    const session = async ({token}) => token === owner ? {owner,expires:Date.now()+60000} : {};
    const server = accountServer(session, db.collection("mobileProjects"), origin, undefined, await desktopStorage(db));
    server.listen(0,"127.0.0.1");
    await once(server,"listening");
    t.after(() => server.close());
    const base = "http://127.0.0.1:" + server.address().port + "/v1/";
    const mobile = async body => {
      const response = await fetch(base + (body.action === "save" ? "mobile/save" : "mobile"), {
        method:"POST", headers:{origin,"cf-connecting-ip":"192.0.2.1","content-type":"application/json",
          "x-pressure-owner":owner,cookie:"__Host-pressure-mobile="+owner}, body:JSON.stringify({slot:0,...body})});
      assert.equal(response.status,200,body.action);
      return response.json();
    };
    // Include the actual source in this mix so the slice instrument can find it after reopening.
    const source = pcm(Float32Array.from({length:96000},(_,i)=>.4*Math.sin(i/37)));
    const track = (name,bytes) => ({name,gain:1,solo:false,mute:false,audio:Buffer.from(bytes).toString("base64")});
    const tracks = [track("Slice source",encode(source))], expected = [];
    const slices = {source:await fingerprint(tracks[0].audio),bounds:equalSlices(0,2,4)};
    for (const sound of Object.keys(sounds)) {
      const pattern = {...blank(),bars:1,sound,notes:[[36,0,48,110],[38,192,72,100]],
        ...(sound==="slices"?{slices}:{})};
      const buffer = await renderPattern(pattern,source);
      assert.ok(peak(buffer.getChannelData(0))>.01,sound);
      tracks.push(track(sounds[sound],encodePattern(buffer,pattern)));
      expected.push(pattern);
    }
    const { effects } = await import("../site/mobile/effects.mjs");
    // One revision per rack, within the 12-insert limit. Check the actual desktop
    // manifest rather than assuming cloud validation implies a faithful handoff.
    let revision = "";
    const headers = {authorization:"Bearer "+owner,"cf-connecting-ip":"192.0.2.1"};
    for (let i=0;i<effects.length;i+=12) {
      const chain = effects.slice(i,i+12).map(({id,params},j)=>({
        id, bypass:j%2===1, params:Object.fromEntries(params.map(p=>
          [p.id,p.min===p.default ? p.max : p.min])),
        ...(id==="match-eq" ? {reference:0} : id==="lfo" ? {modulate:"balance"} : {}),
      }));
      const master = {chain,sidechain:{source:0,target:1,threshold:-24}};
      const {revision:next} = await mobile({action:"save",revision,name:"Pattern handoff",tempo:120,tracks,master});
      assert.notEqual(next,revision);
      revision = next;
      const mix = await fetch(base+"desktop/mixes/0/"+revision,{headers});
      assert.equal(mix.status,200);
      assert.deepEqual((await mix.json()).routing.master,master);
      assert.deepEqual((await mobile({action:"load"})).master,master);
    }
    const reopened = await mobile({action:"load"});
    assert.equal(reopened.revision,revision);
    assert.equal(reopened.tracks.length,tracks.length);
    const path = base+"desktop/mixes/0/"+revision;
    const desktop = async suffix => {
      const res = await fetch(path+suffix,{headers});
      assert.equal(res.status,200,suffix);
      return res;
    };
    const manifest = await (await desktop("")).json();
    assert.deepEqual(manifest.tracks.map(t=>t.name),tracks.map(t=>t.name));
    for (const [index,original] of tracks.entries()) {
      const saved = reopened.tracks[index].audio;
      assertSameAudioString(saved,original.audio,original.name);
      const file = await desktop("/"+index);
      assert.equal(file.headers.get("content-type"),"audio/wav");
      const delivered = Buffer.from(await file.arrayBuffer()).toString("base64");
      assertSameAudioString(delivered,saved,"desktop "+original.name);
      if (!index) continue;
      const pattern = patternOf(delivered);
      assert.deepEqual(pattern,expected[index-1]);
      if (pattern.sound==="slices") assert.equal(pattern.slices.source,await fingerprint(reopened.tracks[0].audio));
      const edited = await renderPattern({...pattern,notes:pattern.notes.slice(1)},source);
      assert.equal(peak(edited.getChannelData(0).subarray(0,24000)),0);
      assert.ok(peak(edited.getChannelData(0))>.01,pattern.sound);
    }
  });

// The dialog in a browser with the studio's own style sheets. The page around it keeps
// the same track contract as the app. No network, account or music.
const page_html = `<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<link rel="stylesheet" href="mobile.css"><link rel="stylesheet" href="brand.css"><link rel="stylesheet" href="arrange.css"><link rel="stylesheet" href="midi.css">
<section id="login" hidden></section><fieldset id="desk"><nav class="row"><button id="library">Suno</button><button id="save">Save</button></nav></fieldset>
<script type="module">
import { mountMidi } from "/midi-editor.mjs";
import { inspectAudio } from "/wav.mjs";
const tracks = window.tracks = [], desk = document.getElementById("desk");
const add = async (file, replace) => {
  const bytes = new Uint8Array(await file.arrayBuffer()), { frames, rate } = inspectAudio(bytes);
  let audio = "";
  for (let i = 0; i < bytes.length; i += 24576) audio += btoa(String.fromCharCode(...bytes.subarray(i, i + 24576)));
  const buffer = await new OfflineAudioContext(1, 1, rate).decodeAudioData(bytes.buffer);
  const next = { name: file.name, gain: 1, mute: false, solo: false, audio, buffer, size: bytes.length, seconds: frames / rate };
  if (replace) tracks.splice(tracks.indexOf(replace), 1, next); else tracks.push(next);
};
window.add = (name, bytes) => add(new File([new Uint8Array(bytes)], name));
window.pauses = 0;
window.midi = mountMidi(desk, { readTracks: () => tracks, pause: () => window.pauses++, tempo: () => 100,
  selection: () => tracks.length ? { lane: 0, index: 0 } : undefined,
  importAudio: (files, epoch, replace) => add(files[0], replace),
  run: async work => { desk.disabled = true; try { await work(1); } catch (error) { window.failure = error.message; } finally { desk.disabled = false; } } });
</script>`;

test("touch and keyboard edits, MIDI import, slicing and restoring in the browser", { skip: !process.env.PLAYWRIGHT_MODULE }, async t => {
  const { chromium } = await import(process.env.PLAYWRIGHT_MODULE);
  const browser = await chromium.launch({ args: ["--autoplay-policy=no-user-gesture-required"] });
  t.after(() => browser.close());
  const open = async options => {
    const page = await browser.newPage({ serviceWorkers: "block", ...options });
    page.setDefaultTimeout(8000);
    page.errors = [];
    page.on("pageerror", error => page.errors.push(error.message));
    await page.route("**/*", route => {
      const url = new URL(route.request().url());
      if (url.origin !== "https://fixture.invalid") return route.abort();
      if (url.pathname === "/") return route.fulfill({ contentType: "text/html", body: page_html,
        headers: { "content-security-policy": "default-src 'self'; media-src 'self' blob:; script-src 'self' 'unsafe-inline'" } });
      if (!/^\/[\w.-]+\.(css|mjs)$/.test(url.pathname)) return route.fulfill({ status: 404 });
      return route.fulfill({ path: fileURLToPath(new URL("../site/mobile" + url.pathname, import.meta.url)) });
    });
    await page.goto("https://fixture.invalid/");
    await page.waitForFunction(() => window.midi);
    return page;
  };
  const shot = (page, name) => process.env.MIDI_SHOTS && page.screenshot({ path: process.env.MIDI_SHOTS + "/" + name + ".png" });
  const q = id => '#midi [data-midi="' + id + '"]';
  const page = await open({ viewport: { width: 1280, height: 800 } });
  const info = () => page.textContent(q("info")), status = () => page.textContent(q("status"));
  const saved = i => page.evaluate(async i => (await import("/midi.mjs")).patternOf(window.tracks[i].audio), i);

  // Mouse: draw, extend, move, undo.
  await page.click("#patterns");
  assert.equal(await page.inputValue(q("bpm")), "100");
  assert.ok(await page.isDisabled(q("render")));
  const box = await page.locator(q("roll")).boundingBox();
  const cell = (step, y) => [box.x + 64 + step * 24 + 6, box.y + y];
  await page.mouse.move(...cell(0, 200));
  await page.mouse.down();
  await page.mouse.move(...cell(2, 200), { steps: 4 });
  await page.mouse.up();
  assert.match(await info(), /^1 note · 2 bars · 4\.8 s/);
  assert.equal(await page.inputValue(q("length")), "other");
  await page.mouse.move(...cell(1, 200));
  await page.mouse.down();
  await page.mouse.move(...cell(5, 236), { steps: 4 });
  await page.mouse.up();
  await page.click(q("undo"));
  await page.click(q("redo"));
  await page.selectOption(q("length"), "96");
  await page.click(q("play"));
  await page.waitForSelector(q("play") + ":has-text('Stop')");
  assert.ok(await page.evaluate(() => window.pauses) > 0);
  await page.keyboard.press("Control+k");
  await page.click(q("render"));
  await page.waitForFunction(() => window.tracks.length === 1);
  await page.waitForSelector(q("render") + ":has-text('Update track')");
  assert.equal(await page.textContent(q("play")), "Play");
  let pattern = await saved(0);
  assert.deepEqual([pattern.notes.length, pattern.notes[0][1], pattern.notes[0][2]], [1, 96, 96]);
  assert.equal(await page.evaluate(() => window.midi.pending()), false);

  // Keyboard only: cursor, add, move, lengthen, delete, and an update in place.
  await page.focus(q("roll"));
  for (const key of ["ArrowRight", "ArrowUp", "ArrowUp", "ArrowUp", "ArrowUp", "ArrowUp", "ArrowUp", "ArrowUp", "ArrowUp", "ArrowUp", "Enter", "Alt+ArrowUp", "Alt+ArrowRight", "Shift+ArrowRight"])
    await page.keyboard.press(key);
  assert.match(await info(), /^2 notes/);
  assert.match(await page.textContent(q("cell")), /bar 1, beat 1\.75, note, velocity 100/);
  assert.ok(await page.evaluate(() => window.midi.pending()));
  await page.click(q("render"));
  await page.waitForFunction(() => !window.midi.pending());
  assert.equal(await page.evaluate(() => window.tracks.length), 1);
  pattern = await saved(0);
  assert.deepEqual(pattern.notes[1].slice(1, 3), [72, 120]);
  await shot(page, "desktop-synth");

  // MIDI import: a bad file leaves the pattern alone.
  await page.setInputFiles(q("file"), { name: "bad.mid", mimeType: "audio/midi", buffer: Buffer.from("not midi at all") });
  await page.waitForFunction(() => /not a MIDI file/.test(document.querySelector('#midi [data-midi="status"]').textContent));
  assert.match(await info(), /^2 notes/);
  await page.setInputFiles(q("file"), { name: "song.mid", mimeType: "audio/midi", buffer: Buffer.from(song) });
  await page.waitForFunction(() => /Imported 2 notes/.test(document.querySelector('#midi [data-midi="status"]').textContent));
  assert.deepEqual([await page.inputValue(q("bpm")), await page.inputValue(q("meter")), await page.inputValue(q("sound"))], ["100", "3/4", "bass"]);
  await page.selectOption(q("part"), "1");
  assert.equal(await page.inputValue(q("sound")), "drums");
  await shot(page, "desktop-import");
  await page.click(q("render"));
  await page.waitForFunction(() => window.tracks.length === 2);
  assert.equal((await saved(1)).sound, "drums");

  // Slices of an existing track, then reopening them from the stored stem alone.
  const beat = new Uint8Array(await (async () => {
    const samples = new Float32Array(96000);
    for (const at of [0, 24000, 48000, 72000]) for (let i = 0; i < 12000; i++) samples[at + i] = .7 * Math.sin(i / (4 + at / 12000)) * Math.exp(-i / 3000);
    return encodePattern(pcm(samples), { ...blank(), notes: [] });
  })());
  page.on("dialog", dialog => dialog.accept());
  await page.evaluate(() => window.midi.reset());
  await page.evaluate(() => { window.tracks.length = 0; });
  await page.evaluate(bytes => window.add("Loop.wav", bytes), [...beat]);
  await page.click("#patterns");
  await page.selectOption(q("pattern"), "new");
  await page.selectOption(q("sound"), "slices");
  await page.waitForFunction(() => /Cut into 4 slices/.test(document.querySelector('#midi [data-midi="status"]').textContent));
  await page.selectOption(q("cut"), "hits 8");
  await page.waitForFunction(() => document.querySelectorAll('#midi [data-midi="slice"] option').length === 4);
  await page.click(q("fit"));
  assert.equal(await page.inputValue(q("bpm")), "120");
  await page.click(q("lay"));
  assert.match(await info(), /^4 notes · 1 bar · 2\.0 s/);
  await page.selectOption(q("slice"), "1");
  await page.fill(q("slice-start"), "0.4");
  await page.keyboard.press("Tab");
  assert.match(await status(), /Slice 2 moved/);
  await shot(page, "desktop-slices");
  await page.click(q("render"));
  await page.waitForFunction(() => window.tracks.length === 2);
  await page.evaluate(() => window.midi.reset());
  assert.equal(await page.isVisible("#midi"), false);
  await page.click("#patterns");
  await page.selectOption(q("pattern"), "1");
  await page.waitForFunction(() => document.querySelector('#midi [data-midi="source"]').value === "0");
  assert.equal(await page.inputValue(q("sound")), "slices");
  assert.equal(await page.locator(q("slice") + " option").count(), 4);
  // Without its source the stem still exists, and the editor says what is missing.
  await page.evaluate(() => { window.tracks.shift(); window.midi.reset(); });
  await page.click("#patterns");
  await page.waitForSelector("#midi[open]");
  if (await page.inputValue(q("pattern")) !== "0") await page.selectOption(q("pattern"), "0");
  assert.ok(await page.isDisabled(q("play")));
  assert.match(await info(), /Choose the audio to slice/);
  assert.deepEqual(page.errors, []);

  // Touch: a tap adds, a drag on empty space scrolls, a drag on a note moves it.
  const phone = await open({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true, deviceScaleFactor: 2 });
  await phone.tap("#patterns");
  const area = await phone.locator(q("roll")).boundingBox();
  await phone.touchscreen.tap(area.x + 64 + 40, area.y + 120);
  assert.match(await phone.textContent(q("info")), /^1 note /);
  const touch = await phone.context().newCDPSession(phone);
  const drag = async (from, to) => {
    let time = Date.now() / 1000;
    const send = (type, point, wait = .016) => touch.send("Input.dispatchTouchEvent", { type, timestamp: time += wait,
      touchPoints: point ? [{ x: point[0], y: point[1] }] : [] });
    await send("touchStart", from);
    for (let i = 1; i <= 8; i++) await send("touchMove", from.map((v, j) => v + (to[j] - v) * i / 8));
    // Rest before lifting, in event time. Chromium lets a tap after a fling only stop the fling.
    await send("touchMove", to, .5);
    await send("touchEnd", undefined, .5);
  };
  const top = () => phone.evaluate(() => document.querySelector("#midi .midi-roll").scrollTop);
  const before = await top();
  await drag([area.x + 64 + 45, area.y + 120], [area.x + 64 + 45 + 128, area.y + 120]);
  assert.equal(await top(), before);
  await phone.tap(q("render"));
  await phone.waitForFunction(() => window.tracks.length === 1);
  const touched = await phone.evaluate(async () => (await import("/midi.mjs")).patternOf(window.tracks[0].audio));
  assert.deepEqual([touched.notes.length, touched.notes[0][1]], [1, 120]);
  await drag([area.x + 200, area.y + 260], [area.x + 200, area.y + 120]);
  await phone.waitForFunction(before => document.querySelector("#midi .midi-roll").scrollTop > before + 40, before);
  assert.match(await phone.textContent(q("info")), /^1 note /);
  await phone.selectOption(q("sound"), "drums");
  for (const [width, height] of [[320, 568], [390, 844], [844, 390], [820, 1180]]) {
    await phone.setViewportSize({ width, height });
    await shot(phone, "touch-" + width);
    assert.ok(await phone.evaluate(() => { const d = document.getElementById("midi"); return d.scrollWidth <= d.clientWidth + 1; }), "overflow at " + width);
    const small = await phone.evaluate(() => [...document.querySelectorAll("#midi button, #midi select, #midi input:not([type=range]):not([type=file])")]
      .filter(node => node.offsetParent && node.getBoundingClientRect().height < 36).map(node => node.dataset.midi));
    assert.deepEqual(small, [], "targets at " + width);
    assert.ok(await phone.evaluate(() => document.querySelector("#midi .midi-roll").clientHeight >= 150), "roll at " + width);
  }
  // A hidden studio, as on an interrupted session, stops playback.
  await phone.tap(q("play"));
  await phone.waitForSelector(q("play") + ":has-text('Stop')");
  await phone.evaluate(() => { document.getElementById("desk").hidden = true; });
  await phone.waitForFunction(() => document.querySelector('#midi [data-midi="play"]').textContent === "Play");
  await phone.evaluate(() => { window.midi.reset(); document.getElementById("desk").hidden = false; });
  assert.equal(await phone.evaluate(() => document.getElementById("midi").open || window.midi.pending()), false);
  assert.deepEqual(phone.errors, []);
});
