// SPDX-License-Identifier: GPL-3.0-or-later
import test from "node:test";
import assert from "node:assert/strict";
import { browserAgent, desktopAgent } from "./paired.mjs";

test("one-time pairing, exact job approval and isolated single-use delivery",()=>{
  const now=Date.now();
  const web=(action,params={},time=now)=>browserAgent("a",now+7200000,{action,...params},time);
  const {code}=web("agentStart");
  const pair={action:"agentPair",code,models:{Codex:["m"],Other:["x"]}};
  const {ticket}=desktopAgent(pair,now);
  assert.ok(ticket);
  assert.equal(desktopAgent(pair,now).ok,false);
  const pc=(action,id,extra={})=>desktopAgent({action,ticket,id,...extra},now);
  const submit={provider:"Codex",model:"m",effort:"medium",input:"brief",instruction:"draft"};
  for (const bad of [{model:"--bad"},{provider:"Other"},{effort:"auto"},{input:"a".repeat(25000)}])
    assert.equal(web("agentSubmit",{...submit,...bad}).ok,false);
  const {id}=web("agentSubmit",submit);
  assert.ok(id);
  assert.equal(web("agentSubmit",submit).ok,false);
  assert.equal(browserAgent("b",now+50000,{action:"agentResult",id},now).ok,false);
  assert.equal(pc("agentComplete",id).ok,false);
  assert.equal(pc("agentClaim","wrong").ok,false);
  assert.equal(pc("agentClaim",id).job.input,"brief");
  assert.equal(pc("agentClaim",id).ok,false);
  assert.ok(pc("agentComplete",id,{result:{title:"ok"}}).ok);
  assert.equal(web("agentResult",{id}).result.title,"ok");
  assert.equal(web("agentResult",{id}).ok,false);
  const next=web("agentSubmit",submit);
  web("agentDisconnect");
  assert.equal(pc("agentClaim",next.id).ok,false);
  assert.equal(desktopAgent({...pair,code:web("agentStart").code},now+300001).ok,false);
});
