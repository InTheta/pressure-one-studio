// SPDX-License-Identifier: GPL-3.0-or-later
import {test} from "node:test";
import assert from "node:assert/strict";
import { once } from "node:events";
import { createServer } from "node:http";
import { mkdtemp, rm } from "node:fs/promises";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { worker } from "./render-worker.mjs";
import { nativeRenderer, validateMaster } from "./render.mjs";
import { mobile } from "./mobile.mjs";
import { encode } from "../site/mobile/wav.mjs";
import { Readable } from "node:stream";
import { assertSameBytes } from "./audio-assert.mjs";

// Windows has named pipes instead of socket files.
const socketIn = dir => process.platform === "win32" ? "\\\\.\\pipe\\" + dir.split("\\").at(-1) : join(dir,"render.sock");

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
    const socket=socketIn(dir);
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
    const socket=socketIn(dir);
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
    assertSameBytes(await run([key,bed],{}),dry,"dry render");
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

test("the shipped effect controls match the native worker catalog",
  {skip:!process.env.PRESSURE_RENDER_BIN}, async () => {
    const {execFileSync} = await import("node:child_process");
    const {readFile} = await import("node:fs/promises");
    const native = execFileSync(process.env.PRESSURE_RENDER_BIN, ["--catalog"], { timeout: 10000 });
    const controls = await readFile(new URL("../site/mobile/effects.mjs", import.meta.url), "utf8");
    assertSameBytes(native, Buffer.from(controls.replaceAll("\r\n", "\n")), "regenerate effects.mjs with pressure-render --catalog");
  });

async function insertRenderer(t) {
  const dir = await mkdtemp(join(tmpdir(),"pressure-fx-"));
  const socket = socketIn(dir), server = worker(process.env.PRESSURE_RENDER_BIN);
  server.listen(socket);
  await once(server,"listening");
  t.after(async () => { server.close(); await rm(dir,{recursive:true,force:true}); });
  return nativeRenderer(socket);
}

test("every Cloud insert renders through the native worker, honors bypass and responds to its controls",
  {skip:!process.env.PRESSURE_RENDER_BIN}, async t => {
    const { effects } = await import("../site/mobile/effects.mjs");
    const run = await insertRenderer(t);
    // Asymmetric lows, mids, sibilance and short attacks exercise stereo and dynamics processors.
    const tone = (i, hz) => Math.sin(2*Math.PI*hz*i/48000);
    const envelope = i => i%12000 < 6000 ? 1 : .1;
    const tracks = [signal(i=>envelope(i)*(.35*tone(i,80)+.24*tone(i,700)+.18*tone(i,7400)),
      i=>envelope(i)*(.23*tone(i,110)+.13*tone(i,2200)+.16*tone(i,10500)))];
    const dry = await run(tracks);
    // The LFO has no modulation target here and Match EQ has no reference input.
    // Both must pass audio through unchanged until a route is supplied.
    const edits = {
      utility:{gain:-9}, "auto-pan":{amount:.95}, lfo:{depth:.5}, "dj-eq":{lowKill:1},
      eq:{a1Frequency:550,a1Gain:-12}, "vinyl-distortion":{tracingDrive:.96},
      overdrive:{drive:.95}, saturator:{drive:15}, compressor:{threshold:-36},
      multiband:{midGain:-10}, gate:{threshold:-9}, "de-esser":{threshold:-45},
      "bass-control":{threshold:-42}, "transient-shaper":{body:-9}, airlift:{effect:1,amount:.85},
      imager:{midWidth:0}, "stem-eq":{mid:-9}, "six-band":{band1Gain:-9},
      "match-eq":{tilt:2}, clarity:{threshold:-5}, "spectral-balance":{tilt:-2},
      exciter:{drive:26}, unlimiter:{boost:10}, "vintage-compressor":{threshold:-36},
      "vintage-eq":{lowBoost:9}, "vintage-limiter":{drive:16}, "vintage-tape":{drive:12},
      maximizer:{threshold:-10}, "vintage-filter":{cutoff:350}, limiter:{threshold:-12},
      delay:{mix:.9}, reverb:{mix:.85}, "dub-roll":{drive:.85,echo:.5},
    };
    assert.deepEqual(effects.map(d=>d.id).sort(),Object.keys(edits).sort());
    for (const {id,params} of effects) await t.test(id,async () => {
      const defaults = Object.fromEntries(params.map(p=>[p.id,p.default]));
      const insert = {id,params:{...defaults,...edits[id]},bypass:false};
      const render = changes => run(tracks,{chain:[{...insert,...changes}]});
      assertSameBytes(await render({bypass:true}),dry,id+" bypass");
      const wet = await render({}), initial = await render({params:defaults});
      if (id==="lfo" || id==="match-eq") {
        assertSameBytes(initial,dry,"unrouted "+id);
        return assertSameBytes(wet,dry,"unrouted "+id);
      }
      let peak=0, delta=0, response=0;
      for (let i=44;i<dry.length;i+=2) {
        const sample=wet.readInt16LE(i);
        peak=Math.max(peak,Math.abs(sample));
        delta+=Math.abs(sample-dry.readInt16LE(i));
        response+=Math.abs(sample-initial.readInt16LE(i));
      }
      assert.ok(peak>100 && delta>dry.length && response>dry.length,
        id+" peak "+peak+", change from dry "+delta+", parameter response "+response);
    });
  });

