// SPDX-License-Identifier: GPL-3.0-or-later
// Browser playback and export of return channels, with synthetic audio and no network.
import { test } from "node:test";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { readFile } from "node:fs/promises";
import { validate } from "./mobile.mjs";
import { encode, inspect } from "../site/mobile/wav.mjs";

const skip = !process.env.PLAYWRIGHT_MODULE;

async function studio(t, options = {}) {
  const { chromium } = await import(process.env.PLAYWRIGHT_MODULE);
  const browser = await chromium.launch({ args: ["--autoplay-policy=no-user-gesture-required"] });
  t.after(() => browser.close());
  const page = await browser.newPage({ serviceWorkers: "block", viewport: { width: 1280, height: 800 }, ...options });
  page.setDefaultTimeout(8000);
  const state = { errors: [], saved: undefined };
  page.on("pageerror", error => state.errors.push(error.stack));
  await page.route("**/*", async route => {
    const request = route.request(), url = new URL(request.url());
    if (url.origin !== "https://fixture.invalid") return route.abort();
    if (request.method() === "POST") {
      const body = request.postDataJSON();
      if (body.action === "save") state.saved = { ...validate(body), slot: 0, revision: "test" };
      const data = {
        options: {}, status: { owner: "test", email: "fixture@example.invalid", expires: Date.now() + 600000 },
        list: state.saved ? [{ slot: 0, name: state.saved.name }] : [], save: { revision: "test" }, load: state.saved,
      };
      return route.fulfill({ json: data[body.action] ?? {} });
    }
    const file = url.pathname.slice(1) || "index.html";
    if (!/^[\w.-]+\.(html|css|mjs|png)$/.test(file)) return route.fulfill({ status: 404 });
    return route.fulfill({ path: fileURLToPath(new URL("../site/mobile/" + file, import.meta.url)) });
  });
  await page.goto("https://fixture.invalid");
  await page.waitForSelector("#desk:enabled");
  return { page, state };
}

// One second of stereo with a single sample at half scale after 0.1 seconds.
function click() {
  const samples = new Float32Array(48000);
  samples[4800] = .5;
  return Buffer.from(encode({ length: 48000, sampleRate: 48000, getChannelData: () => samples }));
}
const stems = (...names) => names.map(name => ({ name: name + ".wav", mimeType: "audio/wav", buffer: click() }));

async function exported(page) {
  const download = page.waitForEvent("download");
  await page.click("#wav");
  const { view, start, stride, frames } = inspect(await readFile(await (await download).path()));
  const peak = seconds => {
    const at = Math.round((.1 + seconds) * 48000);
    let most = 0;
    for (let i = Math.max(0, at - 48); i < Math.min(frames, at + 49); i++)
      most = Math.max(most, Math.abs(view.getInt16(start + i * stride * 2, true) / 32768));
    return most;
  };
  return { frames, peak };
}
const near = (a, b, what) => assert.ok(Math.abs(a - b) < .001, what + ": " + a + " is not " + b);
const slide = (page, label, value) => page.getByLabel(label, { exact: true }).fill(String(value));

test("a delay return exports like the cloud, survives reopening and leaves dry mixes alone", { skip }, async t => {
  const { page, state } = await studio(t);
  await page.setInputFiles("#files", stems("Drums", "Bass"));
  await page.waitForSelector("#tracks article:nth-child(2)");
  await page.locator("#tracks article").nth(1).locator(".mute").click();
  await page.click("#wav:enabled");
  const dry = await exported(page);
  assert.equal(dry.frames, 48000);

  await page.click("text=+ Delay");
  assert.equal((await exported(page)).frames, 48000, "a return without sends adds nothing");
  await page.getByLabel("A Delay time (ms)").fill("250");
  await page.getByLabel("A Delay feedback (%)").fill("50");
  await slide(page, "Level for A Delay", 50);
  await slide(page, "Send Drums.wav to A Delay", 50);
  await slide(page, "Send Bass.wav to A Delay", 100);
  await page.locator("#tracks article").first().locator("input").fill("80");
  // The numbers of apps/pressure-render/tests/returns.rs. Bass is muted, so its send is silent.
  const levels = [[0, .4], [.125, 0], [.25, .1], [.5, .05], [.75, .025], [1, .0125], [1.25, .00625]];
  const heard = async () => {
    const wet = await exported(page);
    assert.ok(wet.frames > 96000 && wet.frames < 480000, String(wet.frames));
    for (const [at, level] of levels) near(wet.peak(at), level, at + " s");
  };
  await heard();

  await page.click("#save");
  await page.waitForSelector("text=Saved to your cloud.");
  assert.deepEqual(state.saved.returns, [{ type: "delay", gain: .5, mute: false, params: { time: .25, feedback: .5 } }]);
  assert.deepEqual(state.saved.tracks.map(track => track.sends), [[.5], [1]]);
  await page.reload();
  await page.waitForSelector("#desk:enabled");
  await page.locator("#tabs button").getByText(state.saved.name, { exact: true }).last().click();
  await page.waitForSelector(".return");
  assert.equal(await page.getByLabel("Send Drums.wav to A Delay").inputValue(), "50");
  assert.equal(await page.getByLabel("A Delay time (ms)").inputValue(), "250");
  await heard();

  await page.getByLabel("Mute A Delay").click();
  assert.equal((await exported(page)).frames, 48000);
  await page.getByLabel("Remove A Delay").click();
  await page.click("#save");
  await page.waitForFunction(() => document.querySelector("#message").textContent === "Saved to your cloud.");
  assert.equal("returns" in state.saved, false);
  assert.ok(state.saved.tracks.every(track => !("sends" in track)));
  assert.deepEqual(state.errors, []);
});

