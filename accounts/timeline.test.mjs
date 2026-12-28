// SPDX-License-Identifier: GPL-3.0-or-later
import test from "node:test";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { beatGrid, beatLabel, mixdown, mixPeaks, rulerFactor, samplePeak, validTempo, zoomAt, zoomLimit } from "../site/mobile/timeline.mjs";
import { encode } from "../site/mobile/wav.mjs";
import { validate } from "./mobile.mjs";

const close = (a, b, slack = 1e-6) => assert.ok(Math.abs(a - b) <= slack, a + " is not " + b);
const source = (channels, sampleRate = 48000) => ({ sampleRate, length: channels[0].length, numberOfChannels: channels.length,
  duration: channels[0].length / sampleRate, getChannelData: c => channels[c] });
const finish = work => { let step; do step = work.next(); while (!step.done); return step.value; };

test("zoom keeps the time under the pointer and stops at the ends", () => {
  const time = (view, x) => (view.left + x) / view.zoom;
  const view = { zoom: 2, left: .4 };
  for (const factor of [1.3, 2, .8]) close(time(zoomAt(view, .3, factor, 100), .3), time(view, .3));
  assert.deepEqual(zoomAt(view, .3, .001, 100), { zoom: 1, left: 0 });
  assert.equal(zoomAt(view, 1, 1000, 60).zoom, 60);
  close(zoomAt({ zoom: 1, left: 0 }, 1, 4, 8).left, 3);
  // Down zooms in, up zooms out, and equal travel cancels.
  assert.ok(rulerFactor(50) > 1 && rulerFactor(-50) < 1);
  close(rulerFactor(50) * rulerFactor(-50), 1);
  assert.equal(zoomLimit(2), 8);
  assert.equal(zoomLimit(360), 360);
});

test("bars and beats follow the tempo", () => {
  const at = (bpm, from, visible, width = 800) => beatGrid(bpm, from, visible, width);
  // At 120 BPM a bar lasts two seconds.
  const bars = at(120, 0, 16);
  assert.equal(bars.step, 2);
  assert.deepEqual(bars.marks.map(m => m.label), ["1", "2", "3", "4", "5", "6", "7", "8"]);
  close(bars.marks[1].x, 100);
  assert.ok(bars.marks.every(m => m.bar));
  close(at(130, 0, 16).marks[1].x, 240 / 130 * 50, 1e-9);
  const beats = at(120, 1, 4);
  assert.deepEqual(beats.marks.slice(0, 3).map(m => [m.label, m.x, m.bar]), [["1.3", 0, false], ["1.4", 100, false], ["2", 200, true]]);
  assert.deepEqual(at(120, 0, 1).marks.slice(0, 5).map(m => m.label), ["1", "1.1.2", "1.1.3", "1.1.4", "1.2"]);
  assert.equal(beatLabel(4.25), "2.1.2");
  // Six minutes stay legible, and every label keeps its distance.
  for (const visible of [1, 5, 30, 90, 360]) for (const bpm of [20, 87.5, 400]) {
    const { marks } = at(bpm, 0, visible);
    assert.ok(marks.length <= 800 / 52 + 1);
    for (let i = 1; i < marks.length; i++) assert.ok(marks[i].x - marks[i - 1].x >= 52 - 1e-6);
  }
  for (const bpm of [19, 401, NaN, undefined, "120"]) assert.equal(validTempo(bpm), false);
});

