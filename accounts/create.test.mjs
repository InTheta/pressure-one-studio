// SPDX-License-Identifier: GPL-3.0-or-later
import {test} from "node:test";
import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import {draft, writingModels} from "../site/mobile/create.mjs";

test("compare public text token rates without guessing missing prices", () => {
  const row = {architecture:{input_modalities:["text"],output_modalities:["text"]},id:"fixture",pricing:{prompt:"0.000001",completion:"0.000002"}};
  assert.deepEqual(writingModels([row,{...row,id:"free",pricing:{prompt:"0",completion:"0"}},
    {...row,pricing:{}},{...row,architecture:{output_modalities:["image"]}}]),
    [{id:"free",input:0,output:0},{id:"fixture",input:1,output:2}]);
});

test("only editable media fields survive the handoff", () => {
  const song = draft("song",{style:"garage", weirdness:"37", style_influence:90, max_mode:true, submit:true});
  assert.deepEqual(song.suno,{style:"garage",instrumental:true,controls:{weirdness:.37,style_influence:.9}});
  assert.equal(draft("song",{style:"garage",model:"v6.1"}).suno.model,"v6.1");
  for (const model of ["","@load",null]) assert.equal(Object.hasOwn(draft("song",{style:"garage",model}).suno,"model"),false);
  assert.throws(() => draft("song",{lyrics:"test",weirdness:101}));
  assert.throws(() => draft("video",{prompt:"test",aspect:"bad"}));
  assert.deepEqual(draft("lyria",{prompt:"test",lyrics:"hidden"}),{provider:"lyria",prompt:"test"});
  assert.deepEqual(draft("sound",{description:"hat",tempo:130,key:"Cm",loop:true}).suno,
    {description:"hat",tempo:130,key:"Cm",loop:true});
  assert.deepEqual(draft("video",{prompt:"mist",aspect:"9:16",duration_s:7,model:"example"}).suno,
    {prompt:"mist",aspect:"9:16",duration_s:7,model:"example"});
});

