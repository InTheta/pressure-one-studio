// SPDX-License-Identifier: GPL-3.0-or-later
// Isolated HTTP fixture. No persisted accounts, MongoDB connection or outbound calls.
import test from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { once } from "node:events";
import { MongoClient, BSON } from "mongodb";
import { accountServer } from "./server.mjs";
import { desktopStorage } from "./desktop.mjs";
import { inspectAudio, budget } from "../site/mobile/wav.mjs";
import { assertSameAudioString, assertSameBytes } from "./audio-assert.mjs";

const sha = body => createHash("sha256").update(body).digest("hex");
const alice = { authorization: "Bearer alice" };
const bob = { authorization: "Bearer bob" };
const origin = "https://mobile.pressureone.app";
const browser = { origin, "content-type":"application/json", "x-pressure-owner":"alice",
  cookie:"__Host-pressure-mobile=alice" };

async function fixture() {
  const rows = new Map();
  const db = new MongoClient("mongodb://127.0.0.1:1").db("offline");
  const projects = {
    find({ owner, _id }, { projection }) {
      return { sort() { return this; }, async toArray() {
        return [...rows.values()].filter(r => r.owner === owner && (!_id || _id.$in.includes(r._id)))
          .map(({ name, slot, revision, tracks }) => projection["tracks.name"] ?
            { name, slot, revision, tracks: tracks.map(({name}) => ({name})) } : { slot });
      }};
    },
    async findOne({ _id, owner, revision }) {
      const row = rows.get(_id);
      if (row && row.owner === owner && (!revision || row.revision === revision))
        return BSON.deserialize(BSON.serialize(row));
    },
    async replaceOne({ _id, owner, revision }, row) {
      const existing=rows.get(_id);
      if (existing?.owner!==owner || existing.revision!==revision) return {matchedCount:0};
      rows.set(_id,BSON.deserialize(BSON.serialize(row)));
      return {matchedCount:1};
    },
    async insertOne(row) {
      if (rows.has(row._id)) throw Object.assign(Error(), { code: 11000 });
      rows.set(row._id, BSON.deserialize(BSON.serialize(row)));
    },
  };
  db.collection = name => name === "mobileProjects" ? projects : { find: () => [] };
  let checks = 0;
  const status = async ({token}) => ["alice","bob"].includes(token) || token === "revoked" && !checks++ ?
    { owner:token, expires:Date.now()+60000 } : {};
  const server = accountServer(status, projects, origin, undefined, await desktopStorage(db));
  server.prependListener("request", req => { req.headers["cf-connecting-ip"]="192.0.2.1"; });
  server.listen(0,"127.0.0.1");
  await once(server, "listening");
  const base = "http://127.0.0.1:" + server.address().port + "/v1/";
  return { rows, base, server, load: slot => fetch(base+"mobile", { method:"POST", headers:browser,
    body:JSON.stringify({action:"load", slot}) }) };
}

