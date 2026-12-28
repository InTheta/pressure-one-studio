// SPDX-License-Identifier: GPL-3.0-or-later
import {test} from "node:test";
import assert from "node:assert/strict";
import { once } from "node:events";
import { mkdtemp, rm } from "node:fs/promises";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { worker } from "./render-worker.mjs";
import { nativeRenderer, validateMaster } from "./render.mjs";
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
  let transient, allowed=false, active=true, calls=0, version="saved", after=()=>{};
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
    return mobile(req,res,async()=>transient?{error:transient}:active?{owner:sessionOwner,expires:Date.now()+10000}:{},projects,origin,"127.0.0.1",false,null,render);
  }
  assert.equal(await request(),404);
  allowed=true;
  assert.equal(await request("alice","saved","bob"),401);
  assert.equal(await request("bob"),409);
  assert.equal(await request("alice","stale"),409);
  assert.equal(calls,0);
  assert.equal(await request(),200);
  for (const [error,code] of [["limit",429],["offline",503]]) {
    after=()=>{transient=error};
    assert.equal(await request(),code);
    transient=undefined;
  }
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

const chain = {imager:{width:1.25},maximizer:{threshold:-6,ceiling:-1},
  sidechain:{source:0,target:1,threshold:-30}};

test("master schema allows only bounded built-in controls and distinct saved tracks",()=>{
  assert.deepEqual(validateMaster(chain,2),chain);
  for (const bad of [null, [], {plugin:"path"}, {imager:{width:2.01}}, {imager:{width:"1"}},
    {maximizer:{threshold:-19,ceiling:-1}}, {maximizer:{threshold:-6,ceiling:0}},
    {maximizer:{threshold:-6}}, {sidechain:{...chain.sidechain,ratio:4}},
    ...[-1,0,0.5,2].map(target=>({sidechain:{...chain.sidechain,target}}))]) {
    assert.throws(()=>validateMaster(bad,2));
  }
});

function signal(left,right) {
  const channels=[left,right].map(fn=>Float32Array.from({length:48000},(_,i)=>fn(i)));
  return {gain:1,mute:false,solo:false,audio:Buffer.from(encode({
    length:48000,sampleRate:48000,getChannelData:ch=>channels[ch]})).toString("base64")};
}

test("native master controls and external key affect the rendered samples",
  {skip:!process.env.PRESSURE_RENDER_BIN},async t=>{
    const dir=await mkdtemp(join(tmpdir(),"pressure-test-"));
    const socket=join(dir,"render.sock");
    const server=worker(process.env.PRESSURE_RENDER_BIN);
    server.listen(socket);
    await once(server,"listening");
    t.after(async()=>{server.close();await rm(dir,{recursive:true,force:true})});
    const run=nativeRenderer(socket);
    const peak=(wav,ch,start=15000,end=22000)=>{
      let max=0;
      for(let i=start;i<end;i++) max=Math.max(max,Math.abs(wav.readInt16LE(44+i*4+2*ch))/32768);
      return max;
    };
    // Separate channels isolate the audible key from the gain of its target.
    const key=signal(i=>i>=12000 && i<24000 ? .8*Math.sin(i*Math.PI/24):0,()=>0);
    const bed=signal(()=>0,i=>.1*Math.sin(i*Math.PI/6));
    const dry=await run([key,bed]);
    assert.deepEqual(await run([key,bed],{}),dry);
    const duck=await run([key,bed],{sidechain:chain.sidechain});
    assert.equal(peak(duck,0),peak(dry,0));
    assert.ok(peak(duck,1)<.05, String(peak(duck,1)));
    assert.ok(peak(duck,1,3000,9000)>.099);
    const muted=await run([{...key,mute:true},bed],{sidechain:chain.sidechain});
    assert.ok(peak(muted,1)>.099);
    const narrow=await run([bed],{imager:{width:0}});
    assert.ok(peak(narrow,0)>.04 && peak(narrow,1)<.06);
    const loud=await run([bed],{maximizer:chain.maximizer});
    assert.ok(peak(loud,1)>.15, String(peak(loud,1)));
    const full=await run([key,bed],chain);
    for (const wav of [duck,narrow,loud,full]) assert.equal(wav.length,dry.length);
    assert.notEqual(loud.readInt16LE(46+4),0);
    assert.ok(peak(full,0)>.6 && peak(full,0)<.9,String(peak(full,0)));
  });

test("worker independently rejects unsafe master requests", {skip:!process.env.PRESSURE_RENDER_BIN}, async t=>{
  const {spawnSync}=await import("node:child_process");
  const cwd=await mkdtemp(join(tmpdir(),"pressure-invalid-"));
  t.after(()=>rm(cwd,{recursive:true,force:true}));
  const tracks=[fixture(.25),fixture(.5)].map(({name,...stem})=>stem);
  const render=master=>spawnSync(process.env.PRESSURE_RENDER_BIN,[],{
    cwd,input:JSON.stringify({tracks,master}),timeout:5000});
  assert.equal(render(chain).status,0);
  for (const master of [{vst:"file"},{imager:{width:-1}},{maximizer:{threshold:-8,ceiling:1}},
      {sidechain:{source:0,target:0,threshold:-30}},{sidechain:{source:2,target:0,threshold:-30}}]) {
    const result=render(master);
    assert.equal(result.status,1);
    assert.equal(result.stdout.length,0);
  }
});

test("insert order, bypass and typed parameters survive cloud validation",()=>{
  const insert={id:"utility",params:{gain:-3},bypass:false};
  const master={chain:[insert,{...insert,bypass:true}]};
  assert.deepEqual(validateMaster(master,1),master);
  for (const bad of [{...insert,id:"file.exe"},{...insert,params:{gain:500}},
    {...insert,params:{unknown:1}},{...insert,bypass:1},{...insert,path:"a"}])
    assert.throws(()=>validateMaster({chain:[bad]},1));
  assert.throws(()=>validateMaster({chain:Array(13).fill(insert)},1));
});
