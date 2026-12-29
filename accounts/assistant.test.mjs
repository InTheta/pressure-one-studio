// SPDX-License-Identifier: GPL-3.0-or-later
import { test } from "node:test";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { encode } from "../site/mobile/wav.mjs";
import { localEdit, mixEdits, songEdit } from "../site/mobile/assistant.mjs";

test("local commands, validated mixes and strict song patches", () => {
  const tracks = [{name:"Bass",gain:1,mute:false,solo:false}];
  assert.deepEqual(localEdit("split 4.5s"), {action:"split",seconds:4.5});
  assert.deepEqual(localEdit("unmute track 2"), {mix:[{track:2,mute:false}]});
  assert.throws(() => localEdit("delete project"));
  assert.deepEqual(localEdit("track 1 −6 dB"), {mix:[{track:1,level:50}]});
  assert.equal(mixEdits(localEdit("track 1 80%"),tracks)[0].after.gain,0.8);
  assert.equal(tracks[0].gain,1);
  for (const item of [{track:2,mute:true},{track:1,level:151},{track:1,gain:-2},
    {track:1,solo:"true"},{track:1,level:0,submit:true}])
    assert.throws(() => mixEdits({mix:[item]},tracks));
  assert.deepEqual(songEdit({weirdness:0},{style:"house"}), {weirdness:"0"});
  for (const bad of [{lyrics:[]},{style_influence:111},{title:"a\nb"},{submit:true},{}])
    assert.throws(() => songEdit(bad,{style:"house"}));
});

