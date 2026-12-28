// SPDX-License-Identifier: GPL-3.0-or-later
import {test} from "node:test";
import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {spliceSessions} from "./splice.mjs";

test("Splice grants are session bound, one-use and only discover tools",async()=>{
  const calls=[];
  let auth;
  const service=spliceSessions("https://mobile.pressureone.app",async(url,init)=>{
    if(url.endsWith("/token")) {
      assert.equal(createHash("sha256").update(init.body.get("code_verifier")).digest("base64url"),auth.searchParams.get("code_challenge"));
      return Response.json({token_type:"bearer",access_token:"fixture",expires_in:3600,scope:"openid email profile"});
    }
    const {method,id}=JSON.parse(init.body);
    calls.push(method);
    if (!id) return new Response(null,{status:202});
    return Response.json({id,result:id===1?{protocolVersion:"2025-06-18"}:{tools:[{name:"search_samples"}]}});
  });
  const run=(action,extra={},session="one")=>service(session,"me",Date.now()+60000,{action,...extra});
  auth=new URL((await run("spliceStart")).url);
  assert.equal(auth.origin,"https://mcp.splice.com");
  assert.equal(auth.searchParams.get("code_challenge_method"),"S256");
  const fields={code:"fixture",state:auth.searchParams.get("state")};
  assert.ok((await run("spliceFinish",fields,"two")).error);
  assert.ok((await run("spliceFinish",{...fields,state:"wrong"})).error);
  assert.deepEqual(await run("spliceFinish",fields),{connected:true,tools:["search_samples"]});
  assert.ok((await run("spliceFinish",fields)).error);
  assert.deepEqual(calls,["initialize","notifications/initialized","tools/list"]);
  assert.equal((await run("spliceStatus",{},"two")).connected,false);
  await run("logout");
  assert.equal((await run("spliceStatus")).connected,false);
});
