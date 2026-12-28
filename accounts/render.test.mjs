// SPDX-License-Identifier: GPL-3.0-or-later
import {test} from "node:test";
import assert from "node:assert/strict";
import { once } from "node:events";
import { mkdtemp, rm } from "node:fs/promises";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { worker } from "./render-worker.mjs";
import { nativeRenderer } from "./render.mjs";
import { mobile } from "./mobile.mjs";
import { encode } from "../site/mobile/wav.mjs";
import { Readable } from "node:stream";

function fixture(value) {
  const samples = new Float32Array(48000);
  samples.fill(value, 24000);
  return {name:"Track", gain:0.5, mute:false, solo:false,
    clips:[{start:0.25,offset:0.5,length:0.5}],
    audio:Buffer.from(encode({length:48000,sampleRate:48000,getChannelData:()=>samples})).toString("base64")};
}

test("render uses only the saved owner revision and rechecks access before delivering", async () => {
  let allowed=false, active=true, calls=0, version="saved", after=()=>{};
  const projects = {findOne: async key => key.owner==="alice" && key._id==="alice/0" && key.revision===version ?
    {name:"Mix",tracks:[fixture(.25)]}:null};
  const render={allowed:async()=>allowed,run:async tracks=>{
    calls++; assert.equal(tracks[0].gain,.5); after(); return Buffer.from("wav");
  }};
  async function request(owner="alice",revision="saved",sessionOwner=owner) {
    const req=Readable.from([Buffer.from(JSON.stringify({action:"render",slot:0,revision,tracks:[]}))]);
    const origin="https://mobile.pressureone.app";
    Object.assign(req,{method:"POST",url:"/v1/mobile",headers:{origin,"content-type":"application/json",
      "x-pressure-owner":owner,cookie:"__Host-pressure-mobile=test"}});
    const res={writeHead(code){return {end:()=>code}}};
    return mobile(req,res,async()=>active?{owner:sessionOwner,expires:Date.now()+10000}:{},projects,origin,"127.0.0.1",false,null,render);
  }
  assert.equal(await request(),404);
  allowed=true;
  assert.equal(await request("alice","saved","bob"),401);
  assert.equal(await request("bob"),409);
  assert.equal(await request("alice","stale"),409);
  assert.equal(calls,0);
  assert.equal(await request(),200);
  after=()=>{version="new"};
  assert.equal(await request(),409);
  version="saved";after=()=>{active=false};
  assert.equal(await request(),401);
  active=true;after=()=>{allowed=false};
  assert.equal(await request(),401);
});

test("Linux Rust engine renders gain, mute, solo and trimmed clips at their timeline positions",
  {skip:!process.env.PRESSURE_RENDER_BIN},async t=>{
    const dir=await mkdtemp(join(tmpdir(),"pressure-test-"));
    const socket=join(dir,"render.sock");
    const server=worker(process.env.PRESSURE_RENDER_BIN);
    server.listen(socket);
    await once(server,"listening");
    t.after(async()=>{server.close();await rm(dir,{recursive:true,force:true})});
    const run=nativeRenderer(socket);
    const first=fixture(.5), second=fixture(.25);
    const sample=(buf,i)=>buf.readInt16LE(44+i*4)/32768;
    for(const [changes,expected] of [[{},.375],[{solo:true},.25],[{solo:false,mute:true},.125]]) {
      const wav=await run([{...first,...changes},second]);
      assert.equal(wav.length,44+36000*4);
      assert.equal(sample(wav,6000),0);
      assert.ok(Math.abs(sample(wav,18000)-expected)<.001, String(sample(wav,18000)));
    }
    await assert.rejects(run([{...first,gain:99}]));
    await assert.rejects(run([{...first,clips:[{start:0,length:2,offset:0}]}]));
  });
