// SPDX-License-Identifier: GPL-3.0-or-later
import {test} from "node:test";
import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import {buildBrief,parseReply} from "../site/mobile/agent-handoff.mjs";
import {draft} from "../site/mobile/create.mjs";

test("agent replies fit the four native draft forms and cannot stage side effects",() => {
  const forms = {
    song:{style:"Dub",lyrics:"",weirdness:17,style_influence:81,negative_style:"brass"},
    sound:{description:"Mono stab",tempo:141,key:"C#m",loop:true},
    lyria:{prompt:"Instrumental dub"},
    video:{prompt:"A cloud at dusk",duration_s:8,aspect:"16:9"},
  };
  for (const [mode,fields] of Object.entries(forms)) {
    const actual = parseReply(mode,JSON.stringify(fields));
    assert.deepEqual(actual,fields);
    assert.deepEqual(draft(mode,actual),draft(mode,fields));
    for (const flag of ["op","confirm","accept_cost","audio_id","model","access_token","constructor","__proto__"])
      assert.throws(()=>parseReply(mode,JSON.stringify({...fields,[flag]:true})));
    assert.match(buildBrief(mode,"Notes"),/Do not use tools/);
  }
  for (const bad of ["null","42","[]","{}","not JSON","x".repeat(48001),
    '{"style":"dub","lyrics":{}}','{"style":"dub","weirdness":"70"}','{"style":"dub","style_influence":101}'])
    assert.throws(()=>parseReply("song",bad));
  for (const bad of [{key:"H"},{key:"B#"},{tempo:0},{loop:1},{tempo:12.5}])
    assert.throws(()=>parseReply("sound",JSON.stringify({description:"test",...bad})));
  assert.throws(()=>parseReply("video",'{"prompt":"Fog","duration_s":16}'));
  assert.throws(()=>parseReply("video",'{"prompt":"Fog","aspect":"wrong"}'));
  assert.throws(()=>buildBrief("song","sk-test-secret-123456789"));
  assert.throws(()=>buildBrief("song","Hello","Authorization: Bearer fixture-secret"));
  assert.throws(()=>buildBrief("constructor","Test"));
});

test("desktop handoff is opt-in, previewed, revocable, undoable and network-free",
  {skip:!process.env.PLAYWRIGHT_MODULE},async t => {
    const {chromium}=await import(process.env.PLAYWRIGHT_MODULE);
    const browser=await chromium.launch();
    t.after(()=>browser.close());
    const page=await browser.newPage({viewport:{width:390,height:780}});
    page.setDefaultTimeout(3500);
    const requests=[];
    await page.route("**/*",async route=>{
      const url=new URL(route.request().url());
      if (url.href==="https://studio.test/") return route.fulfill({contentType:"text/html",body:
        `<div id="create"></div><script type="module">
        import {mount} from "/create.mjs";
        import {mountHandoff} from "/agent-handoff.mjs";
        const root=document.querySelector("#create");
        window.clean=mount(root,{});
        if(!root.querySelector(".agent-handoff")) window.stopHandoff=mountHandoff(root,{apply:patch=>{
          window.patch=patch;
          root.querySelector('[data-field="style"] textarea').value=patch.style;
        }});
        Object.defineProperty(navigator,"clipboard",{value:{writeText:async s=>window.copied=s}});
        </script>`});
      if (url.origin==="https://studio.test" && ["/create.mjs","/agent-handoff.mjs","/video.mjs"].includes(url.pathname))
        return route.fulfill({contentType:"text/javascript",body:await readFile(new URL("../site/mobile"+url.pathname,import.meta.url))});
      requests.push(url.pathname);
      await route.abort();
    });
    await page.goto("https://studio.test/");
    const id=k=>page.locator('[data-id="'+k+'"]');
    await page.locator("#create > details > summary").first().click();
    await id("brief").fill("Dry drums");
    await id("key").evaluate(el=>el.value="private-fixture");
    await id("context-toggle").click();
    await id("context").fill("Secret section");
    // The whole desktop route stays closed until someone asks for it.
    assert.equal(await page.locator(".agent-handoff").isVisible(),false);
    await page.locator(".desktop-options > summary").click();
    await page.locator(".agent-handoff summary").click();
    const panel=page.locator(".agent-handoff");
    const button=name=>panel.getByRole("button",{name,exact:true});
    await button("Copy brief").click();
    assert.match(await page.evaluate(()=>window.copied),/Dry drums/);
    assert.doesNotMatch(await page.evaluate(()=>window.copied),/private-fixture|Secret section/);
    await panel.getByRole("checkbox").check();
    const downloaded=page.waitForEvent("download");
    await button("Download text").click();
    const content=await readFile(await (await downloaded).path(),"utf8");
    assert.match(content,/Secret section/);
    assert.doesNotMatch(content,/private-fixture/);
    const reply=panel.getByLabel("Agent reply");
    await reply.fill('{"style":"garage","op":"submit"}');
    await button("Review reply").click();
    assert.equal(await button("Apply to draft").isVisible(),false);
    await reply.fill('{"style":"garage"}');
    await button("Review reply").click();
    const style=page.locator('[data-field="style"] textarea');
    assert.equal(await style.inputValue(),"");
    await style.fill("original");
    assert.equal(await button("Apply to draft").isVisible(),false);
    await button("Review reply").click();
    await button("Apply to draft").click();
    assert.equal(await style.inputValue(),"garage");
    if (!await page.evaluate(()=>!!window.stopHandoff)) {
      await id("undo").click();
      assert.equal(await style.inputValue(),"original");
    }
    await reply.fill('{"style":"dub"}');
    await button("Review reply").click();
    await style.evaluate(el=>el.value="changed by another writer");
    await button("Apply to draft").click();
    assert.equal(await style.inputValue(),"changed by another writer");
    assert.match(await panel.locator("output").textContent(),/Draft changed/);
    await id("mode").selectOption("sound");
    assert.equal(await reply.inputValue(),"");
    assert.equal(await panel.getByRole("checkbox").isChecked(),false);
    await id("mode").selectOption("song");
    await reply.fill('{"style":"dnb"}');
    await button("Review reply").click();
    await page.locator("#create").dispatchEvent("mixchange");
    assert.equal(await reply.inputValue(),"");
    assert.equal(await panel.getByRole("checkbox").isChecked(),false);
    await page.evaluate(()=>{window.stopHandoff?.();window.clean()});
    assert.equal(await panel.count(),0);
    assert.deepEqual(requests,[]);
  });
