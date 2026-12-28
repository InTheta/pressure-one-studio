// SPDX-License-Identifier: GPL-3.0-or-later
import test from "node:test";
import assert from "node:assert/strict";
import { validate } from "./mobile.mjs";
import { fileURLToPath } from "node:url";
import { clipsFor, editedClips, schedule, trackEnd } from "../site/mobile/arrange.mjs";
import { encode } from "../site/mobile/wav.mjs";
import { assertSameTrack } from "./audio-assert.mjs";

const audio = Buffer.from(encode({ sampleRate: 48000, length: 48000,
  getChannelData: () => new Float32Array(48000) })).toString("base64");
const stem = { name: "fixture.wav", gain: 1, mute: false, solo: false, audio };
const mix = clips => validate({ name: "Mix", tracks: [{ ...stem, clips }] }).tracks[0];

test("optional clip lists are bounded and normalized at cloud save", () => {
  const a = { start: 0, offset: 0.1, length: 0.5 };
  const b = { start: 1, offset: 0, length: 1 };
  assertSameTrack(mix(undefined), stem, "stem without clips");
  assertSameTrack(mix([{ ...a, ignored: true }, b]), { ...stem, clips: [a, b] }, "stem with clips");
  for (const clips of [null, [], [b, a], [a, a], [null], [{ ...a, start: NaN }],
    [{ ...a, start: -1 }], [{ ...b, start: 360 }], [{ ...a, offset: -1 }],
    [{ ...b, offset: 0.1 }], [{ ...a, length: 0 }], [{ ...a, length: "1" }],
    Array.from({length: 65}, (_, start) => ({ ...b, start }))]) assert.throws(() => mix(clips));
});


test("split, trim, duplicate, move and delete preserve source offsets and reject overlaps", () => {
  const track = { buffer: { duration: 10 } };
  const edit = (i, action, seconds) => { track.clips = editedClips(track, i, action, seconds); };
  const original = clipsFor(track);
  edit(0, "split", 4);
  edit(1, "trimIn", 5);
  edit(1, "trimOut", 7);
  edit(0, "duplicate");
  assert.deepEqual(track.clips, [
    {start: 0, offset: 0, length: 4},
    {start: 4, offset: 0, length: 4},
    {start: 9, offset: 5, length: 2}
  ]);
  assert.equal(editedClips(track, 2, "move", 7), undefined);
  assert.equal(editedClips(track, 2, "trimIn", 8), undefined);
  assert.equal(editedClips(track, 2, "move", 359), undefined);
  edit(1, "delete");
  edit(1, "move", 8);
  assert.equal(trackEnd(track), 10);
  assert.deepEqual(editedClips(track, 0, "restore"), original);
  const events = [];
  const context = {createBufferSource: () => ({connect() {}, start(...args) { events.push(args); }})};
  schedule(context, track, {}, 2, 3);
  assert.deepEqual(events, [[2, 3, 1], [7, 5, 2]]);
  events.length = 0;
  schedule(context, track, {}, 0, 9);
  assert.deepEqual(events, [[0, 6, 1]]);
});