test("offline mobile review, apply, stale rejection, undo and private context", {skip:!process.env.PLAYWRIGHT_MODULE}, async t => {
  const { chromium } = await import(process.env.PLAYWRIGHT_MODULE);
  const browser = await chromium.launch();
  t.after(() => browser.close());
  const context = await browser.newContext({serviceWorkers:"block",viewport:{width:320,height:690}});
  const p = await context.newPage();
  const errors = [], requests = [];
  p.on("pageerror", error => errors.push(error.message));
  let response = {style:"garage",title:"<b>Title</b>",weirdness:34};
  let connected = false;
  const imported = [];
  const wavImport = ({id, format}) => {
    imported.push([id,format]);
    return format === "wav" ? {audio:audio.toString("base64"),format} : {issue:"unavailable"};
  };
  await p.context().route("**/*", async route => {
    const url = new URL(route.request().url());
    if (url.href === "https://openrouter.ai/api/v1/models") {
      const base = {architecture:{input_modalities:["text"],output_modalities:["text"]},pricing:{prompt:"0",completion:"0"}};
      return route.fulfill({headers:{"Access-Control-Allow-Origin":"*"},json:{data:[
        {...base,id:"fixture/model",supported_parameters:["reasoning"]},{...base,id:"fixture/plain"},{...base,id:"anthropic/claude-test"},{...base,id:"openai/test-codex",supported_parameters:["reasoning"]},{...base,id:"openai/test-codex:batch"}
      ]}});
    }
    if (url.href === "https://openrouter.ai/api/v1/auth/keys") {
      const params=route.request().postDataJSON();
      assert.equal(params.code,"synthetic");
      assert.equal(params.code_challenge_method,"S256");
      assert.equal(params.code_verifier.length,43);
      return route.fulfill({headers:{"Access-Control-Allow-Origin":"*","Access-Control-Allow-Headers":"*"},json:{key:"router-test"}});
    }
    if (url.href === "https://openrouter.ai/api/v1/chat/completions") {
      requests.push(route.request().postDataJSON());
      return route.fulfill({headers:{"Access-Control-Allow-Origin":"*","Access-Control-Allow-Headers":"*, Authorization"},
        json:{choices:[{message:{content:JSON.stringify(response)}}]}});
    }
    if (url.origin === "https://studio-api-prod.suno.com" && url.pathname === "/api/v2/external/oauth/authorize/")
      return route.fulfill({contentType:"text/html", body:"<p>Fixture approval</p>"});
    if (url.origin !== "https://example.test") return route.abort();
    if (route.request().method() === "POST") {
      const {action, code} = route.request().postDataJSON();
      if (action==="agentState") return route.fulfill({json:{ok:true,models:{Codex:["local-test"],"Claude Code":[]}}});
      if (action==="agentSubmit") {
        const b=route.request().postDataJSON();
        assert.equal(b.effort,"high");
        assert.equal(b.model,b.provider==="Codex"?"local-test":"");
        assert.equal(Object.hasOwn(b,"key"),false);
        return route.fulfill({json:{ok:true,id:b.provider}});
      }
      if (action==="agentResult") return route.fulfill({json:{ok:true,phase:"done",
        result:route.request().postDataJSON().id==="Codex"?{title:"Desktop draft",style:"house",lyrics:"original"}:{mix:[{track:1,level:55}]}}});
      if (action === "sunoFinish") connected = code === "fixture";
      if (action === "sunoDisconnect") connected = false;
      const data = {options:{create:true},sunoStatus:{connected},
        sunoStart:{url:"https://studio-api-prod.suno.com/api/v2/external/oauth/authorize/?state=test"},sunoFinish:{connected},sunoDisconnect:{connected},
        sunoImport:action==="sunoImport"?wavImport(route.request().postDataJSON()):{},sunoInfo:{title:"Last train",groups:["group"],status:"complete"},
        sunoCapabilities:{info:true,stems:true,modes:[]},sunoStems:{status:"complete",stems:[{id:"stem",part:"vocals",take:1,status:"complete"}]},
        sunoLibrary:route.request().postDataJSON().page === "middle"
          ? {downloadAccess:true,next:"older",songs:[{id:"middle-song",title:"Night bus"}]}
          : route.request().postDataJSON().page === "older"
          ? {downloadAccess:true,songs:[{id:"older-song",title:"Night express"}]}
          : {downloadAccess:true,next:"middle",songs:[{id:"song",title:"Last train",style:"two step",duration:123.4}]},status:{owner:"fixture",email:"fixture@example.test",expires:Date.now()+60000},list:[]};
      return route.fulfill({json:data[route.request().postDataJSON().action] ?? {}});
    }
    if (url.pathname === "/api/auth/callback/suno") return route.fulfill({contentType:"text/html",
      body:'<p></p><script type="module" src="/suno-callback.mjs"></script>'});
    const file = url.pathname.slice(1) || "index.html";
    if (!/^[\w.-]+\.(html|css|mjs|png)$/.test(file)) return route.fulfill({status:404});
    return route.fulfill({path:fileURLToPath(new URL("../site/mobile/"+file,import.meta.url))});
  });
  await p.goto("https://example.test/");
  p.setDefaultTimeout(4000);
  const audio = Buffer.from(encode({sampleRate:48000,length:48000,getChannelData:()=>new Float32Array(48000)}));
  await p.setInputFiles("#files",{name:"Private stem.wav",mimeType:"audio/wav",buffer:audio});
  await p.waitForSelector("#tracks input",{state:"attached"});
  await p.click("#menu > summary");
  await p.fill("#title","Private title");
  await p.click("#menu > summary");
  const level = () => p.inputValue("#tracks input");
  const get = id => p.locator('[data-id="'+id+'"]');
  const click = id => get(id).click();
  await p.click("#compose");
  await click("assist");
  await get("brief").fill("A synthetic draft");
  // A paired desktop is offered without replacing the visible OpenRouter choice.
  const desk = p.locator(".desktop-options > summary");
  await desk.getByText("Use your paired desktop instead (optional)").waitFor();
  assert.equal(await get("router").isVisible(),true);
  assert.equal(await get("local-model").isVisible(),false);
  assert.match(await get("fill-note").textContent(),/to OpenRouter.*Charges may apply/);
  await desk.click();
  assert.equal(await p.locator("[data-provider][aria-pressed=true]").count(),0);
  await p.locator('[data-provider="Codex"]').click();
  assert.match(await get("fill-note").textContent(),/to Codex on your paired desktop/);
  await get("local-model").selectOption("local-test");
  assert.equal(await get("catalog").isVisible(),false);
  assert.equal(await get("local-model").innerText().then(t=>t.includes("$")),false);
  await get("local-effort").selectOption("high");
  await click("fill");
  await get("undo").waitFor({timeout:8000});
  assert.equal(await p.locator('[data-field="title"] input').inputValue(),"Desktop draft");
  await click("undo");
  await click("assist");
  await p.locator('[data-provider="Claude Code"]').click();
  await click("ask");
  await get("apply").waitFor({timeout:8000});
  await click("apply");
  await click("revert");
  assert.equal(await get("router").isVisible(),false);
  await p.locator('[data-provider="OpenRouter"]').click();
  assert.equal(await get("router").isVisible(),true);
  assert.equal(await p.locator("[data-provider][aria-pressed=true]").count(),0);
  await desk.click();
  await get("brief").fill("pattern 116 1 7 10");
  await click("local");
  await click("apply");
  assert.equal(await p.inputValue("#tempo"), "116");
  assert.equal(await p.locator('#steps [aria-pressed=true]').count(), 3);
  await click("revert");
  assert.equal(await p.locator('#steps [aria-pressed=true]').count(), 0);
  await get("brief").fill("pattern 120 17");
  await click("local");
  await get("feedback").getByText(/distinct steps/).waitFor();
  assert.equal(await get("apply").isVisible(), false);
  await get("brief").fill("track 1 85%");
  await click("local");
  assert.equal(await level(),"100");
  await p.locator("#tracks input").evaluate(el => {el.value=90; el.dispatchEvent(new Event("input"));});
  await click("apply");
  assert.match(await get("feedback").textContent(),/changed/);
  await click("local");
  await click("apply");
  assert.equal(await level(),"85");
  await click("revert");
  assert.equal(await level(),"90");
  await get("brief").fill("split 0.5s");
  await click("local");
  await click("apply");
  assert.equal(await p.locator("#clipList option").count(),2);
  await click("revert");
  assert.equal(await p.locator("#clipList option").count(),1);
  assert.equal(requests.length,0);
  await get("target").selectOption("song");
  await get("brief").fill("Add a title and style");
  await p.locator(".writer summary").click();
  await click("prices");
  await get("catalog").selectOption("anthropic/claude-test");
  await get("catalog").selectOption("openai/test-codex");
  assert.ok(await get("effort").isEnabled());
  await get("catalog").selectOption("fixture/plain");
  assert.ok(await get("effort").isDisabled());
  await get("catalog").selectOption("fixture/model");
  await get("effort").selectOption("medium");
  assert.equal(await get("writer").inputValue(),"fixture/model");
  await get("router").click();
  await get("router-link").waitFor();
  const auth=new URL(await get("router-link").getAttribute("href"));
  assert.equal(auth.searchParams.get("code_challenge_method"),"S256");
  await p.evaluate(state=>{
    const channel=new BroadcastChannel("pressure-router");
    channel.postMessage({state,owner:"fixture",code:"synthetic"});
    channel.close();
  },auth.searchParams.get("state"));
  await p.getByText("Disconnect OpenRouter").waitFor();
  assert.match(await get("agent-state").textContent(), /^Connected/);
  assert.equal(await get("key").inputValue(),"");
  await get("router").click();
  await get("key").fill("fixture-key");
  assert.match(await get("agent-state").textContent(), /Key entered/);
  await click("ask");
  await get("apply").waitFor();
  assert.deepEqual(requests.at(-1).reasoning,{effort:"medium",exclude:true});
  assert.equal(requests.at(-1).model,"fixture/model");
  assert.equal(await get("key").inputValue(),"");
  assert.match(await get("agent-state").textContent(), /Not connected/);
  assert.doesNotMatch(JSON.stringify(requests),/private|fixture-key/i);
  assert.equal(await get("proposal").locator("b").count(),0);
  const title = p.locator('[data-field="title"] input');
  assert.equal(await title.inputValue(),"");
  await click("apply");
  assert.equal(await title.inputValue(),"<b>Title</b>");
  await click("attach");
  assert.match(await get("context").inputValue(),/garage/);
  await click("revert");
  assert.equal(await title.inputValue(),"");
  await click("snapshot");
  await get("target").selectOption("mix");
  response = {mix:[{track:1,mute:true,submit:true}]};
  await get("key").fill("fixture-key");
  await click("ask");
  await get("feedback").getByText(/Unexpected/).waitFor();
  assert.match(JSON.stringify(requests[1]),/Private title/);
  assert.ok(!JSON.stringify(requests[1]).includes(audio.toString("base64").slice(0,48)));
  assert.equal(await p.locator("#tracks .mute").getAttribute("aria-pressed"),"false");
  assert.equal(await p.evaluate(() => document.documentElement.scrollWidth <= innerWidth),true);
  await p.click("#library");
  const opened = context.waitForEvent("page", {timeout:4000});
  await p.getByText("Connect Suno",{exact:true}).click();
  await p.getByText("Reopen Suno sign-in",{exact:false}).waitFor();
  await p.evaluate(() => window.dispatchEvent(new Event("focus")));
  const callback = await opened;
  await callback.getByText("Fixture approval").waitFor({timeout:4000});
  assert.equal(await callback.evaluate(()=>window.opener),null);
  const closed = callback.waitForEvent("close",{timeout:5000});
  await callback.goto("https://example.test/api/auth/callback/suno?state=test&code=fixture");
  await callback.getByText(/Suno connected/).waitFor({timeout:4000});
  assert.equal(new URL(callback.url()).search, "");
  await p.getByRole("button",{name:"Suno · Connected"}).waitFor();
  await closed;
  assert.equal(await p.inputValue("#title"),"Private title");
  // The callback must populate the library without another click.
  await p.waitForSelector("#suno li");
  const checked = p.waitForResponse(r => r.request().postData()?.includes("sunoStatus"));
  await p.evaluate(() => window.dispatchEvent(new Event("focus")));
  await checked;
  await p.click("#browser summary");
  await p.click('[data-scope="Suno"]');
  await p.fill("#find","EXPRESS");
  await p.getByRole("button",{name:"Search more Suno songs"}).click();
  await p.locator("#results").getByText("Night express").waitFor({timeout:4000});
  assert.match(await p.locator("#matches").textContent(), /3 Suno songs searched/);
  assert.equal(await p.getByRole("button",{name:"Search more Suno songs"}).count(),0);
  await p.fill("#find","TRAIN");
  await p.getByRole("button",{name:"Last train", exact:true}).click();
  await p.getByRole("button",{name:"Use in Create — Last train"}).click();
  assert.match(await get("context").inputValue(), /Last train · two step · 123 seconds/);
  assert.equal(await title.inputValue(), "Last train");
  assert.equal(await p.locator('[data-field="style"] textarea').inputValue(), "two step");
  assert.equal(await get("target").inputValue(), "song");
  assert.equal(await p.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  assert.equal(requests.length, 2, "attaching a song never sends it to a model");
  await click("assist");
  await get("target").selectOption("pattern");
  response = {bpm:138, steps:[2,8,15]};
  await get("brief").fill("Make a pattern");
  await get("key").fill("fixture-key");
  await click("ask");
  await click("apply");
  assert.equal(await p.inputValue("#tempo"),"138");
  await p.click("#steps button:nth-child(4)");
  await click("revert");
  assert.match(await get("feedback").textContent(),/Undo unavailable/);
  await p.click("#library");
  await p.getByText("Disconnect Suno").click();
  await p.getByText("Connect Suno",{exact:true}).waitFor();
  assert.equal(await p.locator("#suno li").count(),0);
  // On desktop the Suno panel shares the library with the compact search label.
  // Access option labels must retain their own size, even if popups are blocked.
  const desktop = await context.newPage();
  desktop.setDefaultTimeout(5000);
  await desktop.setViewportSize({width:1440,height:900});
  await desktop.addInitScript(()=>{window.open=()=>null;});
  await desktop.goto("https://example.test/#suno");
  const consent=desktop.getByRole("checkbox",{name:/add songs to Arrange/});
  await consent.waitFor();
  assert.ok(await consent.evaluate(el=>el.parentElement.offsetHeight>0 &&
    parseFloat(getComputedStyle(el.parentElement).fontSize)>0));
  await consent.check();
  await desktop.getByText("Connect Suno",{exact:true}).click();
  const fallback=desktop.getByText("Continue to Suno",{exact:false});
  await fallback.waitFor();
  await desktop.getByText("Check connection",{exact:true}).click();
  await desktop.getByText(/Waiting for Suno/).waitFor();
  assert.equal(await fallback.isVisible(),true);
  const returned=await context.newPage();
  await returned.setViewportSize({width:1440,height:900});
  await returned.goto("https://example.test/api/auth/callback/suno?state=test&code=fixture");
  await returned.waitForSelector("#suno li",{timeout:5000});
  assert.equal(returned.url(),"https://example.test/");
  await desktop.waitForSelector("#suno li");
  await returned.getByRole("combobox",{name:"Audio format — Last train"}).selectOption("wav");
  await returned.getByRole("button",{name:"Add to Arrange — Last train"}).click();
  await returned.waitForSelector("#tracks article");
  await returned.getByText("Get stems",{exact:true}).click();
  await returned.getByText("Inspect existing stem group 1").click();
  await returned.getByText(/vocals · Take 1/).waitFor();
  await returned.getByRole("combobox",{name:"Audio format — vocals 1"}).selectOption("wav");
  await returned.getByRole("button",{name:"Add to Arrange — vocals 1"}).click();
  await returned.getByText("Already in this mix.").waitFor();
  assert.equal(await returned.locator("#tracks article").count(),1);
  assert.deepEqual(imported,[["song","wav"],["stem","wav"]]);
  await returned.close();
  await desktop.close();
  p.on("dialog",dialog => dialog.accept());
  await p.click("#out");
  assert.equal(await p.locator("#create *").count(),0);
  assert.deepEqual(errors,[]);
});

test("provider choice survives a lost pairing without a paid request, at phone, iPad and desktop sizes",
  {skip:!process.env.PLAYWRIGHT_MODULE}, async t => {
  const { chromium } = await import(process.env.PLAYWRIGHT_MODULE);
  const browser = await chromium.launch();
  t.after(() => browser.close());
  const wav = Buffer.from(encode({sampleRate:48000,length:48000,getChannelData:()=>new Float32Array(48000)}));
  for (const [width,height,touch] of [[390,844,true],[844,390,true],[820,1180,true],[1180,820,true],[1440,900,false]]) {
    const context = await browser.newContext({serviceWorkers:"block",viewport:{width,height},hasTouch:touch,isMobile:touch});
    const p = await context.newPage();
    p.setDefaultTimeout(5000);
    const external = [], submitted = [], errors = [];
    let paired = true;
    p.on("pageerror", error => errors.push(error.message));
    await context.route("**/*", async route => {
      const url = new URL(route.request().url());
      if (url.origin !== "https://example.test") { external.push(url.href); return route.abort(); }
      if (route.request().method() === "POST") {
        const {action} = route.request().postDataJSON();
        if (action === "agentSubmit") submitted.push(action);
        const data = {options:{create:true,mcp:true},agentStart:{ok:true,code:"a".repeat(32)},status:{owner:"fixture",email:"fixture@example.test",expires:Date.now()+60000},
          list:[],sunoStatus:{connected:false},agentState:paired ? {ok:true,models:{Codex:[]}} : {ok:false}};
        return route.fulfill({json:data[action] ?? {}});
      }
      const file = url.pathname.slice(1) || "index.html";
      if (!/^[\w.-]+\.(html|css|mjs|png)$/.test(file)) return route.fulfill({status:404});
      return route.fulfill({path:fileURLToPath(new URL("../site/mobile/"+file,import.meta.url))});
    });
    const get = id => p.locator('[data-id="'+id+'"]');
    const wide = width >= 720 && height > 540;
    await p.goto("https://example.test/");
    await p.setInputFiles("#files",{name:"Stem.wav",mimeType:"audio/wav",buffer:wav});
    await p.waitForSelector("#tracks input",{state:"attached"});
    await p.waitForSelector("#compose:not([hidden])");
    if (wide) {
      // The floating prompt holds one local action. No provider or model setup.
      if (!await get("brief").isVisible()) await p.locator("#create > details > summary").click();
      for (const id of ["router","catalog","fill","ask","fill-note"]) assert.equal(await get(id).isVisible(),false,id);
      assert.equal(await p.locator(".desktop-options").isVisible(),false);
      assert.ok((await p.locator("#create").boundingBox()).height < 130);
      await get("brief").fill("mute 1");
      await get("brief").press("Enter");
      await get("apply").click();
      assert.equal(await p.locator("#tracks .mute").getAttribute("aria-pressed"),"true");
      await get("revert").click();
      await p.click("#agentMore");
    } else await p.click("#compose");
    if (await get("assist").isVisible()) await get("assist").click();
    assert.equal(await get("router").isVisible(),true);
    assert.equal(await get("local-model").isVisible(),false);
    if (touch && !wide) for (const id of ["local","router","prices","catalog","fill","ask"])
      assert.ok((await get(id).boundingBox()).height >= 44,id);
    await p.locator(".desktop-options > summary").click();
    await p.locator('[data-provider="Codex"]').click();
    await get("local-model").waitFor();
    assert.ok(await p.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    paired = false;
    await p.reload();
    await p.waitForSelector("#compose:not([hidden])");
    await p.click("#compose");
    if (await get("assist").isVisible()) await get("assist").click();
    await get("pair").waitFor();
    await get("remote-mcp").locator("summary").click();
    assert.equal(await get("mcp-url").textContent(),"https://example.test/mcp");
    await get("pair").click();
    await get("copy-pair").waitFor();
    assert.ok(await get("pair-code").isHidden());
    assert.match(await get("pair-note").textContent(),/Waiting for desktop/);
    await get("show-pair").click();
    assert.ok(await get("pair-code").isVisible());
    await get("leave").click();
    await get("pair").waitFor();
    assert.equal(await get("pair-code").textContent(),"");
    assert.equal(await p.locator('[data-provider="Codex"]').getAttribute("aria-pressed"),"true");
    assert.equal(await get("router").isVisible(),false);
    await get("brief").fill("A dub chord");
    await get("fill").click();
    await p.getByText("Pair your signed-in desktop first.").waitFor();
    assert.deepEqual(external,[],"no provider request replaces the desktop choice");
    assert.deepEqual(submitted,[]);
    assert.deepEqual(errors,[]);
    await context.close();
  }
});

test("local mix batches reject conflicting or mixed actions", () => {
  assert.deepEqual(localEdit("track 1 80%, mute 2\nsolo 1"), {
    mix: [{track:1,level:80,solo:true},{track:2,mute:true}]
  });
  assert.throws(() => localEdit("mute 1, unmute 1"));
  assert.throws(() => localEdit("solo 1, delete"));
});
