// SPDX-License-Identifier: GPL-3.0-or-later
import test from "node:test";
import { assertSameMix } from "./audio-assert.mjs";
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { once } from "node:events";
import { execFileSync } from "node:child_process";
import { readFile } from "node:fs/promises";
import { isolatedMongo, port } from "./mongo-fixture.mjs";
import { join } from "node:path";
import { mongodbAdapter } from "@better-auth/mongo-adapter";
import { accounts } from "./auth.mjs";
import { accountServer } from "./server.mjs";
import { validate } from "./mobile.mjs";
import { inspectAudio, inspect, encode, budget } from "../site/mobile/wav.mjs";

const wav = Buffer.from(encode({ sampleRate: 48000, length: 480000,
  getChannelData: () => new Float32Array(480000).fill(0.125) }));
const track = { name: "test.wav", audio: wav.toString("base64"), gain: 1, mute: false, solo: false };
test("PCM round trip, malformed input and quota", () => {
  assert.equal(inspect(wav).frames, 480000);
  assert.equal(inspect(wav).view.getInt16(44, true), 4096);
  const project = tracks => validate({ name: "Test", tracks });
  assertSameMix(project([track]), { name: "Test", tracks: [track] });
  assert.throws(() => project([{ ...track, gain: -1 }]));
  assert.throws(() => project([{ ...track, audio: "bad" }]));
  assert.throws(() => inspect(wav.subarray(0, 50)));
  assert.throws(() => project(Array(9).fill(track)));
  assert.throws(() => project(Array(Math.ceil(budget / wav.length)).fill(track)));
});

test("MP3 frame boundaries, metadata, rate changes and combined duration", () => {
  const frame = Buffer.alloc(96);
  frame.set([255, 251, 20, 0]); // 32 kbps, 48 kHz
  const pair = Buffer.concat([frame, frame]);
  const tag = Buffer.from([73,68,51,4,0,0,0,0,0,0]);
  assert.equal(inspectAudio(Buffer.concat([tag, pair])).frames, 2304);
  assert.throws(() => inspectAudio(pair.subarray(1)));
  assert.throws(() => inspectAudio(pair.subarray(0, -1)));
  tag[9] = 128;
  assert.throws(() => inspectAudio(Buffer.concat([tag, pair])));
  const long = { ...track, audio: Buffer.concat(Array(8000).fill(frame)).toString("base64") };
  assert.throws(() => validate({ name: "Too long", tracks: [long, long] }));
  pair[98] = 16;
  assert.throws(() => inspectAudio(Buffer.concat([pair, Buffer.alloc(8)])));
});