test("the mix sums clips, gain and phase per channel", () => {
  const loud = new Float32Array(48000).fill(.5), inverse = loud.map(x => -x);
  const whole = { start: 0, offset: 0, length: 1 };
  const mix = (parts, from = 0, seconds = 2, columns = 8) => [...finish(mixPeaks(parts, from, seconds, columns))];
  const stem = (gain, clips = [whole], buffer = source([loud])) => ({ buffer, gain, clips });
  assert.deepEqual(mix([stem(1)]), [.5, .5, .5, .5, 0, 0, 0, 0]);
  assert.deepEqual(mix([stem(1), stem(.5)]), [.75, .75, .75, .75, 0, 0, 0, 0]);
  assert.deepEqual(mix([stem(1), stem(1, [whole], source([inverse]))]), Array(8).fill(0));
  assert.deepEqual(mix([stem(0)]), Array(8).fill(0));
  // Opposite sides do not add up. A mono source reaches both.
  const silent = new Float32Array(48000);
  assert.equal(mix([stem(1, [whole], source([loud, silent])), stem(1, [whole], source([silent, loud]))])[0], .5);
  assert.equal(mix([stem(1, [whole], source([silent, loud])), stem(1)])[0], 1);
  // Moved and trimmed clips read the right part of the source, with silence between.
  const ramp = Float32Array.from({ length: 48000 }, (_, i) => i < 24000 ? .25 : .75);
  assert.deepEqual(mix([stem(1, [{ start: .5, offset: .5, length: .25 }, { start: 1.5, offset: 0, length: .5 }], source([ramp]))]),
    [0, 0, .75, 0, 0, 0, .25, .25]);
  assert.deepEqual(mix([stem(1, [{ start: 1.5, offset: 0, length: .5 }], source([ramp]))], 1, 1, 4), [0, 0, .25, .25]);
  // Another sample rate keeps its timing.
  assert.deepEqual(mix([stem(1, [whole], source([ramp.slice(1950, 46050)], 44100))]).slice(0, 5), [.25, .25, .75, .75, 0]);
  assert.equal(samplePeak(source([ramp]), .5, .6), .75);
  assert.equal(samplePeak(source([ramp]), 2, 3), 0);
});

test("mix waveforms run in slices, survive a held fader and forget closed mixes", () => {
  const queue = [];
  let clock = 0, painted = 0;
  // Every slice is over its budget at once, so each runs a single block.
  const mix = mixdown(() => painted++, { wait: f => queue.push(f), now: () => clock += 100, bins: 64 });
  const drain = () => { let runs = 0; while (queue.length) { queue.shift()(); runs++; } return runs; };
  const buffer = source([new Float32Array(96000).fill(.5)]);
  const parts = gain => [{ buffer, gain, clips: [{ start: 0, offset: 0, length: 2 }] }];
  mix.request(parts(1), 2);
  assert.equal(mix.highest(), undefined);
  assert.ok(drain() > 2);
  assert.equal(mix.highest(), .5);
  assert.equal(painted, 1);
  mix.request(parts(1), 2);
  assert.equal(queue.length, 0, "an unchanged mix is not summed again");
  // A change during a pass shows the running result, then the newest one.
  mix.request(parts(.5), 2);
  queue.shift()();
  mix.request(parts(1.5), 2);
  drain();
  assert.equal(mix.highest(), .75);
  assert.equal(painted, 3);
  // Zoomed in, a finer pass covers the visible part.
  mix.request(parts(1.5), 2, 1, .1, 100);
  assert.equal(mix.settled, false);
  drain();
  assert.equal(mix.settled, true);
  assert.equal(mix.peak(1.05, 1.06), .75);
  mix.request(parts(1), 2);
  mix.request([], 0);
  drain();
  assert.equal(mix.highest(), undefined);
  assert.equal(mix.peak(0, 1), 0);
});