test("LFO routing changes balance, gain and width, with dry bypass and no stale target",
  {skip:!process.env.PRESSURE_RENDER_BIN}, async t => {
    const run = await insertRenderer(t);
    const tracks = [signal(i=>.2*Math.sin(i*Math.PI/24),i=>.2*Math.sin(i*Math.PI/48))];
    const dry = await run(tracks);
    const insert = {id:"lfo",bypass:false,params:{rate:2,depth:1}};
    const render = options => run(tracks,{chain:[{...insert,...options}]});
    for (const modulate of ["balance","gain","width"]) {
      assertSameBytes(await render({modulate,bypass:true}),dry,"bypass "+modulate);
      const wet = await render({modulate});
      // Whole periods in each 20 ms block. A fixed gain or constant channel
      // imbalance cannot satisfy a time-varying modulation assertion.
      const levels=[];
      for (let start=4800; start<48000; start+=960) {
        let left=0,right=0;
        for (let i=start;i<start+960;i++) {
          left+=wet.readInt16LE(44+4*i)**2;
          right+=wet.readInt16LE(46+4*i)**2;
        }
        levels.push(modulate==="balance" ? (left-right)/(left+right) : left+right);
      }
      const low=Math.min(...levels),high=Math.max(...levels);
      assert.ok(modulate==="balance" ? low<-.05 && high>.05 : high>low*1.1,
        modulate+" min "+low+" max "+high);
    }
    await assert.rejects(render({modulate:"pan"}),/LFO target/);
    await assert.rejects(render({id:"utility",params:{},modulate:"balance"}),/LFO target/);
    assertSameBytes(await render({}),dry,"unmapped LFO");
  });

