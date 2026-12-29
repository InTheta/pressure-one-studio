// SPDX-License-Identifier: GPL-3.0-or-later
// Unsaved work must survive interruptions, and only for the same account. Everything here is
// local: the real account server and page, an in-memory project store and synthetic audio.
import test from "node:test";
import assert from "node:assert/strict";
import { once } from "node:events";
import { accountServer } from "./server.mjs";
import { port } from "./mongo-fixture.mjs";
import { encode } from "../site/mobile/wav.mjs";

const skip = !process.env.PLAYWRIGHT_MODULE;
const wav = { name: "take.wav", mimeType: "audio/wav", buffer: Buffer.from(encode({
  length: 48000, sampleRate: 48000, getChannelData: () => new Float32Array(48000).fill(.1) })) };

function store() {
  const rows = new Map();
  const found = q => { const row = rows.get(q._id); return row?.owner === q.owner && (q.revision === undefined || q.revision === row.revision) ? row : null; };
  return { rows,
    find: q => { const cursor = { sort: () => cursor, toArray: async () => [...rows.values()].filter(r => r.owner === q.owner)
      .sort((a, b) => a.slot - b.slot).map(({ name, slot, revision }) => ({ name, slot, revision })) }; return cursor; },
    findOne: async q => { const row = found(q); if (!row) return null; const { _id, owner, ...rest } = row; return { ...rest, tracks: rest.tracks.map(t => ({ ...t })) }; },
    insertOne: async row => { if (rows.has(row._id)) throw Object.assign(Error(), { code: 11000 }); rows.set(row._id, row); },
    replaceOne: async (q, row) => { if (!found(q)) return { matchedCount: 0 }; rows.set(q._id, row); return { matchedCount: 1 }; },
  };
}

async function studio(t) {
  const { chromium } = await import(process.env.PLAYWRIGHT_MODULE);
  const projects = store(), session = { owner: "alice", nativeRender: true };
  const number = await port(), origin = "http://localhost:" + number;
  const handle = async b => b.action === "status" && session.owner
    ? { owner: session.owner, email: session.owner + "@example.test", expires: Date.now() + 3600000 } : { error: "expired" };
  const server = accountServer(handle, projects, origin, undefined, undefined, { allowed: async () => session.nativeRender });
  server.prependListener("request", req => { req.headers["cf-connecting-ip"] = "192.0.2.1"; });
  server.listen(number, "localhost");
  await once(server, "listening");
  const browser = await chromium.launch();
  t.after(async () => { await browser.close(); server.closeAllConnections(); server.close(); });
  const context = await browser.newContext({ serviceWorkers: "block", viewport: { width: 1440, height: 900 } });
  const open = async () => {
    const page = await context.newPage();
    page.setDefaultTimeout(15000);
    page.errors = [];
    page.on("pageerror", e => page.errors.push(e.message));
    await page.goto(origin);
    await page.waitForSelector("#desk:enabled");
    return page;
  };
  const page = await open();
  const menu = async (tab, show) => {
    if (await tab.locator("#menu").evaluate(el => el.open) !== show) await tab.click("#menu > summary");
  };
  const add = async (tab, title) => {
    await tab.setInputFiles("#files", [wav]);
    await tab.waitForSelector("#tracks article");
    await tab.waitForSelector("#desk:enabled");
    await menu(tab, true);
    await tab.fill("#title", title);
    await menu(tab, false);
  };
  const intact = async (tab, title) => {
    await tab.waitForSelector("#desk:enabled");
    assert.equal(await tab.isVisible("#login"), false);
    assert.equal(await tab.locator("#tracks article").count(), 1);
    assert.equal(await tab.inputValue("#title"), title);
  };
  const cleared = async tab => {
    await tab.waitForSelector("#login");
    assert.equal(await tab.isVisible("#desk"), false);
    assert.equal(await tab.locator("#tracks article").count(), 0);
    assert.equal(await tab.inputValue("#title"), "");
  };
  const row = (slot, name, owner = "alice") => projects.rows.set(owner + "/" + slot,
    { _id: owner + "/" + slot, owner, slot, name, revision: "elsewhere-" + slot, tracks: [] });
  return { page, open, projects, session, context, menu, add, intact, cleared, row };
}
const message = (page, text) => page.waitForFunction(text => document.querySelector("#message").textContent.includes(text), text);