test("phone draft review, scoped context, export and cleanup", {skip:!process.env.PLAYWRIGHT_MODULE}, async t => {
  const {chromium} = await import(process.env.PLAYWRIGHT_MODULE);
  const browser = await chromium.launch();
  t.after(() => browser.close());
  const p = await browser.newPage({viewport:{width:320,height:690}});
  let request;
  await p.route("**/*", async route => {
    const url = route.request().url();
    if (url === "https://openrouter.ai/api/v1/models") return route.fulfill({
      headers:{"Access-Control-Allow-Origin":"*"},json:{data:[{id:"fixture/model",supported_parameters:["reasoning"],
        architecture:{input_modalities:["text"],output_modalities:["text"]},pricing:{prompt:"0",completion:"0"}}]}});
    if (url === "https://openrouter.ai/api/v1/chat/completions") {
      request = route.request().postDataJSON();
      return route.fulfill({headers:{"Access-Control-Allow-Origin":"*","Access-Control-Allow-Headers":"* , Authorization"},
        json:{choices:[{message:{content:JSON.stringify({title:"Test",lyrics:"example",style:"house",weirdness:33,style_influence:85,submit:true})}}]}});
    }
    if (url === "https://example.test/") return route.fulfill({contentType:"text/html", body:
      '<link rel="stylesheet" href="/mobile.css"><link rel="stylesheet" href="/create.css"><input id="title" value="Test mix"><div id="create"></div><script type="module">import {mount} from "/create.mjs";window.clean=mount(document.querySelector("#create"),{sunoModels:async()=>{window.loads=(window.loads||0)+1;if(window.loads===1)throw Error("Connect Suno first");return ["v6","v6.1"]},run:f=>f(1),check:()=>{},say:()=>{},arrangement:{selection:()=>({clip:{start:3.25,length:2.5}})}})</script>'});
    const path = new URL(url).pathname;
    if (!["/mobile.css","/create.css","/create.mjs","/agent-handoff.mjs","/video.mjs"].includes(path)) return route.abort();
    return route.fulfill({contentType:path.endsWith("css")?"text/css":"text/javascript",body:await readFile(new URL("../site/mobile"+path,import.meta.url))});
  });
  await p.goto("https://example.test/");
  p.setDefaultTimeout(4000);
  const get = id => p.locator('[data-id="'+id+'"]');
  await p.locator("summary").first().click();
  await get("snapshot").click();
  await get("brief").fill("Write a chorus");
  await p.getByText("Use an API key",{exact:true}).click();
  await get("prices").click();
  await get("catalog").selectOption("fixture/model");
  await get("effort").selectOption("high");
  await get("key").fill("fixture-key");
  await get("fill").click();
  await p.getByText("Draft filled.",{exact:false}).waitFor();
  assert.equal(await get("key").inputValue(),"");
  assert.deepEqual(request.reasoning,{effort:"high",exclude:true});
  assert.equal(request.provider.require_parameters,true);
  assert.match(request.messages[1].content,/Test mix/);
  assert.doesNotMatch(JSON.stringify(request),/fixture-key/);
  for (const mode of ["sound","speech","lyria","video","song"]) {
    await get("mode").selectOption(mode);
    assert.ok(await p.evaluate(()=>document.documentElement.scrollWidth <= innerWidth));
    assert.equal(await get("brief").inputValue(),mode === "song" ? "Write a chorus" : "");
    if (mode === "sound" || mode === "lyria") {
      await get("brief").fill("Muted guitar");
      await get("part").click();
      const field = mode === "sound" ? "description" : "prompt";
      const input = p.locator('[data-field="'+field+'"] textarea');
      assert.match(await input.inputValue(), /Muted guitar.*2\.500 seconds/s);
      assert.match(await get("status").textContent(),/3\.250 s/);
      await get("undo").click();
      assert.equal(await input.inputValue(),"");
    }
  }
  const songModel = p.locator('[data-field="model"] select');
  assert.deepEqual(await songModel.locator("option").allTextContents(),["Auto · v6.1 if available","Suno default","Load models from Suno"]);
  await songModel.selectOption("@load");
  await p.getByText("Connect Suno first",{exact:true}).waitFor();
  assert.equal(await songModel.inputValue(),"@auto");
  await songModel.selectOption("@load");
  await p.getByText(/Models for your Suno account loaded/).waitFor();
  assert.equal(await songModel.inputValue(),"v6.1");
  await songModel.selectOption("");
  await songModel.selectOption("@load");
  await p.waitForFunction(()=>!document.querySelector('[data-field="model"] select').disabled);
  assert.equal(await songModel.inputValue(),"");
  await songModel.selectOption("v6.1");
  await get("mode").selectOption("sound");
  assert.equal(await songModel.count(),0);
  await get("mode").selectOption("song");
  assert.equal(await songModel.inputValue(),"v6.1");
  assert.equal(await p.evaluate(()=>window.loads),3);
  assert.ok(await p.evaluate(()=>document.documentElement.scrollWidth <= innerWidth));
  const download = p.waitForEvent("download");
  await get("save").click();
  const dl = await download;
  assert.equal(dl.suggestedFilename(), "pressure-song-test.json");
  const saved = JSON.parse(await readFile(await dl.path(),"utf8"));
  assert.deepEqual(saved.suno.controls,{weirdness:.33,style_influence:.85});
  assert.equal(saved.suno.submit,undefined);
  assert.equal(saved.suno.model,"v6.1");
  await get("undo").click();
  assert.equal(await p.locator('[data-field="title"] input').inputValue(),"");
  await get("context-toggle").click();
  assert.match(await get("context-toggle").textContent(),/✓/);
  await p.evaluate(()=>document.querySelector("#create").dispatchEvent(new Event("mixchange")));
  assert.equal(await get("mix").inputValue(),"");
  await p.evaluate(()=>window.clean());
  assert.equal(await p.locator("#create input").count(),0);
});