// Offline. Synthetic audio, local files and a stubbed account service only.
test("ruler zoom, bar markers and the Main lane work with mouse, touch and keyboard", { skip: !process.env.PLAYWRIGHT_MODULE }, async t => {
  const { chromium } = await import(process.env.PLAYWRIGHT_MODULE);
  const browser = await chromium.launch();
  t.after(() => browser.close());
  const tone = (value, seconds, from = 0) => encode({ sampleRate: 48000, length: seconds * 48000,
    getChannelData: () => new Float32Array(seconds * 48000).fill(value, from * 48000) });
  const files = [["Low.wav", tone(.25, 16)], ["High.wav", tone(.5, 16, 8)], ["Inverse.wav", tone(-.5, 16, 8)]]
    .map(([name, bytes]) => ({ name, mimeType: "audio/wav", buffer: Buffer.from(bytes) }));
  const errors = [];
  async function open(options) {
    const page = await browser.newPage({ serviceWorkers: "block", ...options });
    page.setDefaultTimeout(8000);
    page.on("pageerror", error => errors.push(error.message));
    let saved;
    await page.route("**/*", async route => {
      const request = route.request(), url = new URL(request.url());
      if (url.origin !== "https://fixture.invalid") return route.abort();
      if (request.method() === "POST") {
        const body = request.postDataJSON();
        if (body.action === "save") saved = { ...validate(body), slot: 0, revision: "test" };
        const data = { options: {}, status: { owner: "test", email: "fixture@example.invalid", expires: Date.now() + 600000 },
          list: saved ? [{ slot: 0, name: saved.name }] : [], save: { revision: "test" }, load: saved };
        return route.fulfill({ json: data[body.action] ?? {} });
      }
      const file = url.pathname.slice(1) || "index.html";
      if (!/^[\w.-]+\.(html|css|mjs|png)$/.test(file)) return route.fulfill({ status: 404 });
      return route.fulfill({ path: fileURLToPath(new URL("../site/mobile/" + file, import.meta.url)) });
    });
    await page.goto("https://fixture.invalid");
    await page.waitForSelector("#desk:enabled");
    return page;
  }
  const add = async (page, list) => {
    await page.setInputFiles("#files", list);
    await page.waitForFunction(n => document.querySelectorAll("#lanes canvas").length === n && !document.querySelector("#desk").disabled, list.length);
  };
  const bars = page => page.locator("#ruler b.bar").allTextContents();
  const zoom = async page => parseFloat(await page.textContent("#scale"));
  // Time under a point, from two neighbouring second labels.
  const timeAt = (page, x) => page.evaluate(x => {
    const marks = [...document.querySelectorAll("#ruler span")].slice(0, 2).map(el => {
      const [minutes, seconds] = el.textContent.split(":").map(Number);
      return [minutes * 60 + seconds, parseFloat(el.style.left)];
    });
    const rate = (marks[1][0] - marks[0][0]) / (marks[1][1] - marks[0][1]);
    return marks[0][0] + (x - document.querySelector("#stage").getBoundingClientRect().left - marks[0][1]) * rate;
  }, x);
  // Height of the Main waveform at a fraction of its width, from 0 to 1, and its color.
  const wave = (page, fraction) => page.evaluate(fraction => {
    const canvas = document.querySelector("#masterLane canvas"), ctx = canvas.getContext("2d");
    const data = ctx.getImageData(Math.floor(canvas.width * fraction), 0, 1, canvas.height).data;
    let filled = 0, red = 0;
    for (let i = 0; i < data.length; i += 4) if (data[i + 3] === 255) { filled++; if (data[i] > 200) red++; }
    return { height: filled / (canvas.height - 6), red: red > 0 };
  }, fraction);
  const peak = (page, text) => page.waitForFunction(text => document.querySelector("#masterPeak").textContent === text, text);
  const shot = async (page, name) => process.env.TIMELINE_SHOTS &&
    page.screenshot({ path: process.env.TIMELINE_SHOTS + "/" + name + ".png" });
  // Both halves of the timeline line up, and nothing scrolls sideways.
  const aligned = async page => assert.deepEqual(await page.evaluate(() => {
    const top = selector => Math.round(document.querySelector(selector).getBoundingClientRect().top);
    const head = document.querySelector("#masterHead");
    return [top("#masterLane") - top("#masterHead"), top("#lanes") - top("#laneLabels"),
      document.documentElement.scrollWidth <= innerWidth, head.scrollWidth <= head.clientWidth];
  }), [0, 0, true, true]);

  await t.test("desktop", async () => {
    const page = await open({ viewport: { width: 1440, height: 900 } });
    // The ruler works before any audio is added, at the default tempo.
    assert.equal(await page.inputValue("#projectTempo"), "120");
    assert.deepEqual((await bars(page)).slice(0, 2), ["1", "3"]);
    await add(page, files);
    await aligned(page);
    // Low plus two tones that cancel leaves only the low one.
    await peak(page, "−12.0 dB");
    close((await wave(page, .2)).height, .5, .08);
    close((await wave(page, .6)).height, .5, .08);
    // Muting the inverse tone lets the high one through in the second half only.
    await page.locator("#laneLabels .mute").nth(2).click();
    await peak(page, "−2.5 dB");
    close((await wave(page, .2)).height, .5, .08);
    close((await wave(page, .6)).height, Math.sqrt(.75), .08);
    // The mix ends where the clips end, before the free space.
    assert.ok((await wave(page, .9)).height < .1);
    await page.locator("#laneLabels .solo").nth(1).click();
    await peak(page, "−6.0 dB");
    assert.ok((await wave(page, .2)).height < .1);
    await page.locator("#laneLabels .solo").nth(1).click();
    await page.locator("#laneLabels input").nth(1).fill("150");
    await page.locator("#laneLabels input").nth(0).fill("150");
    await peak(page, "1.0 dB");
    assert.equal((await wave(page, .6)).red, true);
    assert.equal((await wave(page, .2)).red, false);
    assert.match(await page.getAttribute("#masterLane canvas", "aria-label"), /highest peak 1.0 dB/);
    await page.locator("#laneLabels input").nth(1).fill("100");
    await page.locator("#laneLabels input").nth(0).fill("100");
    await peak(page, "−2.5 dB");

    // Drag down on the ruler to zoom in around the pointer, and back to restore the view.
    const stage = await page.locator("#stage").boundingBox();
    const x = stage.x + stage.width * .6, y = stage.y + 12;
    const time = await timeAt(page, x), playhead = await page.inputValue("#seek");
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x + 3, y + 90, { steps: 6 });
    assert.ok(await zoom(page) > 2.5);
    close(await timeAt(page, x), time, .05);
    await page.mouse.move(x, y, { steps: 6 });
    assert.equal(await zoom(page), 1);
    await page.mouse.move(x, y + 60, { steps: 4 });
    await page.mouse.up();
    close(await timeAt(page, x), time, .05);
    assert.equal(await page.inputValue("#seek"), playhead, "zooming leaves the playhead alone");
    assert.ok((await bars(page)).length > 1);
    await shot(page, "timeline-desktop-zoomed");
    // Playback elsewhere does not pull the view back.
    const view = await page.locator("#ruler span").allTextContents();
    await page.click("#play");
    await page.waitForFunction(() => Number(document.querySelector("#seek").value) > .3);
    assert.deepEqual(await page.locator("#ruler span").allTextContents(), view);
    await page.click("#stop");
    // A click seeks. A sideways drag scrubs without zooming.
    const level = await zoom(page), there = await timeAt(page, x);
    // Stop brought the start of the mix back into view.
    await page.mouse.click(x, y);
    close(Number(await page.inputValue("#seek")), there, .05);
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x - 100, y + 5, { steps: 4 });
    await page.mouse.move(x - 100, y + 60, { steps: 2 });
    await page.mouse.up();
    assert.ok(Number(await page.inputValue("#seek")) < there - .5);
    assert.equal(await zoom(page), level);
    // Ctrl and the wheel zoom at the pointer too. The keyboard zooms around the playhead.
    const before = await timeAt(page, x);
    await page.mouse.move(x, y + 60);
    await page.keyboard.down("Control");
    await page.mouse.wheel(0, -120);
    await page.keyboard.up("Control");
    await page.waitForFunction(level => parseFloat(document.querySelector("#scale").textContent) > level, level);
    close(await timeAt(page, x), before, .05);
    await page.focus("#stage");
    for (let i = 0; i < 8; i++) await page.keyboard.press("-");
    assert.equal(await zoom(page), 1);
    await page.keyboard.press("+");
    assert.equal(await zoom(page), 2);
    await page.keyboard.press("-");

    // Bars follow the tempo. Audio keeps its timing.
    const second = () => page.evaluate(() => parseFloat(document.querySelectorAll("#ruler b.bar")[1].style.left));
    const slow = await second(), length = await page.getAttribute("#seek", "max");
    await page.fill("#projectTempo", "150");
    await page.press("#projectTempo", "Enter");
    close(await second() / slow, 120 / 150, .01);
    assert.equal(await page.getAttribute("#seek", "max"), length);
    await page.fill("#projectTempo", "9");
    await page.press("#projectTempo", "Tab");
    assert.equal(await page.inputValue("#projectTempo"), "150");
    await shot(page, "timeline-desktop");
    // The tempo belongs to the project.
    await page.click("#save");
    await page.waitForSelector("#message:has-text('Saved to your cloud.')");
    await page.click("#fresh");
    await page.waitForSelector("#desk:enabled");
    assert.equal(await page.inputValue("#projectTempo"), "120");
    assert.equal(await page.textContent("#masterPeak"), "");
    await page.locator("#tabs button").getByText("Untitled mix", { exact: true }).last().click();
    await page.waitForSelector("#tracks article:nth-child(3)");
    assert.equal(await page.inputValue("#projectTempo"), "150");
    await page.close();
  });

  for (const [width, height] of [[1024, 700], [568, 320]]) {
    await t.test("follow edits without seeking at " + width, async () => {
      const page = await open({ viewport: { width, height } });
      const source = Buffer.from(tone(.125, 2));
      await add(page, Array.from({ length: 8 }, (_, i) => ({ name: i + ".wav", mimeType: "audio/wav", buffer: source })));
      if (width < 720) await page.click("#arrange");
      await page.focus("#stage");
      for (let i = 0; i < 7; i++) await page.keyboard.press("ArrowDown");
      assert.equal(await page.inputValue("#clipList"), "7,0");
      const visible = () => page.evaluate(() => {
        const lane = document.querySelector("#laneLabels .selected").getBoundingClientRect();
        const strip = document.querySelector("#tracks .selected").getBoundingClientRect();
        const mixer = document.querySelector("#tracks").getBoundingClientRect();
        return [lane.top >= document.querySelector("#masterLane").getBoundingClientRect().bottom - 1 &&
          lane.bottom <= document.querySelector(".timeline").getBoundingClientRect().bottom + 1,
          !mixer.width || (strip.left >= mixer.left - 1 && strip.right <= mixer.right + 1)];
      });
      assert.deepEqual(await visible(), [true, true], "track and mixer strip in view");
      await page.keyboard.press("+");
      await page.keyboard.press("+");
      const x = (await page.locator("#stage").boundingBox()).x;
      await page.click("#duplicate");
      assert.equal(await page.inputValue("#clipList"), "7,1");
      assert.ok(await timeAt(page, x) > 1, "the duplicate is visible at four times zoom");
      assert.equal(await page.inputValue("#seek"), "0");
      await page.click("#undoClip");
      close(await timeAt(page, x), 0, .02);
      await page.click("#redoClip");
      assert.ok(await timeAt(page, x) > 1, "redo shows the duplicate again");
      await page.fill("#clipStart", "11");
      await page.press("#clipStart", "Enter");
      assert.ok(await timeAt(page, x) > 8, "the moved clip is visible");
      assert.equal(await page.inputValue("#seek"), "0");
      await page.selectOption("#clipList", "0,0");
      assert.deepEqual(await visible(), [true, true]);
      close(await timeAt(page, x), 0, .02);
      await page.close();
    });
  }

  for (const [name, width, height, view] of [["tablet", 820, 1180], ["tablet-wide", 1180, 820], ["phone", 844, 390, "#arrange"], ["phone-small", 568, 320, "#arrange"]]) {
    await t.test(name, async () => {
      const page = await open({ viewport: { width, height }, isMobile: true, hasTouch: true });
      await add(page, files);
      if (view) await page.click(view);
      await aligned(page);
      await peak(page, "−12.0 dB");
      const ruler = await page.locator("#ruler").boundingBox();
      assert.ok(ruler.height >= 34);
      const x = ruler.x + ruler.width * .4, y = ruler.y + ruler.height / 2;
      const time = await timeAt(page, x);
      const touch = await page.context().newCDPSession(page);
      const send = (type, dy) => touch.send("Input.dispatchTouchEvent",
        { type, touchPoints: type === "touchEnd" ? [] : [{ x, y: y + dy }] });
      await send("touchStart", 0);
      for (let dy = 10; dy <= 100; dy += 10) await send("touchMove", dy);
      await send("touchEnd");
      assert.ok(await zoom(page) > 2.5, "a touch drag zooms instead of scrolling");
      close(await timeAt(page, x), time, .05);
      assert.equal(await page.inputValue("#seek"), "0");
      await page.touchscreen.tap(x, y);
      close(Number(await page.inputValue("#seek")), time, .05);
      await aligned(page);
      await shot(page, "timeline-" + name);
      await page.close();
    });
  }
  assert.deepEqual(errors, []);
});