test("Match EQ follows the post-fader reference only while it is audible",
  {skip:!process.env.PRESSURE_RENDER_BIN}, async t => {
    const run = await insertRenderer(t);
    const low = signal(i=>.25*Math.sin(i*Math.PI/200),()=>0);
    const high = signal(()=>0,i=>.25*Math.sin(i*Math.PI/5));
    const insert = {id:"match-eq",reference:0,bypass:false,params:{amount:1,range:10,response:.04}};
    const match = (source,options={}) => run([source,high],{chain:[{...insert,...options}]});
    const dry = await run([low,high]);
    const leftKey = await match(low), rightKey = await match(low,{reference:1});
    const energy = (bytes,ch) => {
      let sum=0;
      for (let i=24000;i<48000;i++) sum+=bytes.readInt16LE(44+4*i+2*ch)**2;
      return sum;
    };
    assert.ok(energy(leftKey,1)<energy(dry,1)*.8,"low reference should attenuate high band");
    assert.ok(energy(rightKey,0)<energy(dry,0)*.8,"high reference should attenuate low band");
    assertSameBytes(await match(low,{bypass:true}),dry,"bypassed reference");
    for (const source of [{...low,gain:0},{...low,mute:true}])
      assertSameBytes(await match(source),await run([source,high]),"silent reference");
    for (const options of [{reference:2},{reference:-1},{reference:.5},{id:"clarity"}])
      await assert.rejects(match(low,options),/reference/);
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

test("output limits admit the longest arrangement with its tail and nothing longer", async t=>{
  const dir=await mkdtemp(join(tmpdir(),"pressure-limit-"));
  const socket=socketIn(dir);
  let output;
  const server=createServer((req,res)=>{ req.resume(); req.on("end",()=>res.writeHead(200).end(output)); });
  server.listen(socket);
  await once(server,"listening");
  t.after(async()=>{server.close();await rm(dir,{recursive:true,force:true})});
  const run=nativeRenderer(socket), tracks=[fixture(.25)], longest=390*48000;
  const wav=frames=>{
    const data=Buffer.alloc(44+frames*4);
    data.write("RIFF"); data.writeUInt32LE(data.length-8,4); data.write("WAVE",8);
    data.writeUInt16LE(2,22); data.writeUInt32LE(48000,24); data.writeUInt16LE(16,34);
    return data;
  };
  const flac=(frames,{rate=48000,channels=2,bits=24,size=4096}={})=>{
    const data=Buffer.alloc(size);
    data.write("fLaC"); data.writeUInt32BE(0x80000022,4);
    data.writeUInt32BE((rate*4096+(channels-1)*512+(bits-1)*16+Math.floor(frames/2**32))>>>0,18);
    data.writeUInt32BE(frames%2**32,22);
    return data;
  };
  output=wav(longest);
  assert.equal((await run(tracks)).length,74880044);
  output=wav(longest+1);
  await assert.rejects(run(tracks),/output limit/);
  output=flac(longest,{size:longest*6+4096});
  assert.equal((await run(tracks,undefined,"flac")).length,output.length);
  for (const bad of [flac(longest+1),flac(0),flac(2**32+48000),flac(48000,{rate:44100}),flac(48000,{channels:1}),flac(48000,{bits:16}),
      flac(48000).subarray(0,47),Buffer.alloc(4096)]) {
    output=bad;
    await assert.rejects(run(tracks,undefined,"flac"),/invalid FLAC render/);
  }
  output=flac(longest,{size:119000001});
  await assert.rejects(run(tracks,undefined,"flac"),/output limit/);
});

test("the longest mix keeps its reverb tail in both formats within the worker's limits",
  {skip:!process.env.PRESSURE_RENDER_BIN},async t=>{
    const dir=await mkdtemp(join(tmpdir(),"pressure-tail-"));
    const socket=socketIn(dir);
    const server=worker(process.env.PRESSURE_RENDER_BIN);
    server.listen(socket);
    await once(server,"listening");
    t.after(async()=>{server.close();await rm(dir,{recursive:true,force:true})});
    const run=nativeRenderer(socket);
    // Noise does not compress, so the FLAC is as large as one can be.
    let seed=1;
    const noise=()=>((seed=Math.imul(seed,1103515245)+12345|0)/2**31)*.9;
    const channels=[0,1].map(()=>Float32Array.from({length:480000},noise));
    const track={gain:1,mute:false,solo:false,
      audio:Buffer.from(encode({length:480000,sampleRate:48000,getChannelData:ch=>channels[ch]})).toString("base64"),
      clips:Array.from({length:36},(_,i)=>({start:i*10,offset:0,length:10}))};
    const reverb={chain:[{id:"reverb",params:{decay:60},bypass:false}]};
    for (const format of ["wav","flac"]) {
      const began=performance.now();
      const data=await run([track],reverb,format);
      const frames=format==="wav" ? (data.length-44)/4 : data.readUInt32BE(22);
      t.diagnostic(format+" "+frames/48000+" s, "+data.length+" bytes, "+Math.round(performance.now()-began)+" ms");
      assert.ok(frames>385*48000 && frames<=390*48000,String(frames/48000));
      assert.ok(data.length<119000000);
    }
    const dry=await run([track],{chain:[{...reverb.chain[0],bypass:true}]});
    assert.equal(dry.length,44+360*48000*4);
  });