test("private cloud with isolated Mongo and mobile Chromium", { skip: !process.env.MONGOD }, async t => {
  const { chromium } = await import(process.env.PLAYWRIGHT_MODULE || "playwright");
  const { db, dbpath } = await isolatedMongo(t);
  const codes = new Map();
  const handle = accounts({ database: mongodbAdapter(db, { transaction: false }),
    secret: randomBytes(32).toString("hex"), limit: async () => true,
    deliver: async (email, code) => codes.set(email, code) });
  const httpPort = await port();
  const origin = "http://127.0.0.1:" + httpPort;
  let rejectLogout = false;
  const server = accountServer(handle, db.collection("mixes"), origin, undefined, undefined, {
    allowed: async () => true,
    run: async tracks => Buffer.from(tracks[0].audio, "base64"), // HTTP/UI fixture, DSP tested on Linux
  });
  server.prependListener("request", req => {
    req.headers["cf-connecting-ip"] = "192.0.2.1";
    // Model a gateway refusing a POST before the account service sees it.
    if (rejectLogout && req.method === "POST") req.url = "/unavailable";
  });
  server.listen(httpPort, "127.0.0.1");
  await once(server, "listening");
  t.after(() => server.close());
  assert.equal((await fetch(origin + "/server.mjs")).status, 400);
  for (const path of ["/", "/brand.css", "/manrope.woff2", "/Manrope-LICENSE.txt", "/arrange.mjs",
    "/timeline.mjs", "/timeline.css", "/returns.mjs", "/returns.css", "/midi.mjs", "/midi-editor.mjs", "/midi.css"]) {
    const response = await fetch(origin + path, { method: "HEAD" });
    assert.equal(response.status, 200, path);
    assert.equal(await response.text(), "");
  }
  const post = (body, cookie = "", owner = "", site = origin) => fetch(origin + "/v1/mobile" +
    (body.action === "save" ? "/save" : ""), { method: "POST",
    headers: { "content-type": "application/json", origin: site, cookie, "x-pressure-owner": owner },
    body: JSON.stringify(body) });
  assert.equal((await post({ action: "list" })).status, 401);
  assert.equal((await post({ action: "request" }, "", "", "https://example.org")).status, 403);
  const login = async email => {
    await post({ action: "request", email });
    const response = await post({ action: "verify", email, code: codes.get(email) });
    const header = response.headers.get("set-cookie");
    assert.match(header, /Secure; HttpOnly; SameSite=Strict/);
    assert.deepEqual(await response.json(), {});
    const cookie = header.split(";")[0];
    const identity = await (await post({ action: "status" }, cookie)).json();
    assert.ok(identity.owner);
    return body => post(body, cookie, identity.owner);
  };
  const a = await login("one@example.org"), b = await login("two@example.org");
  const save = { action: "save", slot: 0, revision: "", name: "Private", tracks: [track] };
  const { revision } = await (await a(save)).json();
  assert.ok(revision);
  const stored = await db.collection("mixes").findOne({ revision });
  assert.equal(stored.tracks[0].audio._bsontype, "Binary");
  assert.equal(stored.tracks[0].audio.length(), wav.length);
  assertSameMix({ tracks: validate(stored).tracks }, { tracks: [track] });
  assertSameMix({ tracks: (await (await a({action:"load", slot:0})).json()).tracks }, { tracks: [track] });
  await db.collection("mixes").updateOne({ revision }, { $set: { "tracks.0.audio": track.audio } });
  assertSameMix({ tracks: (await (await a({action:"load", slot:0})).json()).tracks }, { tracks: [track] });
  assert.equal((await a(save)).status, 409);
  assert.equal((await b({ action: "load", slot: 0 })).status, 404);
  assert.equal((await b({ ...save, revision })).status, 409);
  assert.equal((await b({ action: "delete", slot: 0, revision })).status, 409);
  assert.deepEqual(await (await b({ action: "list" })).json(), []);
  assert.equal((await b(save)).status, 200);
  assert.equal((await a({ action: "load", slot: 0 })).headers.get("cache-control"), "no-store");
  assert.equal((await a({ action: "delete", slot: 0, revision })).status, 200);
  await a({ action: "logout" });
  assert.equal((await a(save)).status, 401);

  const browser = await chromium.launch({ channel: process.env.MOBILE_BROWSER || undefined });
  t.after(() => browser.close());
  const context = await browser.newContext({ isMobile: true, hasTouch: true, viewport: { width: 320, height: 700 } });
  const page = await context.newPage();
  page.setDefaultTimeout(20000);
  const errors = [];
  page.on("pageerror", e => errors.push(e.stack));
  page.on("console", e => { if (e.type() === "error" && !e.text().includes("401")) console.log(e.text()); });
  // Tap the real-time output just before the device, independently of WAV export.
  await page.addInitScript(() => {
    const connect = AudioNode.prototype.connect;
    AudioNode.prototype.connect = function(target, ...args) {
      if (this.context instanceof AudioContext && target === this.context.destination) {
        if (window.outputMeter?.context !== this.context) {
          window.outputMeter = this.context.createAnalyser();
          connect.call(window.outputMeter, target);
        }
        connect.call(this, window.outputMeter, ...args);
        return target;
      }
      return connect.call(this, target, ...args);
    };
    window.outputPeak = () => {
      const samples = new Float32Array(window.outputMeter.fftSize);
      window.outputMeter.getFloatTimeDomainData(samples);
      return Math.max(...samples.map(Math.abs));
    };
  });
  await page.goto(origin);
  await page.evaluate(() => navigator.serviceWorker.ready.then(() => true));
  const email = "phone@example.org";
  // The studio shows projects as tabs. Phones use the project list.
  const openMix = async (tab, name) => {
    await tab.waitForSelector("#desk:enabled");
    name ??= await tab.locator("#projects option:checked").textContent();
    if (await tab.isVisible("#phoneProjects")) await tab.click("#phoneProjects");
    if (await tab.isVisible("#open")) {
      await tab.selectOption("#projects", { label: name });
      await tab.click("#open");
    } else await tab.locator("#tabs button").getByText(name, { exact: true }).click();
  };
  const menu = async open => {
    if (await page.locator("#menu").evaluate(el => el.open) !== open) await page.click("#menu > summary");
  };
  const locked = async () => {
    for (const id of ["desk", "editor", "play", "wav", "copy", "undo"]) {
      assert.equal(await page.isVisible("#" + id), false, id);
    }
    for (const id of ["results", "now", "summary", "projects", "tracks", "account", "clock", "space", "tabs", "peak", "create", "laneLabels", "lanes", "ruler"]) {
      assert.equal(await page.textContent("#" + id), "", id);
    }
    for (const field of ["find", "title", "name", "newEmail", "addressCode", "resetCode", "newPassword"]) {
      assert.equal(await page.inputValue("#" + field), "", field);
    }
  };
  await page.waitForSelector("#send:enabled");
  await locked();
  await page.selectOption("#method", "signup");
  await page.fill("#email", email);
  await page.click("#send");
  await page.waitForSelector("#code");
  await page.fill("#code", codes.get(email));
  await page.click("#send");
  await page.waitForSelector("#desk");
  await page.waitForSelector("#firstMix[open]");
  assert.equal(await page.locator("#settings").evaluate(el => el.open), false);
  assert.ok(await page.isVisible("#firstMix p"));
  await page.waitForSelector("#startAgentTip");
  assert.equal(await page.isVisible("#startMasterTip"), false);
  if (process.env.PRESSURE_SHOTS) await page.screenshot({ path: join(process.env.PRESSURE_SHOTS, "phone-start.png") });
  assert.ok(await page.locator("#firstMix").evaluate(el => el.scrollWidth <= el.clientWidth));
  await page.click("#startStudio");
  assert.ok(await page.isVisible("#phoneHelp"));
  assert.ok(await page.isVisible("#add span:last-child"));
  await page.click("#phoneHelp");
  await page.click("#startPatternTip > summary");
  await page.click("#startPattern");
  await page.waitForSelector("#midi[open]");
  await page.keyboard.press("Escape");
  await menu(true);
  await page.click("#firstMix > summary");
  const picker = page.waitForEvent("filechooser");
  await page.click("#startImport");
  assert.ok((await picker).isMultiple());
  assert.equal(await page.locator("#menu").evaluate(el => el.open), false);
  await menu(true);
  await page.click("#firstMix > summary");
  await page.click("#startAgentTip > summary");
  await page.click("#startCreate");
  await page.waitForSelector('#create [data-id="brief"]');
  await page.click("#edit");
  await page.waitForSelector("#compose");
  if (process.env.PRESSURE_SHOTS) await page.screenshot({ path: join(process.env.PRESSURE_SHOTS, "phone-new.png") });
  await page.click("#patterns");
  await page.waitForSelector("#midi[open]");
  await page.keyboard.press("Escape");
  await page.waitForSelector("#midi", { state: "hidden" });
  await page.click("#compose");
  await page.click(".create-pages [data-id=assist]");
  if (process.env.PRESSURE_SHOTS) await page.screenshot({ path: join(process.env.PRESSURE_SHOTS, "phone-create.png") });
  await page.fill('#create [data-id="brief"]', "Private draft");
  await page.click("#edit");
  await page.click("#phoneHelp");
  if (!await page.isVisible("#startCreate")) await page.click("#startAgentTip > summary");
  await page.click("#startCreate");
  assert.equal(await page.inputValue('#create [data-id="brief"]'), "Private draft");
  await page.click(".create-pages [data-id=write]");
  await page.fill("[data-field=lyrics] textarea", "Draft one");
  await page.fill("[data-field=style] textarea", "House");
  await page.click(".song-options summary");
  await page.locator("[data-field=weirdness] input").fill("63");
  for (const kind of ["speech", "sound", "lyria", "video", "song"]) {
    await page.click(".create-kinds [data-kind=" + kind + "]");
    assert.equal(await page.inputValue("[data-id=mode]"), kind);
    assert.ok(await page.evaluate(() => document.querySelector("#workspace").scrollWidth <= document.querySelector("#workspace").clientWidth));
  }
  assert.equal(await page.inputValue("[data-field=lyrics] textarea"), "Draft one");
  assert.equal(await page.inputValue("[data-field=weirdness] input"), "63");
  await page.setViewportSize({ width:390, height:844 });
  await page.locator("#workspace").evaluate(el => el.scrollTop = 0);
  if (process.env.PRESSURE_SHOTS) await page.screenshot({ path: join(process.env.PRESSURE_SHOTS, "phone-song.png") });
  await page.click(".create-pages [data-id=assist]");
  assert.equal(await page.inputValue('#create [data-id="brief"]'), "Private draft");
  await page.setViewportSize({ width:320, height:700 });
  await page.click("#create .writer summary");
  await page.fill('#create [data-id="key"]', "fixture");
  await page.click("#edit");
  await menu(true);
  await page.click("#settings summary");
  await page.fill("#name", "Studio artist");
  await page.click("#profile button");
  await page.waitForSelector("text=Display name saved.");
  assert.match(await page.textContent("#account"), /Studio artist/);
  await page.keyboard.press("Escape");
  assert.equal(await page.isVisible("#title"), false);
  assert.equal(await page.isVisible("#editor"), true);
  await page.click("#fresh");
  await page.waitForSelector("#editor");
  assert.equal(await page.getAttribute("#edit", "aria-pressed"), "true");
  await page.setInputFiles("#files", { name: track.name, mimeType: "audio/wav", buffer: wav });
  await page.waitForSelector("article");
  assert.equal(await page.isVisible("#phoneHelp"), false);
  await page.click("#compose");
  await page.click(".create-pages [data-id=assist]");
  await page.fill('#create [data-id="brief"]', "");
  await menu(true);
  await page.click("#firstMix > summary");
  if (!await page.isVisible("#startCreate")) await page.click("#startAgentTip > summary");
  await page.click("#startCreate");
  await page.waitForSelector('#create [data-id="apply"]');
  assert.equal(await page.inputValue('#create [data-id="brief"]'), "mute 1");
  await page.click("#edit");
  assert.equal(await page.getAttribute("article .mute","aria-pressed"), "false");
  let throttled = false;
  const throttle = route => {
    if (!throttled && route.request().postDataJSON().action === "status") {
      throttled = true;
      return route.fulfill({status:429,contentType:"text/plain",body:"Too many requests"});
    }
    return route.continue();
  };
  await page.route("**/v1/mobile", throttle);
  await page.waitForSelector("text=Checking session again shortly.", { timeout:12000 });
  await page.waitForSelector("#desk:visible");
  await page.unroute("**/v1/mobile", throttle);
  assert.equal(await page.locator("article").count(), 1);
  for (const width of [320, 390, 768]) {
    await page.setViewportSize({ width, height: 700 });
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  }
  assert.equal(await page.isVisible("#edit"), true);
  assert.equal(await page.isVisible("#editor"), true);
  assert.equal(await page.isDisabled("#balance"), true);
  assert.equal(await page.isVisible("#stage"), true);
  await menu(true);
  assert.equal(await page.isDisabled("#copy"), true);
  await page.fill("#title", "Phone mix");
  await menu(false);
  await page.click("article .mute");
  await page.click("article .mute");
  await page.click("article .solo");
  await page.locator("article input").fill("50");
  await page.click("#save");
  await page.waitForSelector("text=Saved to your cloud.");
  await menu(true);
  await page.click("#firstMix > summary");
  await page.click("#startMasterTip > summary");
  assert.equal(await page.textContent("#startMaster"), "Play saved master");
  await page.click("#startMaster");
  await page.waitForSelector("#masterAudio[src]");
  await page.waitForFunction(() => document.querySelector("#masterAudio").readyState >= 1);
  assert.equal(await page.locator("#masterAudio").evaluate(el => el.duration > 0), true);
  await page.click("#masterPanel > summary");
  const cloudDownload = page.waitForEvent("download");
  await page.click("#nativeRender");
  const cloudFile = await cloudDownload;
  assert.equal(cloudFile.suggestedFilename(), "Pressure One - Cloud.wav");
  assert.ok((await readFile(await cloudFile.path())).equals(wav), "cloud download matches the saved WAV bytes");
  // Keep the original at one stem. Balance a two-stem copy on a phone.
  await page.setViewportSize({ width: 800, height: 390 });
  assert.equal(await page.isVisible("#stage"), true);
  await page.click("#edit");
  await page.setInputFiles("#files", { name: "second.wav", mimeType: "audio/wav", buffer: wav });
  await page.waitForSelector("article:nth-child(2)");
  const levels = () => page.locator("article input").evaluateAll(inputs => inputs.map(i => i.value));
  await page.locator("article input").last().fill("75");
  await page.locator("article").last().locator(".mute").click();
  await page.click("#balance");
  await page.waitForSelector("#undo:enabled");
  assert.deepEqual(await levels(), ["100", "100"]);
  await menu(true);
  await page.click("#copy");
  await page.waitForSelector("#now:text-is('Phone mix (copy)')");
  await page.waitForSelector("#desk:enabled");
  await menu(false);
  assert.equal(await page.inputValue("#projects"), "1");
  assert.deepEqual(await page.locator("#projects option").allTextContents(), ["Phone mix", "Phone mix (copy)"]);
  await page.click("#undo");
  await page.waitForSelector("#desk:enabled");
  assert.deepEqual(await levels(), ["50", "75"]);
  assert.equal(await page.isDisabled("#undo"), true);
  assert.equal(await page.textContent("#message"), "Unsaved changes");
  assert.equal(await page.locator("article").last().locator(".mute").getAttribute("aria-pressed"), "true");
  assert.equal(await page.locator("article").first().locator(".solo").getAttribute("aria-pressed"), "true");
  await page.click("#save");
  await page.waitForSelector("text=Saved to your cloud.");
  await page.reload();
  await openMix(page, "Phone mix (copy)");
  await page.waitForSelector("#now:text-is('Phone mix (copy)')");
  assert.equal(await page.isVisible("#editor"), true);
  assert.equal(await page.isEnabled("#play"), true);
  await page.click("#edit");
  assert.deepEqual(await levels(), ["50", "75"]);
  await page.setViewportSize({ width: 768, height: 900 });
  await page.click("#balance");
  await page.waitForSelector("#undo:enabled");
  await page.click("#undo");
  await page.waitForSelector("#desk:enabled");
  assert.deepEqual(await levels(), ["50", "75"]);
  assert.equal(await page.textContent("#message"), "");
  await page.reload();
  await openMix(page);
  await page.waitForSelector("article");
  assert.equal(await page.inputValue("#title"), "Phone mix");
  assert.equal(await page.inputValue("article input"), "50");
  assert.equal(await page.getAttribute("article .solo", "aria-pressed"), "true");
  await page.click("#play");
  await page.waitForSelector("text=Pause");
  await page.click("#play");
  // A blocked device must not leave the authenticated workspace disabled.
  for (const hang of [false, true]) {
    await page.evaluate(hang => {
      window.outputMeter.context.resume = () => hang ? new Promise(() => {}) : Promise.reject(Error());
    }, hang);
    await page.click("#play");
    await page.waitForSelector("#message:has-text('Audio unavailable')");
    await page.waitForSelector("#desk:enabled");
    assert.equal(await page.textContent("#play"), "Play");
    await page.evaluate(() => { delete window.outputMeter.context.resume; });
  }
  await page.locator("#seek").fill("2");
  const download = page.waitForEvent("download");
  await page.click("#wav");
  const chunks = [];
  for await (const chunk of await (await download).createReadStream()) chunks.push(chunk);
  const result = inspect(Buffer.concat(chunks));
  assert.equal(result.frames, 480000);
  assert.equal(result.view.getInt16(444, true), 2048);
  assert.deepEqual(await page.evaluate(async () => [localStorage.length, sessionStorage.length, (await caches.keys()).length]), [0, 0, 0]);
  await page.click("#play");
  await page.waitForSelector("text=Pause");
  await page.context().setOffline(true);
  // Offline hides and stops the mix but keeps it in this tab until the account is confirmed.
  await page.waitForSelector("#message:has-text('Offline.')");
  assert.equal(await page.isVisible("#desk"), false);
  assert.equal(await page.isVisible("#login"), false);
  assert.equal(await page.locator("article").count(), 1);
  assert.equal(await page.textContent("#play"), "Play");
  await page.context().setOffline(false);
  await page.waitForSelector("#desk:visible");
  assert.equal(await page.inputValue("#title"), "Phone mix");
  await page.reload();
  await openMix(page);
  await page.waitForSelector("article");
  await page.click("#play");
  await page.waitForSelector("text=Pause");
  // Expire a real session without removing the cookie or the database row.
  await db.collection("session").updateMany({}, { $set: { expiresAt: new Date(0) } });
  await page.waitForSelector("#login", { timeout: 12000 });
  await locked();
  assert.equal(await page.textContent("#play"), "Play");
  assert.equal(await page.locator("article").count(), 0);
  await page.fill("#email", email);
  await page.click("#send");
  await page.waitForSelector("#code");
  await page.fill("#code", codes.get(email));
  await page.click("#send");
  await openMix(page);
  await page.waitForSelector("article");
  await page.click("#play");
  await page.waitForSelector("text=Pause");
  await page.click("#out");
  await page.waitForSelector("text=Signed out.");
  await locked();
  assert.equal(await page.locator("article").count(), 0);
  assert.equal(await page.textContent("#play"), "Play");
  assert.equal((await page.context().cookies()).length, 0);
  const signedOutStatus = page.waitForResponse(response =>
    response.url() === origin + "/v1/mobile" && response.request().postDataJSON()?.action === "status");
  await page.reload();
  assert.equal((await signedOutStatus).status(), 401);
  await page.waitForSelector("#send:enabled");
  await locked();

  const signIn = async (tab, address) => {
    await tab.fill("#email", address);
    await tab.click("#send");
    await tab.waitForSelector("#code");
    await tab.fill("#code", codes.get(address));
    await tab.click("#send");
    await tab.waitForSelector("#desk");
  };
  await signIn(page, email);
  await openMix(page);
  await page.waitForSelector("article");
  const other = await page.context().newPage();
  await other.goto(origin);
  await openMix(other);
  await other.waitForSelector("#now:text-is('Phone mix')");
  // The other client saves a change. Refresh is read-only even with unsaved phone edits.
  await page.setViewportSize({ width:320, height:700 });
  await page.click("article .mute");
  await other.click("article .mute");
  await other.click("#save");
  await other.waitForSelector("text=Saved to your cloud.");
  await page.click("#phoneProjects");
  await page.focus("#refreshProjects");
  await page.keyboard.press("Enter");
  await page.waitForSelector("#message:has-text('changed elsewhere')");
  assert.equal(await page.getAttribute("article .mute","aria-pressed"), "true");
  assert.equal(await page.locator("#desk").evaluate(el => el.classList.contains("dirty")), true);
  assert.ok(await page.locator("#phonePicker").evaluate(el => el.scrollWidth <= el.clientWidth));
  await menu(false);
  await page.setViewportSize({ width:844, height:390 });
  await page.waitForSelector(".library #refreshProjects");
  await page.setViewportSize({ width:768, height:900 });
  await page.waitForSelector(".tabbar #refreshProjects");
  const newer = page.locator("#tabs button").getByText("Phone mix", { exact:true });
  page.once("dialog", d => d.dismiss());
  await newer.press("Enter");
  assert.equal(await page.locator("#desk").evaluate(el => el.classList.contains("dirty")), true);
  page.once("dialog", d => d.accept());
  await newer.press("Enter");
  await page.waitForSelector("#desk:enabled:not(.dirty)");
  assert.equal(await page.locator("#tabs [aria-current]").textContent(), "Phone mix");
  assert.equal(await page.getAttribute("article .mute","aria-pressed"), "true");
  await other.click("#out");
  await other.waitForSelector("text=Signed out.");
  await page.waitForSelector("#login");
  await locked();
  await signIn(other, "two@example.org");
  await openMix(other);
  await other.waitForSelector("#now:text-is('Private')");
  await page.reload();
  await page.waitForSelector("#desk");
  assert.deepEqual(await page.locator("#projects option").allTextContents(), ["Private"]);
  assert.equal(await page.locator("article").count(), 0);
  await openMix(page);
  await page.waitForSelector("#now:text-is('Private')");
  await other.close();

  rejectLogout = true;
  await page.click("#out");
  await page.waitForSelector("text=Workspace cleared. Remote sign-out unconfirmed.");
  rejectLogout = false;
  await locked();
  assert.deepEqual((await context.cookies()).map(c => c.name).sort(),
    ["__Host-pressure-logout", "__Host-pressure-mobile"]);
  const denied = await context.request.post(origin + "/v1/mobile", {
    headers: { origin }, data: { action: "status" },
  });
  assert.equal(denied.status(), 401);
  await page.reload();
  await page.waitForSelector("#send:enabled");
  await locked();
  await signIn(page, email);
  assert.deepEqual(await page.locator("#projects option").allTextContents(), ["Phone mix", "Phone mix (copy)"]);
  await openMix(page);
  await page.waitForSelector("article");
  await db.collection("session").deleteMany({});
  await page.click("#wav");
  await page.waitForSelector("#login");
  await locked();
  await signIn(page, email);
  await menu(true);
  await page.click("#settings summary");
  const renamed = "renamed@example.org";
  await page.fill("#newEmail", renamed);
  await page.click("#changeEmail");
  await page.waitForSelector("#addressCode");
  await page.fill("#addressCode", codes.get(email));
  await page.click("#changeEmail");
  await page.waitForSelector("text=Code from new email");
  await page.fill("#addressCode", codes.get(renamed));
  await page.click("#changeEmail");
  await page.waitForSelector("#account:has-text('renamed@example.org')");
  await page.click("#changePassword");
  await page.waitForSelector("#resetCode");
  await page.fill("#resetCode", codes.get(renamed));
  await page.fill("#newPassword", "fixture password one");
  await page.click("#changePassword");
  await page.waitForSelector("#password");
  await locked();
  await page.fill("#email", renamed);
  await page.fill("#password", "fixture password one");
  await page.click("#send");
  await page.waitForSelector("#desk");
  assert.deepEqual(await page.locator("#projects option").allTextContents(), ["Phone mix", "Phone mix (copy)"]);
  await page.click("#out");
  await page.waitForSelector("text=Signed out.");
  await page.selectOption("#method", "forgot");
  await page.fill("#email", renamed);
  await page.click("#send");
  await page.waitForSelector("#code");
  await page.fill("#code", codes.get(renamed));
  await page.fill("#password", "fixture password two");
  await page.click("#send");
  await page.waitForSelector("text=Password saved. Sign in again.");
  await page.fill("#email", renamed);
  await page.fill("#password", "fixture password one");
  await page.click("#send");
  await page.waitForSelector("#send:enabled");
  await locked();
  await page.fill("#password", "fixture password two");
  await page.click("#send");
  await page.waitForSelector("#desk");
  assert.match(await page.textContent("#account"), /Studio artist/);
  await openMix(page);
  await page.waitForSelector("#now:text-is('Phone mix')");
  await page.click("#fresh");
  await page.waitForSelector("#desk:enabled");
  if (process.env.FFMPEG) {
    const fixtures = [];
    for (const [name, codec, seconds, hz] of [
      ["Export.mp3", "libmp3lame", 180, 44100], ["Sample.wav", "pcm_s24le", 1, 48000], ["Lossless.flac","flac",1,48000],
    ]) {
      const path = join(dbpath, name);
      execFileSync(process.env.FFMPEG, ["-v", "error", "-f", "lavfi", "-i",
        "sine=frequency=440:duration=" + seconds + ":sample_rate=" + hz,
        "-ac", "2", "-c:a", codec, path], { windowsHide: true });
      fixtures.push({ name, mimeType: name.endsWith("mp3") ? "audio/mpeg" : name.endsWith("flac") ? "audio/flac" : "audio/wav",
        buffer: await readFile(path) });
    }
    await page.setInputFiles("#files", [fixtures[1], { ...fixtures[0], buffer: fixtures[0].buffer.subarray(0, -1) }]);
    await page.waitForSelector("#message:has-text('complete MP3')");
    assert.equal(await page.locator("#tracks article").count(), 0);
    await page.setInputFiles("#files", fixtures);
    await page.waitForSelector("#tracks article:nth-child(2)");
    await menu(true);
    await page.fill("#title", "Codec test");
    await page.click("#masterPanel > summary");
    await page.selectOption("#effectType","utility");
    await page.click("#addEffect");
    await page.fill("#inserts input[type=number] >> nth=0","-3");
    await page.click("#masterPanel > summary");
    await menu(false);
    await page.click("#save");
    await page.waitForSelector("text=Saved to your cloud.");
    await page.click("#fresh");
    await page.waitForSelector("#desk:enabled");
    await openMix(page, "Codec test");
    await page.waitForSelector("#tracks article:nth-child(2)");
    assert.deepEqual(await page.locator("article strong").allTextContents(), ["Export", "Sample", "Lossless"]);
    await menu(true);
    await page.click("#masterPanel > summary");
    await page.click("#inserts summary");
    assert.equal(await page.locator("#inserts input[type=number]").first().inputValue(),"-3");
    await menu(false);
    // Audition the short FLAC on its own, then seek beyond it into the MP3.
    const solo = page.locator("article .solo").last();
    await solo.click();
    await page.click("#play");
    await page.waitForSelector("#play:text-is('Pause')");
    await page.waitForFunction(() => window.outputPeak() > .08);
    await page.waitForFunction(() => parseFloat(document.querySelector("article:last-child .signal").style.getPropertyValue("--peak")) > 0);
    assert.equal(await page.locator("article:first-child .signal").first().evaluate(el => el.style.getPropertyValue("--peak")), "0%");
    // Main meters the summed output that reaches the device.
    await page.waitForFunction(() => parseFloat(document.querySelector("#main .signal").style.getPropertyValue("--peak")) > 0);
    assert.match(await page.textContent("#peak"), /^−\d+\.\d$/);
    await page.waitForFunction(() => Number(document.querySelector("#seek").value) > 1.2 && window.outputPeak() < .001);
    await page.click("#play");
    await solo.click();
    await page.locator("#seek").fill("120");
    await page.click("#play");
    await page.waitForFunction(() => Number(document.querySelector("#seek").value) > 120.2);
    await page.waitForFunction(() => window.outputPeak() > .08);
    await page.evaluate(() => window.outputMeter.context.suspend());
    await page.waitForSelector("#play:text-is('Play')", { timeout: 3000 });
    const stopped = Number(await page.inputValue("#seek"));
    assert.ok(stopped >= 120.2);
    await page.evaluate(() => window.outputMeter.context.resume());
    await page.waitForFunction(() => window.outputPeak() < .001);
    assert.equal(Number(await page.inputValue("#seek")), stopped);
    await page.evaluate(() => window.outputMeter.context.suspend());
    await page.click("#play");
    await page.waitForFunction(t => Number(document.querySelector("#seek").value) > t + .2 &&
      window.outputPeak() > .08, stopped);
    const mute = page.locator("article .mute").first();
    await mute.click();
    await page.waitForFunction(() => window.outputPeak() < .001);
    await mute.click();
    await page.waitForFunction(() => window.outputPeak() > .08);
    await page.click("#play");
    const exported = page.waitForEvent("download");
    await page.click("#wav");
    const chunks = [];
    for await (const chunk of await (await exported).createReadStream()) chunks.push(chunk);
    const rendered = inspect(Buffer.concat(chunks));
    assert.ok(Math.abs(rendered.frames / 48000 - 180) < .1);
    const peak = second => {
      let max = 0;
      for (let i = second * 48000; i < second * 48000 + 4800; i++)
        max = Math.max(max, Math.abs(rendered.view.getInt16(44 + 4 * i, true)));
      return max;
    };
    assert.ok(peak(120) > 2000);
    assert.ok(peak(0) > 4500);
    await page.click("#fresh");
    await page.waitForSelector("#desk:enabled");
  }
  const stems = ["Kick", "Percussion", "Chords", "Atmosphere"].map((name, index) => {
    const length = 48000 * (10 - index);
    const samples = Float32Array.from({ length }, (_, i) =>
      Math.sin(i * .027 * (index + 1)) * Math.exp(-(i % (13000 + index * 1700)) / (2200 + index * 1800)));
    return { name: name + ".wav", mimeType: "audio/wav",
      buffer: Buffer.from(encode({ sampleRate: 48000, length, getChannelData: () => samples })) };
  });
  await page.setInputFiles("#files", stems);
  await page.waitForSelector("#tracks article:nth-child(4)");
  await menu(true);
  await page.fill("#title", "Night Lines");
  await menu(false);
  await page.click("#save");
  await page.waitForSelector("text=Saved to your cloud.");
  await page.reload();
  await openMix(page, "Night Lines");
  await page.waitForSelector("#now:text-is('Night Lines')");
  const shot = async (width, height, label) => {
    await page.setViewportSize({ width, height });
    await page.evaluate(() => window.scrollTo(0, 0));
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    if (process.env.PRESSURE_SHOTS) await page.screenshot({ path: join(process.env.PRESSURE_SHOTS, label + ".png") });
  };
  await shot(1440, 900, "desktop-studio");
  // The studio shows the timeline and mixer together and fills the viewport.
  const fits = () => page.evaluate(() => {
    const box = id => document.getElementById(id).getBoundingClientRect();
    return document.documentElement.scrollHeight <= innerHeight && box("stage").height > 120 &&
      box("arrangement").bottom <= box("editor").top + 1 &&
      box("editor").bottom <= document.querySelector(".status").getBoundingClientRect().top + 1;
  });
  assert.ok(await fits());
  // Every bar and track control uses one of two shared heights, as on the desktop.
  const heights = () => page.evaluate(() => {
    const seen = selector => [...new Set([...document.querySelectorAll(selector)]
      .filter(el => el.checkVisibility()).map(el => Math.round(el.getBoundingClientRect().height)))];
    return [seen(".session button,.tabbar button,.transport button,nav button,#sidebar"),
      seen(".clipTools button,.clipInfo :is(button,select,input),.tools button,#laneLabels button,#tracks button,#add")];
  });
  const [bars, switches] = await heights();
  assert.equal(bars.length, 1, String(bars));
  assert.equal(switches.length, 1, String(switches));
  assert.ok(await page.evaluate(() => {
    const box = selector => document.querySelector(selector).getBoundingClientRect();
    const transport = box(".console");
    return box(".heads").left >= box("#stage").right - 1 && box("#main").left >= box("#tracks").right - 1 &&
      Math.abs((transport.left + transport.right - innerWidth) / 2) < 2;
  }));
  // The header and channel strip control the same level.
  await page.locator("#laneLabels input").nth(1).fill("50");
  assert.equal(await page.locator("#tracks input").nth(1).inputValue(), "50");
  assert.equal(await page.locator("#tracks output").nth(1).textContent(), "−6.0");
  await page.locator("#laneLabels input").nth(1).dblclick();
  assert.equal(await page.locator("#tracks input").nth(1).inputValue(), "100");
  await page.focus("#stage");
  await page.keyboard.press("ArrowDown");
  assert.equal(await page.inputValue("#clipList"), "2,0");
  assert.equal(await page.locator("#tracks article.selected").getAttribute("aria-label"), "Chords.wav");
  await page.keyboard.press("ArrowUp");
  await page.click("#play");
  await page.waitForSelector("#play.running");
  await page.waitForFunction(() => Number(document.querySelector("#seek").value) > .2);
  await shot(1440, 900, "desktop-playing");
  await page.click("#stop");
  assert.equal(await page.textContent("#play"), "Play");
  assert.equal(await page.inputValue("#seek"), "0");
  await page.click("#sidebar");
  assert.equal(await page.isVisible("#find"), false);
  assert.equal(await page.getAttribute("#sidebar", "aria-expanded"), "false");
  await page.keyboard.press("Control+k");
  assert.equal(await page.evaluate(() => document.activeElement.id), "find");
  await page.fill("#find", "night lines");
  await page.click("#results button");
  await page.waitForSelector("#desk:enabled");
  await page.fill("#find", "percussion");
  await page.click('[data-scope="Clips"]');
  await page.click("#results button");
  await page.waitForSelector("#stage");
  assert.equal(await page.inputValue("#clipList"), "1,0");
  await page.fill("#find", "");
  await page.click('[data-scope="All"]');
  // The compact prompt keeps model requests in the dock with their cost notes.
  assert.equal(await page.isVisible('#create [data-id="ask"]'), false);
  assert.equal(await page.isVisible('#create [data-id="fill"]'), false);
  await page.fill('#create [data-id="brief"]', "track 1 80%, mute 2");
  await page.press('#create [data-id="brief"]', "Enter");
  await page.click('#create [data-id="apply"]');
  await page.waitForSelector("#desk:enabled");
  assert.equal(await page.locator("#tracks input").first().inputValue(), "80");
  assert.equal(await page.locator("#tracks .mute").nth(1).getAttribute("aria-pressed"), "true");
  await page.click('#create [data-id="revert"]');
  await page.waitForSelector("#desk:enabled");
  assert.equal(await page.locator("#tracks input").first().inputValue(), "100");
  await page.click("#agentMore");
  assert.equal(await page.isVisible('#create [data-id="ask"]'), true);
  await shot(1440, 900, "desktop-agent");
  await page.click("#compose");
  assert.equal(await page.isVisible('#create [data-id="ask"]'), false);
  await shot(1280, 800, "laptop-studio");
  await shot(1024, 768, "tablet-studio");
  assert.ok(await fits());
  assert.ok(await page.evaluate(() => [...document.querySelectorAll("#laneLabels output")].every(el =>
    el.getBoundingClientRect().left >= document.querySelector("#stage").getBoundingClientRect().right)));
  await shot(390, 844, "phone-stems");
  assert.equal(await page.isVisible(".phone-brand"), true);
  await page.click("#phoneProjects");
  assert.equal(await page.isVisible("#projects"), true);
  await menu(false);
  const wave = await page.locator("#tracks canvas").first().boundingBox();
  await page.touchscreen.tap(wave.x + wave.width / 2, wave.y + 12);
  assert.ok(Math.abs(Number(await page.inputValue("#seek")) - 5) < .05);
  const mute = page.locator("#tracks .mute").first();
  const initialMute = await mute.getAttribute("aria-pressed");
  await mute.click();
  await page.waitForSelector("#desk:enabled");
  assert.notEqual(await mute.getAttribute("aria-pressed"), initialMute);
  await mute.click();
  await page.waitForSelector("#desk:enabled");
  await page.click("#rewind");
  await page.locator("#workspace").evaluate(el => el.scrollTop = el.scrollHeight);
  assert.ok(await page.evaluate(() => ["#play", "#save", "#compose"].every(selector => {
    const rect = document.querySelector(selector).getBoundingClientRect();
    return rect.top >= 0 && rect.bottom <= innerHeight;
  })));
  await page.locator("#workspace").evaluate(el => el.scrollTop = 0);
  assert.equal(await page.isVisible("#tracks input"), false);
  assert.equal(await page.textContent("#mixView"), "Stems");
  await page.click("#browser summary");
  await page.fill("#find", "chords");
  await page.click('[data-scope="Tracks"]');
  await page.click("#results button");
  assert.equal(await page.evaluate(() => document.activeElement.getAttribute("aria-label")), "Chords.wav");
  assert.equal(await page.isVisible("#arrange"), false);
  await shot(844, 390, "phone-mixer");
  await page.waitForSelector("#tracks input");
  assert.equal(await page.textContent("#mixView"), "Mixer");
  await page.click("#arrange");
  await page.waitForSelector("#stage");
  const stage = await page.locator("#stage").boundingBox();
  await page.touchscreen.tap(stage.x + stage.width * .4, stage.y + 42);
  assert.ok(Math.abs(Number(await page.inputValue("#seek")) - 4) < .05);
  await shot(568, 320, "compact-arrange");
  assert.ok(await page.evaluate(() =>
    document.querySelector("#save").getBoundingClientRect().right <=
    document.querySelector("#earlier").getBoundingClientRect().left));
  await shot(844, 390, "phone-arrange");
  await page.click("#inward");
  assert.equal(await page.textContent("#scale"), "2\u00d7");
  await page.click("#later");
  await page.click("#earlier");
  await page.locator("#laneLabels .mute").first().click();
  await page.waitForSelector("#desk:enabled");
  assert.equal(await page.locator("#tracks .mute").first().getAttribute("aria-pressed"), "true");
  await page.locator("#laneLabels .mute").first().click();
  await page.waitForSelector("#desk:enabled");
  await page.click("#outward");
  await shot(820, 1180, "ipad-arrange");
  await page.waitForSelector("#tracks input");
  assert.equal(await page.isVisible("#stage"), true);
  assert.equal(await page.isVisible("#tracks input"), true);
  assert.ok(await fits());
  await shot(1180, 820, "ipad-wide");
  assert.ok(await fits());
  await page.click("#edit");
  assert.equal(await page.isVisible("#editor"), false);
  assert.equal(await page.isVisible("#stage"), true);
  await shot(820, 1180, "ipad-timeline");
  await page.click("#edit");
  await page.click("#play");
  await page.waitForSelector("text=Pause");
  await page.waitForFunction(() => parseFloat(document.querySelector("#needle").style.left) > 33);
  await page.setViewportSize({width: 390, height: 844});
  await page.waitForSelector("#editor");
  assert.equal(await page.isVisible("#arrangement"), false);
  assert.equal(await page.textContent("#play"), "Pause");
  await page.click("#play");
  await page.click("#compose");
  await page.click(".create-pages [data-id=assist]");
  await page.click(".sampler summary");
  await page.selectOption("#sampleSource", "0,0");
  await page.click("#renderPattern");
  await page.waitForSelector("#patternStatus:has-text('Select steps')");
  await page.click("#steps button:nth-child(5)");
  await page.click("#steps button:nth-child(9)");
  assert.equal(await page.textContent("#patternStatus"), "");
  await page.setViewportSize({width:1440,height:900});
  await page.waitForSelector("#sidebar");
  // Rotating from a phone keeps the open agent panel usable.
  await page.waitForSelector("#create .sampler #steps");
  await page.fill("#find", "");
  await page.click('[data-scope="All"]');
  await page.locator("#create").evaluate(el => el.scrollTop = 0);
  await shot(1440, 900, "step-sampler");
  const saved = page.waitForRequest(r => r.url().endsWith("/v1/mobile/save"));
  await page.click("#renderPattern");
  await page.waitForSelector("#tracks article:nth-child(5)");
  await page.click("#save");
  await page.waitForSelector("text=Saved to your cloud.");
  const pattern = (await saved).postDataJSON().tracks.at(-1);
  const pcm = inspect(Buffer.from(pattern.audio, "base64"));
  assert.equal(pcm.frames, 96000);
  for (const frame of [0, 23999, 47999]) assert.equal(pcm.view.getInt16(44 + 4 * frame, true), 0);
  for (const frame of [24010, 48010]) assert.ok(pcm.view.getInt16(44 + 4 * frame, true) > 1000);
  await page.reload();
  await openMix(page, "Night Lines");
  await page.waitForSelector("#laneLabels strong:has-text('pattern')");
  // A MIDI note in a standard format-0 file. Exercise the real file input,
  // web mix persistence and restoration rather than the editor in isolation.
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.fill("#projectTempo", "128");
  await page.press("#projectTempo", "Tab");
  await page.setInputFiles("#files", {name:"Pulse.mid", mimeType:"audio/midi",
    buffer:Buffer.from("4d546864000000060000000100604d54726b0000000c00903c6060803c0000ff2f00","hex")});
  const midi = page.locator("#midi");
  await midi.locator('[data-midi="status"]').filter({hasText:/Imported 1 note/}).waitFor();
  await midi.locator('[data-midi="render"]').click();
  await page.waitForSelector("#tracks article:nth-child(6)", {state:"attached"});
  await midi.locator('[data-midi="close"]').click();
  await page.getByRole("button", {name:"Add delay return"}).click();
  await page.locator("#returns .sends input").last().fill("35");
  await page.click("#mainFx");
  await page.selectOption("#effectType","lfo");
  await page.click("#addEffect");
  await page.getByLabel("Modulate · linked Utility").selectOption("width");
  await page.selectOption("#effectType","match-eq");
  await page.click("#addEffect");
  await page.selectOption("#inserts [data-reference]","2");
  await page.selectOption("#effectType","airlift");
  await page.click("#addEffect");
  await menu(false);
  await page.click("#save");
  await page.waitForSelector("text=Saved to your cloud.");
  await page.reload();
  await openMix(page, "Night Lines");
  await page.waitForSelector("#tracks article:nth-child(6)", {state:"attached"});
  assert.equal(await page.inputValue("#projectTempo"), "128");
  assert.equal(await page.locator("#returns .sends input").last().inputValue(), "35");
  assert.match(await page.textContent("#inserts"), /AirLift FX/);
  assert.equal(await page.inputValue("#inserts [data-reference]"),"2");
  assert.equal(await page.getByLabel("Modulate · linked Utility").inputValue(),"width");
  await page.click("#patterns");
  await midi.locator('[data-midi="pattern"]').selectOption("5");
  await midi.locator('[data-midi="render"]').filter({hasText:"Update track"}).waitFor();
  await midi.locator('[data-midi="close"]').click();
  await page.fill("#find", "kick");
  await page.click("#out");
  await page.waitForSelector("text=Signed out.");
  await locked();
  assert.equal(await page.locator("#lanes canvas").count(), 0);
  assert.deepEqual(errors, []);
});

test("mobile controls have unique IDs across provider panels", async () => {
  const html = await readFile(new URL("../site/mobile/index.html", import.meta.url), "utf8");
  const ids = Array.from(html.matchAll(/\bid="([^"]+)"/g), m => m[1]);
  assert.ok(ids.length > 10);
  assert.equal(ids.length, new Set(ids).size);
});