test("returns ring past the last clip, follow edits while playing and stop with Pause", { skip }, async t => {
  const { page, state } = await studio(t);
  // Listen to what reaches the speakers.
  await page.evaluate(() => {
    const connect = AudioNode.prototype.connect;
    AudioNode.prototype.connect = function(target, ...rest) {
      if (this.context instanceof AudioContext && target === this.context.destination) {
        window.speaker = this.context.createAnalyser();
        connect.call(this, window.speaker);
      }
      return connect.call(this, target, ...rest);
    };
    window.loudness = () => {
      const samples = new Float32Array(2048);
      window.speaker.getFloatTimeDomainData(samples);
      return Math.max(...samples.map(Math.abs));
    };
  });
  await page.setInputFiles("#files", stems("Drums"));
  await page.waitForSelector("#tracks article");
  await page.click("text=+ Reverb");
  await page.getByLabel("A Reverb decay (s)").fill("10");
  await slide(page, "Send Drums.wav to A Reverb", 100);
  await page.click("#play");
  const clock = seconds => page.waitForFunction(at => document.querySelector("#seek").valueAsNumber >= at, seconds);
  await clock(.9);
  await page.waitForFunction(() => document.querySelector("#clock").textContent.startsWith("0:01") && window.loudness() > .0001);
  assert.match(await page.textContent("#clock"), /^0:01 \/ 0:01/, "the clock stays at the end");
  assert.equal(await page.textContent("#play"), "Pause");
  // Add and change returns under a running transport.
  await page.click("text=+ Delay");
  await slide(page, "Send Drums.wav to B Delay", 100);
  await page.getByLabel("A Reverb decay (s)").fill("2");
  await page.getByLabel("Remove A Reverb").click();
  await page.click("#stop");
  await page.waitForFunction(() => window.loudness() === 0);
  // A feedback loop must not come back with the next pass.
  await page.getByLabel("Mute A Delay").click();
  await page.click("#play");
  await clock(.5);
  assert.ok(await page.evaluate(() => window.loudness()) < .001);
  await page.click("#play");
  assert.deepEqual(state.errors, []);
});

test("four returns fit every layout with labelled controls", { skip }, async t => {
  const { page, state } = await studio(t);
  await page.setInputFiles("#files", stems("Drums", "Bass", "A lead vocal with a long name"));
  await page.waitForSelector("#tracks article:nth-child(3)");
  for (const name of ["Reverb", "Delay", "Reverb", "Delay"]) await page.click("text=+ " + name);
  assert.equal(await page.locator(".returns-head button:disabled").count(), 2);
  assert.equal(await page.locator(".return").count(), 4);
  await page.getByLabel("A Reverb decay (s)").fill("99");
  await page.keyboard.press("Tab");
  assert.equal(await page.getByLabel("A Reverb decay (s)").inputValue(), "10");
  for (const [width, height] of [[1440, 900], [1024, 768], [768, 1024], [844, 390], [390, 844], [320, 700]]) {
    await page.setViewportSize({ width, height });
    if (await page.locator("#editor").isHidden()) await page.click("#edit");
    const wide = await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth);
    assert.ok(wide, width + " wide");
    const send = page.getByLabel("Send Bass.wav to D Delay");
    await send.scrollIntoViewIfNeeded();
    const box = await send.boundingBox();
    assert.ok(box.width > 60 && box.x >= 0 && box.x + box.width <= width, width + " " + JSON.stringify(box));
    if (process.env.RETURNS_SHOTS) await page.screenshot({ path: process.env.RETURNS_SHOTS + "/returns-" + width + ".png" });
  }
  assert.ok(await page.evaluate(() => [...document.querySelectorAll("#returns :is(input,button)")]
    .every(control => control.getAttribute("aria-label"))));
  assert.deepEqual(state.errors, []);
});