test("unsaved work survives failed saves and lost connections without repeating a save", { skip }, async t => {
  const { page, projects, context, menu, add, intact } = await studio(t);
  await add(page, "Night");
  let sends = 0;
  const reject = route => { sends++; return route.fulfill({ status: 503, json: {} }); };
  await page.route("**/v1/mobile/save", reject);
  await page.click("#save");
  await message(page, "Save not confirmed");
  await intact(page, "Night");
  assert.equal(sends, 1);
  assert.equal(projects.rows.size, 0);
  await page.unroute("**/v1/mobile/save", reject);

  // The server stores the mix, but its reply never arrives.
  const lose = async route => { sends++; await route.fetch(); return route.abort(); };
  await page.route("**/v1/mobile/save", lose);
  await page.click("#save");
  await message(page, "Saved to your cloud.");
  assert.equal(sends, 2);
  assert.equal(projects.rows.size, 1);
  await intact(page, "Night");
  // The recovered revision is current, including after an update with a lost reply.
  await page.locator("#tracks input").fill("50");
  await page.click("#save");
  await message(page, "Saved to your cloud.");
  await page.unroute("**/v1/mobile/save", lose);
  await page.locator("#tracks input").fill("60");
  await page.click("#save");
  await message(page, "Saved to your cloud.");
  assert.equal(projects.rows.size, 1);
  assert.equal(projects.rows.get("alice/0").tracks[0].gain, .6);

  // While the reply is lost another client replaces the mix. Never claim it was saved.
  await page.locator("#tracks input").fill("70");
  const replaced = route => { Object.assign(projects.rows.get("alice/0"), { revision: "other", name: "Other" }); return route.abort(); };
  await page.route("**/v1/mobile/save", replaced);
  await page.click("#save");
  await message(page, "Save not confirmed");
  await page.unroute("**/v1/mobile/save", replaced);
  await page.click("#save");
  await message(page, "Use Save a copy");
  await menu(page, true);
  await page.click("#copy");
  await message(page, "Saved to your cloud.");
  assert.equal(projects.rows.get("alice/0").name, "Other");
  assert.equal(projects.rows.get("alice/1").tracks[0].gain, .7);
  await menu(page, false);

  await page.locator("#tracks input").fill("80");
  await context.setOffline(true);
  await message(page, "Offline.");
  assert.equal(await page.isVisible("#desk"), false);
  assert.equal(await page.isVisible("#login"), false);
  await context.setOffline(false);
  await intact(page, "Night (copy)");
  assert.equal(await page.locator("#tracks input").inputValue(), "80");
  assert.equal(await page.textContent("#message"), "Unsaved changes");

  // A failed background check retries, with the workspace hidden meanwhile.
  let failed = 0;
  const check = route => route.request().postDataJSON().action === "status" && !failed++
    ? route.fulfill({ status: 503, json: {} }) : route.continue();
  await page.route("**/v1/mobile", check);
  await message(page, "Checking session again shortly.");
  assert.equal(await page.isVisible("#desk"), false);
  await intact(page, "Night (copy)");
  assert.deepEqual(page.errors, []);
});

test("only the same account gets its unsaved work back", { skip }, async t => {
  const { page, open, session, context, add, intact, cleared } = await studio(t);
  await add(page, "Private");
  const other = await open();
  const announce = () => other.evaluate(() => new BroadcastChannel("pressure-session").postMessage("changed"));
  await announce();
  await message(page, "Unsaved changes");
  await intact(page, "Private");

  // Safari keeps the page after leaving. It stays hidden until the account is confirmed.
  await page.evaluate(() => window.dispatchEvent(new PageTransitionEvent("pagehide", { persisted: true })));
  assert.equal(await page.isVisible("#desk"), false);
  await page.evaluate(() => window.dispatchEvent(new PageTransitionEvent("pageshow", { persisted: true })));
  await intact(page, "Private");

  await context.setOffline(true);
  await message(page, "Offline.");
  session.owner = "bob";
  await context.setOffline(false);
  await cleared(page);
  assert.equal(await page.textContent("#account"), "");

  await page.reload();
  await page.waitForSelector("#desk:enabled");
  await add(page, "Bob");
  session.owner = undefined;
  await announce();
  await cleared(page);
  assert.deepEqual(page.errors, []);
});

test("leaving with unsaved work asks first, and only then", { skip }, async t => {
  const { page, add, intact } = await studio(t);
  const dialogs = [];
  page.on("dialog", d => { dialogs.push(d.type()); return d.dismiss(); });
  await add(page, "Draft");
  await page.evaluate(() => { location.href = "/?login=failed"; });
  await page.waitForFunction(() => true);
  await intact(page, "Draft");
  assert.deepEqual(dialogs, ["beforeunload"]);
  await page.click("#save");
  await message(page, "Saved to your cloud.");
  await page.reload();
  await page.waitForSelector("#desk:enabled");
  assert.equal(dialogs.length, 1);
});

test("a new mix finds a free slot after another device used the first", { skip }, async t => {
  const { page, projects, add, intact, row } = await studio(t);
  await add(page, "Mine");
  row(0, "From desktop");
  await page.click("#save");
  await message(page, "Saved to your cloud.");
  assert.equal(projects.rows.get("alice/0").name, "From desktop");
  assert.equal(projects.rows.get("alice/1").name, "Mine");
  assert.equal(projects.rows.size, 2);
  assert.equal(await page.inputValue("#projects"), "1");

  await page.click("#fresh");
  await page.waitForSelector("#desk:enabled");
  await add(page, "Late");
  for (let slot = 2; slot < 8; slot++) row(slot, "Other " + slot);
  await page.click("#save");
  await message(page, "Eight mixes saved.");
  await intact(page, "Late");
  assert.equal(projects.rows.size, 8);
  // Deleting a mix elsewhere is enough. This tab does not need a reload.
  projects.rows.delete("alice/5");
  await page.click("#save");
  await message(page, "Saved to your cloud.");
  assert.equal(projects.rows.get("alice/5").name, "Late");
  assert.deepEqual(page.errors, []);
});

test("a local WAV says when it leaves out active mastering", { skip }, async t => {
  const { page, session, menu, add } = await studio(t);
  await add(page, "Master");
  const exported = async () => {
    const download = page.waitForEvent("download");
    await page.click("#wav");
    await download;
    await page.waitForSelector("#desk:enabled");
    return page.textContent("#message");
  };
  assert.doesNotMatch(await exported(), /mastering/);
  await menu(page, true);
  await page.click("#masterPanel > summary");
  await page.click("#addEffect");
  await menu(page, false);
  assert.match(await exported(), /^Exported without mastering\. .*Export saved mix/);
  await menu(page, true);
  await page.click("#inserts button:text-is('Bypass')");
  await menu(page, false);
  assert.doesNotMatch(await exported(), /mastering/);
  await menu(page, true);
  await page.check("#masterMax");
  await menu(page, false);
  session.nativeRender = false;
  assert.equal(await exported(), "Exported without mastering.");
});
