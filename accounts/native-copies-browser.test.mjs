// SPDX-License-Identifier: GPL-3.0-or-later
import test from "node:test";
import assert from "node:assert/strict";
import { once } from "node:events";
import { readFile } from "node:fs/promises";
import { accountServer } from "./server.mjs";
import { desktopStorage } from "./desktop.mjs";
import { port, isolatedMongo } from "./mongo-fixture.mjs";
import { inspectCopy } from "../site/mobile/native-copies.mjs";

function copy(length = 128) {
  const project = {
    transport:{tempo_bpm:128}, tracks:[{id:1,name:"<img src=bad> Keys",channel:1,notes:true}],
    channels:[{id:1,devices:[{state:"opaque"},{state:"ignore"}]}],
    contents:[{id:10,lanes:[{notes:[{time:0,key:60}]}]}],
    arrangement:{lanes:[{track:1,clips:[{start:4,length:2,content:10},{start:9,length:3,content:10}]}]},
  };
  const block = data => {
    const size = Buffer.alloc(4);
    size.writeUInt32LE(data.length);
    return Buffer.concat([size,data]);
  };
  const audio = Buffer.alloc(length);
  audio.write("RIFF");
  audio.write("WAVE",8);
  return Buffer.concat([Buffer.from("P1COPY1\n"),block(Buffer.from(JSON.stringify({format:"suhina",version:19,project}))),
    Buffer.from([1]),block(audio)]);
}

test("desktop preview reads clip positions, MIDI, devices and sample blocks without device execution", () => {
  const input = copy();
  const info = inspectCopy(input);
  assert.deepEqual([info.tempo,info.end,info.total,info.notes,info.devices,info.samples],[128,12,2,1,2,"1 WAV"]);
  assert.equal(info.rows[0].clips[1].start,9);
  for (const bad of [input.subarray(0,7),input.subarray(1),input.subarray(0,-1),Buffer.concat([input,Buffer.of(2)])])
    assert.throws(() => inspectCopy(bad));
});

test("MP3 padding follows the native 4096-byte limit, including a 32 kHz sample", () => {
  for (const padding of [0,360,4096,4097]) {
    const bytes = copy(padding + 48);
    const start = bytes.length - padding - 48;
    bytes[start - 5] = 2;
    bytes.fill(0,start);
    bytes.set([255,251,152,0],start + padding);
    if (padding > 4096) assert.throws(() => inspectCopy(bytes));
    else assert.equal(inspectCopy(bytes).samples,"1 MP3");
  }
});

test("private desktop archive upload, verified read-only timeline and download across phone and tablet",
  { skip:!process.env.MONGOD || !process.env.PLAYWRIGHT_MODULE }, async t => {
    const {chromium} = await import(process.env.PLAYWRIGHT_MODULE);
    const {db} = await isolatedMongo(t);
    const number = await port(), origin = "http://127.0.0.1:" + number;
    let expired = false;
    const handle = async b => b.action === "request" ? {} : b.action === "verify" ? {token:"private-fixture"} :
      b.action === "status" && !expired && b.token === "private-fixture"
      ? {owner:"alice",email:"alice@example.invalid",expires:Date.now()+3600000} : {error:"expired"};
    const server = accountServer(handle,db.collection("mixes"),origin,undefined,await desktopStorage(db));
    const uploads = [];
    server.prependListener("request", req => {
      req.headers["cf-connecting-ip"] = "192.0.2.1";
      if (req.method === "PUT") uploads.push(Number(req.headers["content-length"]));
    });
    server.listen(number,"127.0.0.1");
    await once(server,"listening");
    t.after(() => { server.closeAllConnections(); server.close(); });
    const browser = await chromium.launch();
    t.after(() => browser.close());
    const context = await browser.newContext({serviceWorkers:"block",hasTouch:true,isMobile:true,viewport:{width:320,height:700}});
    const page = await context.newPage(), errors = [];
    page.setDefaultTimeout(10000);
    page.on("pageerror", e => errors.push(e.message));
    await page.goto(origin);
    await page.fill("#email","alice@example.invalid");
    await page.click("#send");
    await page.fill("#code","12345678");
    await page.click("#send");
    await page.click("#phoneProjects");
    await page.click("#nativeCopies summary");
    const notice = value => page.waitForFunction(text => document.querySelector("#nativeNotice").textContent.includes(text),value);
    await notice("Save a cloud copy");
    const upload = async buffer => {
      await page.setInputFiles("#nativeFile",{name:"Private.p1copy",mimeType:"application/octet-stream",buffer});
      await page.click("#nativeUpload");
    };
    await upload(Buffer.from("ordinary file"));
    await notice("Invalid desktop copy");
    assert.equal(uploads.length,0);
    const chunk = 16*1024*1024, input = copy(chunk);
    await page.route("**/v1/mobile/uploads", route => route.fulfill({status:403,body:"private error"}),{times:1});
    await upload(input);
    await notice("Starting upload failed (HTTP 403)");
    assert.doesNotMatch(await page.textContent("#nativeNotice"), /private error/);
    await upload(input);
    await notice("Private copy saved");
    assert.deepEqual(uploads,[chunk,input.length-chunk]);
    await page.click("#nativeInspect");
    await notice("Verified preview");
    assert.match(await page.textContent("#nativeOverview"),/128 BPM.*2 arrangement clips.*1 MIDI notes.*2 devices.*1 WAV/);
    assert.equal(await page.locator("#nativeOverview canvas").count(),1);
    assert.equal(await page.locator("#nativeOverview img").count(),0);
    assert.equal(await page.locator("#tracks article").count(),0);
    const fits = () => page.locator("#nativeCopies").evaluate(el => el.scrollWidth <= el.clientWidth);
    assert.ok(await fits());
    await page.setViewportSize({width:844,height:390});
    assert.ok(await fits());
    await page.setViewportSize({width:768,height:1024});
    await page.keyboard.press("Escape");
    await page.focus("#nativeShortcut");
    await page.keyboard.press("Enter");
    await page.click("#nativeRefresh");
    await notice("Choose a copy");
    const download = page.waitForEvent("download");
    await page.click("#nativeDownload");
    const saved = await download;
    assert.equal(saved.suggestedFilename(),"Private.p1copy");
    assert.ok((await readFile(await saved.path())).equals(input));
    const url = origin + "/v1/mobile/projects/*";
    await page.route(url, async route => {
      const response = await route.fetch();
      const body = await response.body();
      body[body.length-1] ^= 1;
      await route.fulfill({response,body});
    });
    await page.click("#nativeInspect");
    await notice("Verification failed");
    assert.equal(await page.isVisible("#nativeOverview"),false);
    await page.unroute(url);
    expired = true;
    await page.click("#nativeRefresh");
    await page.waitForSelector("#login");
    assert.equal(await page.textContent("#nativeList"),"");
    assert.equal(await page.textContent("#nativeOverview"),"");
    assert.deepEqual(errors,[]);
  });
