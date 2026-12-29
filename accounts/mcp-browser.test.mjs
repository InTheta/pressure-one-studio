// SPDX-License-Identifier: GPL-3.0-or-later
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import test from "node:test";
import { accountServer } from "./server.mjs";

const origin = "https://studio.test";
const edge = { "cf-connecting-ip":"192.0.2.8" };
async function fixture(t, enabled) {
  const project = { _id:"fixture/0", slot:0, name:"Mix <b>one</b>", revision:"rev-1" };
  const projects = { find:()=>({sort:()=>({toArray:async()=>[project]})}), findOne:async()=>project };
  const auth = async ({token})=>token==="signed-in" ? {owner:"fixture",expires:Date.now()+3600000} : {};
  const server=accountServer(auth,projects,origin,undefined,undefined,undefined,undefined,{mcp:enabled});
  await new Promise(resolve=>server.listen(0,"127.0.0.1",resolve));
  t.after(()=>server.close());
  return "http://127.0.0.1:"+server.address().port;
}

test("MCP stays closed by default and requires the trusted edge",async t=>{
  const off=await fixture(t,false), on=await fixture(t,true);
  for (const path of ["/oauth/grants","/mcp","/.well-known/oauth-authorization-server"]) {
    assert.equal((await fetch(off+path,{headers:edge})).status,404);
    assert.equal((await fetch(on+path)).status,404);
  }
  const post={method:"POST",headers:{...edge,"content-type":"application/json"},body:"{}"};
  for(let i=0;i<30;i++) assert.equal((await fetch(on+"/oauth/register",post)).status,400);
  assert.equal((await fetch(on+"/oauth/register",post)).status,429);
  assert.equal((await fetch(on+"/mcp",post)).status,401);
});

test("mobile consent across sites, exact callback, no edit by default and browser disconnect",
  {skip:!process.env.PLAYWRIGHT_MODULE}, async t=>{
  const base=await fixture(t,true);
  const {chromium}=await import(process.env.PLAYWRIGHT_MODULE);
  const browser=await chromium.launch();
  t.after(()=>browser.close());
  const ctx=await browser.newContext({viewport:{width:320,height:640},serviceWorkers:"block"});
  await ctx.addCookies([{name:"__Host-pressure-mobile",value:"signed-in",url:origin,secure:true,httpOnly:true,sameSite:"Strict"}]);
  const page=await ctx.newPage();
  page.setDefaultTimeout(5000);
  const redirect_uri="http://127.0.0.1:32001/callback";
  const verifier=randomBytes(32).toString("base64url");
  const registration=await fetch(base+"/oauth/register",{method:"POST",headers:{...edge,"content-type":"application/json"},
    body:JSON.stringify({redirect_uris:[redirect_uri],token_endpoint_auth_method:"none"})});
  assert.equal(registration.status,201);
  const {client_id}=await registration.json();
  const params=new URLSearchParams({response_type:"code",redirect_uri,client_id,resource:origin+"/mcp",state:"fixture",
    scope:"project:read project:edit",code_challenge_method:"S256",code_challenge:createHash("sha256").update(verifier).digest("base64url")});
  let callback;
  await ctx.route("**/*",async route=>{
    const request=route.request(), url=new URL(request.url());
    if (url.origin==="https://client.test") return route.fulfill({contentType:"text/html",
      body:'<a href="'+origin+'/oauth/authorize?'+params+'">Connect</a>'});
    if (url.origin!==origin) return route.abort();
    const headers=await request.allHeaders();
    const response=await fetch(base+url.pathname+url.search,{method:request.method(),headers:{...edge,
      ...Object.fromEntries(["origin","cookie","content-type"].filter(k=>headers[k]).map(k=>[k,headers[k]]))},
      body:request.postDataBuffer()??undefined,redirect:"manual"});
    // Stop at the response boundary. Redirects can bypass Playwright routing.
    if (response.status===303) {
      const target=new URL(response.headers.get("location"),origin);
      if (url.pathname==="/oauth/consent") {
        callback=target;
        return route.fulfill({contentType:"text/html",body:"Approved"});
      }
      assert.equal(target.href,origin+"/oauth/grants");
      return route.fulfill({contentType:"text/html",body:"Disconnected"});
    }
    return route.fulfill({status:response.status,headers:Object.fromEntries(response.headers),body:Buffer.from(await response.arrayBuffer())});
  });
  await page.goto("https://client.test/");
  await page.getByText("Connect",{exact:true}).click();
  await page.getByText("Continue with your Pressure One session").click();
  assert.equal(await page.locator("fieldset b").count(),0);
  assert.equal(await page.getByRole("checkbox").isChecked(),false);
  assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
  await page.getByRole("radio").check();
  await page.getByRole("button",{name:"Allow access"}).click();
  await page.getByText("Approved").waitFor();
  assert.equal(callback.origin+callback.pathname,redirect_uri);
  assert.equal(callback.searchParams.get("state"),"fixture");
  const token=await fetch(base+"/oauth/token",{method:"POST",headers:edge,body:new URLSearchParams({
    grant_type:"authorization_code",client_id,redirect_uri,resource:origin+"/mcp",code:callback.searchParams.get("code"),code_verifier:verifier})});
  const grant=await token.json();
  assert.equal(grant.scope,"project:read");
  const list=()=>fetch(base+"/mcp",{method:"POST",headers:{...edge,authorization:"Bearer "+grant.access_token,"content-type":"application/json"},
    body:JSON.stringify({jsonrpc:"2.0",id:1,method:"tools/list"})});
  assert.equal((await list()).status,200);
  await page.goto(origin+"/oauth/grants");
  await page.getByRole("button",{name:"Disconnect"}).click();
  await page.goto(origin+"/oauth/grants");
  await page.getByText("No connections.").waitFor();
  assert.equal((await list()).status,401);
});