// No network access, live accounts or music required. Exercise browser decoding,
// authenticated UI, server-side normalization and the actual WAV download.
test("touch arrangement survives reopening and exports edited PCM", { skip: !process.env.PLAYWRIGHT_MODULE }, async t => {
  const { chromium } = await import(process.env.PLAYWRIGHT_MODULE);
  const { readFile } = await import("node:fs/promises");
  const browser = await chromium.launch();
  t.after(() => browser.close());
  const page = await browser.newPage({ isMobile: true, hasTouch: true, serviceWorkers: "block",
    viewport: { width: 820, height: 1180 } });
  page.setDefaultTimeout(5000);
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  let saved;
  await page.route("**/*", async route => {
    const request = route.request(), url = new URL(request.url());
    if (url.origin !== "https://fixture.invalid") return route.abort();
    if (request.method() === "POST") {
      const body = request.postDataJSON();
      if (body.action === "save") saved = { ...validate(body), slot: 0, revision: "test" };
      const data = {
        options: {}, status: { owner: "test", email: "fixture@example.invalid", expires: Date.now() + 60000 },
        list: saved ? [{slot: 0, name: saved.name}] : [], save: {revision: "test"}, load: saved
      };
      return route.fulfill({ json: data[body.action] ?? {} });
    }
    const file = url.pathname.slice(1) || "index.html";
    if (!/^[\w.-]+\.(html|css|mjs|png)$/.test(file)) return route.fulfill({status: 404});
    return route.fulfill({path: fileURLToPath(new URL("../site/mobile/" + file, import.meta.url))});
  });
  await page.addInitScript(() => {
    const start = AudioBufferSourceNode.prototype.start;
    window.fixtureSources = [];
    AudioBufferSourceNode.prototype.start = function(...args) {
      // The return delay measures its feedback timing in an offline graph.
      // Only sources on the live context can sound during a clip audition.
      if (this.context instanceof AudioContext) window.fixtureSources.push(args);
      return start.apply(this, args);
    };
  });
  await page.goto("https://fixture.invalid");
  // An empty mix still has a working ruler, zoom and import target.
  await page.waitForSelector("#choose:enabled");
  const ruler = () => page.locator("#ruler span").allTextContents();
  const marks = await ruler();
  assert.equal(marks[0], "0:00");
  assert.ok(marks.length > 4);
  await page.click("#inward");
  await page.click("#later");
  assert.notEqual((await ruler())[0], "0:00");
  await page.click("#outward");
  assert.deepEqual(await ruler(), marks);
  assert.equal(await page.isDisabled("#play"), true);
  const picker = page.waitForEvent("filechooser");
  await page.click("#choose");
  await picker;
  const samples = new Float32Array(48000).fill(.125).fill(.25, 24000);
  const drop = (name, bytes) => page.evaluate(([name, bytes]) => {
    const dataTransfer = new DataTransfer();
    dataTransfer.items.add(new File([new Uint8Array(bytes)], name));
    const target = document.getElementById("stage");
    const over = new DragEvent("dragover", { bubbles: true, cancelable: true, dataTransfer });
    target.dispatchEvent(over);
    const lit = document.getElementById("desk").classList.contains("dropping");
    const event = new DragEvent("drop", { bubbles: true, cancelable: true, dataTransfer });
    target.dispatchEvent(event);
    return over.defaultPrevented && event.defaultPrevented && lit;
  }, [name, [...bytes]]);
  assert.ok(await drop("notes.txt", Buffer.from("not audio")));
  await page.waitForSelector("#message:has-text('complete MP3')");
  assert.equal(await page.locator("#tracks article").count(), 0);
  await page.waitForSelector("#desk:enabled");
  assert.ok(await drop(stem.name, encode({ sampleRate: 48000, length: samples.length, getChannelData: () => samples })));
  await page.waitForSelector("#tracks article");
  await page.waitForSelector("#desk:enabled");
  assert.equal(await page.isVisible("#empty"), false);
  assert.equal(await page.isVisible("#editor"), true);
  const box = await page.locator("#lanes").boundingBox();
  // The studio leaves a quarter of the mix length free after the last clip.
  await page.touchscreen.tap(box.x + box.width * .4, box.y + 20);
  await page.click("#split");
  assert.equal(await page.locator("#clipList option").count(), 2);
  await page.fill("#clipStart", "1");
  await page.click("#place");
  await page.click("#duplicate");
  assert.equal(await page.locator("#clipList option").count(), 3);
  await page.click("#undoClip");
  await page.click("#redoClip");
  await page.click("#delete");
  await page.click("#save");
  await page.waitForSelector("#desk:enabled");
  assert.equal(saved.tracks[0].clips.length, 2);
  // Reopen the saved tab from a new mix.
  await page.click("#fresh");
  await page.waitForSelector("#desk:enabled");
  await page.locator("#tabs button").getByText(saved.name, { exact: true }).last().click();
  await page.waitForSelector("#tracks article");
  await page.waitForSelector("#editor");
  await page.waitForSelector("#desk:enabled");
  assert.equal(await page.locator("#clipList option").count(), 2);
  await page.click("#moveMode");
  const rect = await page.locator("#lanes").boundingBox();
  await page.mouse.move(rect.x + rect.width * .1, rect.y + 20);
  await page.mouse.down();
  await page.mouse.move(rect.x + rect.width * .2, rect.y + 20, { steps: 3 });
  await page.mouse.up();
  assert.ok(Number(await page.inputValue("#clipStart")) > .1);
  await page.click("#undoClip");
  await page.click("#moveMode");
  for (const [width, height] of [[820,1180], [568,320], [844,390], [1180,820]]) {
    await page.setViewportSize({width, height});
    if (process.env.ARRANGE_SHOTS) await page.screenshot({path: process.env.ARRANGE_SHOTS + "/arrange" + width + ".png"});
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), String(width));
  }
  await page.focus("#stage");
  await page.keyboard.press("Home");
  await page.keyboard.press("ArrowRight");
  assert.equal(Number(await page.inputValue("#seek")), .1);
  await page.keyboard.press("s");
  assert.equal(await page.locator("#clipList option").count(), 3);
  await page.keyboard.press("Control+z");
  assert.equal(await page.locator("#clipList option").count(), 2);
  await page.selectOption("#clipList", "0,1");
  await page.focus("#stage");
  await page.keyboard.press("a");
  await page.waitForFunction(() => window.fixtureSources.length > 0);
  const starts = await page.evaluate(() => window.fixtureSources);
  assert.equal(starts.length, 1);
  assert.ok(Math.abs(starts[0][1] - .5) < .01);
  assert.ok(Math.abs(starts[0][2] - .5) < .01);
  await page.waitForSelector("#play:not(.running)");
  const download = page.waitForEvent("download");
  await page.click("#wav");
  const bytes = await readFile(await (await download).path());
  const sample = seconds => bytes.readInt16LE(44 + 4 * Math.round(seconds * 48000));
  assert.equal(sample(.25), 4096);
  assert.equal(sample(.75), 0);
  assert.equal(sample(1.25), 8192);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.waitForSelector("#editor");
  assert.equal(await page.isVisible("#arrange"), false);
  assert.deepEqual(errors, []);
});