if (process.argv[2] === "rust-fixture") {
  const {server,base,load}=await fixture();
  console.log(base+"desktop");
  process.stdin.once("data", async () => {
    const mix = await (await load(0)).json();
    console.log(sha(Buffer.from(mix.tracks[0].audio,"base64")));
    server.close();
  });
  process.stdin.once("end", () => server.close());
} else test("desktop MP3 to web and back, private and revision-bound", async t => {
  const {server,base,rows,load}=await fixture();
  t.after(()=>server.close());
  const url = base+"desktop/mixes";
  const frame=Buffer.alloc(384);
  frame.set([255,251,148,0]);
  const audio=Buffer.concat(Array(40).fill(frame));
  const post=(body,extra={})=>fetch(url,{method:"POST",headers:{...alice,"content-type":"audio/mpeg",
    "x-project-name":Buffer.from("Private fixture").toString("base64"),"x-project-sha256":sha(body),...extra},body});
  assert.equal((await fetch(url)).status,401);
  assert.equal((await post(audio,{origin})).status,400);
  assert.equal((await post(audio,{cookie:"x"})).status,400);
  assert.equal((await post(audio,{"x-project-sha256":"0".repeat(64)})).status,422);
  assert.equal((await post(audio,{authorization:"Bearer revoked"})).status,401);
  assert.equal((await post(Buffer.concat([Buffer.from([73,68,51,4,0,0,0,0,0,0]),audio]))).status,400);
  assert.equal((await post(Buffer.alloc(budget+1))).status,413);
  assert.equal((await post(Buffer.concat(Array(15001).fill(frame)))).status,400);
  assert.equal(rows.size,0);
  const first=await post(audio);
  assert.equal(first.status,201);
  const {slot, revision}=await first.json();
  assert.equal(rows.get("alice/0").tracks[0].audio._bsontype,"Binary");
  const mobile=await (await load(slot)).json();
  assert.equal(mobile.name,"Private fixture");
  assertSameAudioString(mobile.tracks[0].audio,audio.toString("base64"),"mobile track audio");
  assert.equal(inspectAudio(Buffer.from(mobile.tracks[0].audio,"base64")).frames,40*1152);
  const list=async headers=>(await (await fetch(url,{headers})).json()).mixes;
  assert.deepEqual(await list(bob),[]);
  assert.deepEqual(await list(alice),[{slot,revision,name:"Private fixture",tracks:[{name:"Stereo mix"}]}]);
  const get=(headers,r=revision)=>fetch(url+"/"+slot+"/"+r+"/0",{headers});
  assert.equal((await get(bob)).status,404);
  assert.equal((await get(alice,"0".repeat(36))).status,404);
  const saved=await get(alice);
  assert.equal(saved.headers.get("cache-control"),"no-store");
  assert.equal(saved.headers.get("x-project-sha256"),sha(audio));
  assertSameBytes(Buffer.from(await saved.arrayBuffer()), audio, "saved MP3");
  const multi={"content-type":"application/vnd.pressure.mp3-stems"};
  const size=Buffer.alloc(4);
  size.writeUInt32LE(audio.length);
  const part=Buffer.concat([size,audio]);
  for(const bad of [part,Buffer.concat([part,size]),Buffer.concat(Array(9).fill(part)),Buffer.from([255,255,255,255])])
    assert.equal((await post(bad,multi)).status,400);
  assert.equal(rows.size,1);
  const results = await Promise.all(Array.from({length:9},()=>post(audio)));
  assert.equal(results.filter(r=>r.status===201).length,7);
  assert.equal(results.filter(r=>r.status===409).length,2);
  assert.equal(rows.size,8);
  assert.equal(rows.get("alice/0").revision,revision);
});

if (process.argv[2] !== "rust-fixture") test("a desktop stem bundle stays ordered, private and intact after a routed Cloud save", async t => {
  const {server,base,rows,load}=await fixture();
  t.after(()=>server.close());
  const url=base+"desktop/mixes";
  const stems=Array.from({length:8},(_,index)=>{
    const frame=Buffer.alloc(384);
    frame.set([255,251,148,0]);
    frame[250]=index;
    return Buffer.concat(Array(40+index).fill(frame));
  });
  const bytes=Buffer.concat(stems.flatMap(stem=>{
    const size=Buffer.alloc(4);
    size.writeUInt32LE(stem.length);
    return [size,stem];
  }));
  const post=await fetch(url,{method:"POST",headers:{...alice,"content-type":"application/vnd.pressure.mp3-stems",
    "x-project-name":Buffer.from("Eight stems").toString("base64"),"x-project-sha256":sha(bytes)},body:bytes});
  assert.equal(post.status,201);
  const {slot,revision}=await post.json();
  const mix=await (await load(slot)).json();
  assert.equal(mix.revision,revision);
  assert.equal(mix.tracks.length,stems.length);
  for (const [i,track] of mix.tracks.entries()) {
    assertSameAudioString(track.audio,stems[i].toString("base64"),"stem "+i);
    assert.equal(track.name,"Stem "+(i+1));
    assert.equal(track.audioSha256,undefined);
    assert.equal(rows.get("alice/"+slot).tracks[i].audioSha256,sha(stems[i]));
  }
  const save=async()=>fetch(base+"mobile/save",{method:"POST",headers:browser,body:JSON.stringify({
    ...mix,action:"save",master:{chain:[{id:"match-eq",params:{amount:.8},bypass:false,reference:7}]},
  })});
  // Storage checksums are derived from the bytes, never trusted from an HTTP body.
  mix.tracks[1].audioSha256="0".repeat(64);
  const updated=await save();
  assert.equal(updated.status,200);
  const {revision:next}=await updated.json();
  assert.equal((await save()).status,409);
  const get=(index,headers=alice,rev=next)=>fetch(url+"/"+slot+"/"+rev+index,{headers});
  assert.equal((await get("/1",bob)).status,404);
  assert.equal((await get("/1",alice,revision)).status,404);
  const manifest=await (await get("")).json();
  assert.deepEqual(manifest.unsupported,["master"]);
  assert.ok(manifest.tracks.every(track=>track.audioSha256===undefined));
  assert.equal((await (await load(slot)).json()).tracks[1].audioSha256,undefined);
  assert.equal(manifest.routing.master.chain[0].reference,7);
  for (const [i,stem] of stems.entries()) {
    const file=await get("/"+i);
    assert.equal(file.headers.get("x-project-sha256"),sha(stem));
    assertSameBytes(Buffer.from(await file.arrayBuffer()),stem,"stem "+i);
  }
  // A valid replacement frame still parses. The stored digest must catch the change.
  const stored=rows.get("alice/"+slot).tracks[1];
  stored.audio.buffer[250]^=1;
  assert.equal((await load(slot)).status,422);
  assert.equal((await get("")).status,422);
  const damaged=await get("/1");
  assert.equal(damaged.status,422);
  assert.equal(damaged.headers.has("x-project-sha256"),false);
});

if (process.argv[2] !== "rust-fixture") test("revocation while fetching a saved revision withholds the response", async t => {
  for (const target of ["list","manifest","stem","mobile"]) {
    const {server,base,rows}=await fixture();
    t.after(()=>server.close());
    const frame=Buffer.alloc(384);
    frame.set([255,251,148,0]);
    const revision="11111111-1111-4111-8111-111111111111";
    rows.set("revoked/0",{_id:"revoked/0",owner:"revoked",slot:0,revision,name:"Fixture",
      tracks:[{name:"Track",gain:1,mute:false,solo:false,audio:Buffer.concat([frame,frame]).toString("base64")}]});
    const suffix=target==="list"?"":"/0/"+revision+(target==="stem"?"/0":"");
    const res=target==="mobile"?
      await fetch(base+"mobile",{method:"POST",headers:{...browser,cookie:"__Host-pressure-mobile=revoked","x-pressure-owner":"revoked"},
        body:JSON.stringify({action:"load",slot:0})}) :
      await fetch(base+"desktop/mixes"+suffix,{headers:{authorization:"Bearer revoked"}});
    assert.equal(res.status,401,target);
    assert.equal(res.headers.has("x-project-sha256"),false);
  }
});

if (process.argv[2] !== "rust-fixture") test("a saved web arrangement reaches the desktop with its unsupported parts named", async t => {
  const {server,base,rows}=await fixture();
  t.after(()=>server.close());
  const frame=Buffer.alloc(384);
  frame.set([255,251,148,0]);
  const audio=Buffer.concat(Array(125).fill(frame)).toString("base64"); // 3 s
  const revision="11111111-1111-4111-8111-111111111111";
  const plain={_id:"alice/2",owner:"alice",slot:2,revision,name:"Edited",
    tracks:[{name:"Drums",gain:.5,mute:false,solo:true,audio,
      clips:[{start:1,offset:0,length:1},{start:4,offset:1.5,length:1.5}]},
      {name:"Bass",gain:1.5,mute:true,solo:false,audio}]};
  const get=(headers=alice,r=revision)=>fetch(base+"desktop/mixes/2/"+r,{headers});
  const read=async row=>{ rows.set(row._id,row); const res=await get(); assert.equal(res.status,200); return res.json(); };
  assert.deepEqual(await read(plain),{name:"Edited",unsupported:[],tracks:[
    {name:"Drums",gain:.5,mute:false,solo:true,seconds:3,clips:plain.tracks[0].clips},
    {name:"Bass",gain:1.5,mute:true,solo:false,seconds:3,clips:[{start:0,offset:0,length:3}]}]});
  assert.equal((await get({})).status,401);
  assert.equal((await get(bob)).status,404);
  assert.equal((await get(alice,"0".repeat(36))).status,404);
  const imager={width:1.2}, sidechain={source:0,target:1,threshold:-20};
  const delay={type:"delay",gain:1,mute:false,params:{time:.3,feedback:.2}};
  const master={imager,sidechain,chain:[{id:"utility",params:{gain:-3},bypass:true}]};
  const routed=await read({...plain,master,returns:[delay],tracks:[{...plain.tracks[0],sends:[.4]},plain.tracks[1]]});
  assert.deepEqual(routed.routing,{master,returns:[delay],sends:[[.4],null]});
  assert.deepEqual(routed.unsupported,["master","sidechain","returns"]); // version-one desktop
  const unsupported=async extra=>(await read({...plain,...extra})).unsupported;
  assert.deepEqual(await unsupported({master:{chain:[]},returns:[]}),[]);
  assert.deepEqual(await unsupported({master:{imager}}),["master"]);
  assert.deepEqual(await unsupported({master:{sidechain},returns:[delay]}),["sidechain","returns"]);
  assert.deepEqual(await unsupported({later:1}),["other"]);
  assert.deepEqual(await unsupported({tracks:[{...plain.tracks[1],notes:[]}]}),["other"]);
  assert.equal((await read({...plain,tempo:93.5})).tempo,93.5);
  rows.set(plain._id,{...plain,tracks:[{name:"Keys",notes:[]}]});
  assert.equal((await get()).status,422);
});
