// SPDX-License-Identifier: GPL-3.0-or-later
import test from "node:test";
import assert from "node:assert/strict";
import { once } from "node:events";
import { createHash } from "node:crypto";
import { ObjectId } from "mongodb";
import { desktopStorage } from "./desktop.mjs";
import { accountServer } from "./server.mjs";
import { isolatedMongo } from "./mongo-fixture.mjs";

const origin="https://mobile.pressureone.app";
const web={origin,cookie:"__Host-pressure-mobile=alice","x-pressure-owner":"alice"};
const native={authorization:"Bearer alice"};
const size=16*1024*1024;
const sha=bytes=>createHash("sha256").update(bytes).digest("hex");
const name="Draft 01.p1copy";

async function setup(t) {
  const { db }=await isolatedMongo(t);
  let revokeIn=Infinity;
  const auth=async ({token})=>--revokeIn<=0 || !["alice","bob"].includes(token) ? {} :
    {owner:token,expires:Date.now()+60000};
  const server=accountServer(auth,db.collection("mobileProjects"),origin,undefined,await desktopStorage(db));
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  t.after(()=>server.close());
  const base="http://127.0.0.1:"+server.address().port+"/v1/";
  const send=(route,headers=native,method="GET",body)=>fetch(base+route,{method,
    headers:{"cf-connecting-ip":"192.0.2.1",...headers},body,duplex:"half"});
  const start=(route,bytes,sha256,headers=native,extra={})=>send(route+"/uploads",
    {...headers,"content-type":"application/json"},"POST",JSON.stringify({name,bytes,sha256,...extra}));
  const put=(route,id,n,bytes,headers=native)=>send(route+"/uploads/"+id+"/"+n,
    {...headers,"content-type":"application/octet-stream"},"PUT",bytes);
  return {db,send,start,put,revoke:n=>{revokeIn=n;}};
}

test("streamed edge requests work without Content-Length and still enforce exact part sizes",
  {skip:!process.env.MONGOD},async t=>{
    const {send,put}=await setup(t);
    const stream=async function*(data){ yield data.subarray(0,3); yield data.subarray(3); };
    const bytes=Buffer.from("a streamed upload");
    const begin=data=>send("mobile/uploads",{...web,"content-type":"application/json"},"POST",stream(data));
    assert.equal((await begin(Buffer.alloc(2049))).status,413);
    const created=await begin(Buffer.from(JSON.stringify({name,bytes:bytes.length,sha256:sha(bytes)})));
    assert.equal(created.status,201);
    const {id}=await created.json();
    for (const length of [bytes.length-1,bytes.length+1])
      assert.equal((await put("mobile",id,0,stream(Buffer.alloc(length)),web)).status,400);
    const result=await put("mobile",id,0,stream(bytes),web);
    assert.equal(result.status,201);
    assert.deepEqual(Buffer.from(await (await send("desktop/projects/"+id)).arrayBuffer()),bytes);
  });

test("native and browser archive routes do not mix credentials or account owners",
  {skip:!process.env.MONGOD},async t=>{
    const {send,start,put}=await setup(t);
    const bytes=Buffer.from("private test bytes");
    const hash=sha(bytes);
    for (const headers of [{...web,origin:"https://other.invalid"},{...web,"sec-fetch-site":"cross-site"},
      {...web,...native},{cookie:web.cookie,"x-pressure-owner":"alice"}])
      assert.equal((await start("mobile",bytes.length,hash,headers)).status,403);
    for (const headers of [{...web,"x-pressure-owner":"bob"},{...web,cookie:web.cookie+"; __Host-pressure-logout=1"},
      {...web,cookie:web.cookie+"; __Host-pressure-mobile=bob"},{origin}])
      assert.equal((await start("mobile",bytes.length,hash,headers)).status,401);
    assert.equal((await send("desktop/projects",web)).status,400);
    assert.equal((await send("mobile/projects",native)).status,403);
    assert.equal((await send("mobile/projects",{...web,origin:"https://other.invalid"})).status,403);
    for (const extra of [{name:"../file"},{name:""},{name:"a".repeat(256)},{bytes:1.5},{bytes:0},{sha256:"x"}])
      assert.equal((await start("desktop",bytes.length,hash,native,extra)).status,400);
    assert.equal((await start("mobile",size*16+1,hash,web)).status,413);
    const created=await start("mobile",bytes.length,hash,web);
    assert.equal(created.status,201);
    const {id}=await created.json();
    assert.match(id,/^[0-9a-f]{24}$/);
    const bob={authorization:"Bearer bob"};
    assert.equal((await put("desktop",id,0,bytes,bob)).status,404);
    assert.equal((await put("mobile",id,0,bytes,{...web,"x-pressure-owner":"bob"})).status,401);
    const saved=await put("mobile",id,0,bytes,web);
    assert.equal(saved.status,201);
    const {received,project}=await saved.json();
    assert.deepEqual([received,project.id,project.name,project.sha256],[bytes.length,id,name,hash]);
    assert.deepEqual((await (await send("desktop/projects")).json()).projects,[project]);
    assert.equal((await send("desktop/projects/"+id,bob)).status,404);
    assert.deepEqual((await (await send("desktop/projects",bob)).json()).projects,[]);
    assert.equal(sha(Buffer.from(await (await send("desktop/projects/"+id)).arrayBuffer())),hash);
    assert.equal((await send("mobile/projects/"+id,{...web,"x-pressure-owner":"bob"})).status,401);
  });

test("sequential archive parts survive restart and exact replay without duplicate publication",
  {skip:!process.env.MONGOD},async t=>{
    const {db,send,start,put}=await setup(t);
    const first=Buffer.alloc(size,39),last=Buffer.from("tail");
    const hash=createHash("sha256").update(first).update(last).digest("hex");
    const {id}=await (await start("desktop",size+last.length,hash)).json();
    assert.equal((await put("desktop",id,1,last)).status,409);
    assert.equal((await put("desktop",id,0,last)).status,400);
    const both=await Promise.all([put("desktop",id,0,first),put("desktop",id,0,first)]);
    assert.ok(both.some(r=>r.status===200));
    assert.ok(both.every(r=>[200,409].includes(r.status)));
    assert.equal(await db.collection("desktopArchives.chunks").countDocuments(),16);
    assert.deepEqual(await (await put("desktop",id,0,first)).json(),{received:size});
    first[0]^=1;
    assert.equal((await put("desktop",id,0,first)).status,409);
    assert.deepEqual((await (await send("mobile/projects",web)).json()).projects,[]);
    assert.equal((await send("mobile/projects/"+id,web)).status,404);
    await desktopStorage(db);
    const final=await put("desktop",id,1,last);
    assert.equal(final.status,201);
    const result=await final.json();
    assert.equal(result.received,size+last.length);
    assert.deepEqual(await (await put("desktop",id,1,last)).json(),result);
    assert.equal((await put("desktop",id,1,Buffer.from("fail"))).status,409);
    assert.deepEqual((await (await send("mobile/projects",web)).json()).projects,[result.project]);
    const download=await send("mobile/projects/"+id,{cookie:web.cookie,"x-pressure-owner":"alice"});
    assert.equal(download.headers.get("x-project-sha256"),hash);
    assert.equal(download.headers.get("cache-control"),"no-store");
    assert.equal(sha(Buffer.from(await download.arrayBuffer())),hash);
  });

test("archive quota includes pending copies; mismatch, expiration and revocation leave no published bytes",
  {skip:!process.env.MONGOD},async t=>{
    const {db,send,start,put,revoke}=await setup(t);
    const bytes=Buffer.from("fixture");
    const catalog=db.collection("desktopCatalog");
    const empty=async()=>{
      for(const suffix of ["files","chunks"])assert.equal(await db.collection("desktopArchives."+suffix).countDocuments(),0);
      const row=await catalog.findOne({_id:"alice"});
      assert.deepEqual([row.projects,row.pending,row.deleting,row.uploads],[[],[],[],{}]);
    };
    const bad=await (await start("desktop",bytes.length,"0".repeat(64))).json();
    assert.equal((await put("desktop",bad.id,0,bytes)).status,422);
    await empty();
    const {id}=await (await start("desktop",bytes.length,sha(bytes))).json();
    revoke(3);
    assert.equal((await put("desktop",id,0,bytes)).status,401);
    revoke(Infinity);
    await empty();
    const stale=ObjectId.createFromTime(Math.floor(Date.now()/1000)-3800);
    await catalog.updateOne({_id:"alice"},{$push:{pending:stale},$set:{["uploads."+stale]:{received:1}}});
    const expired=ObjectId.createFromTime(Math.floor(Date.now()/1000)-3700);
    await catalog.updateOne({_id:"alice"},{$push:{pending:expired},$set:{
      ["uploads."+expired]:{received:0,name,bytes:bytes.length,sha256:sha(bytes)},
    }});
    assert.equal((await put("desktop",expired,0,bytes)).status,410);
    await db.collection("desktopArchives.chunks").insertOne({files_id:stale,n:0,data:bytes});
    await desktopStorage(db);
    await empty();
    await catalog.updateOne({_id:"alice"},{$set:{pending:[new ObjectId()]}});
    const results=await Promise.all([start("desktop",1,sha(bytes)),start("mobile",1,sha(bytes),web)]);
    assert.deepEqual(results.map(r=>r.status).sort(),[201,409]);
    revoke(2);
    assert.equal((await send("desktop/projects")).status,401);
  });

test("native tiers reserve bytes across clients and preserve reads after downgrade", {skip:!process.env.MONGOD}, async t=>{
  const {db,send,start,put}=await setup(t);
  const catalog=db.collection("desktopCatalog"), bytes=Buffer.from("fixture"), digest=sha(bytes);
  const {id}=await (await start("desktop",bytes.length,digest)).json();
  assert.equal((await put("desktop",id,0,bytes)).status,201);
  const key={_id:"alice"};
  assert.equal((await start("mobile",192*1024*1024+1,digest,web,{storageTier:"expanded"})).status,409);
  const row=await catalog.findOne(key);
  assert.deepEqual(row.reservedBytes,{});
  const base=row.projects[0];
  const used=Array.from({length:4},(_,i)=>({id:new ObjectId().toHexString(),bytes:256*1024*1024-(i?0:2*bytes.length)}));
  await catalog.updateOne(key,{$push:{projects:{$each:used}}});
  const results=await Promise.all([start("mobile",bytes.length,digest,web),start("desktop",bytes.length,digest)]);
  assert.deepEqual(results.map(r=>r.status).sort(),[201,409]);
  assert.equal((await start("desktop",1,digest,native,{storageTier:"expanded"})).status,409);
  const legacy={...native,"content-type":"application/octet-stream","x-project-name":Buffer.from(name).toString("base64"),
    "x-project-sha256":digest};
  assert.equal((await send("desktop/save",legacy,"POST",bytes)).status,409);
  await catalog.updateOne(key,{$set:{storageTier:"expanded"}});
  assert.equal((await send("desktop/save",legacy,"POST",bytes)).status,201);
  await catalog.updateOne(key,{$set:{storageTier:"unknown",projects:[base,...Array(7).fill({bytes:1})],pending:[],reservedBytes:{}}});
  assert.equal((await start("mobile",1,digest,web)).status,409);
  assert.deepEqual(Buffer.from(await (await send("desktop/projects/"+id)).arrayBuffer()),bytes);
});

// Opt in to the disk-heavy limit case when qualifying an archive release.
test("the full 256 MiB copy round-trips as sixteen bounded parts", {
  skip:!process.env.MONGOD || process.env.PRESSURE_LARGE_ARCHIVE_TEST!=="1",
},async t=>{
  const {db,send,start,put}=await setup(t);
  await db.collection("desktopCatalog").insertOne({_id:"alice",storageTier:"expanded",projects:[],pending:[]});
  const part=Buffer.alloc(size), hash=createHash("sha256");
  for (let i=0;i<16;i++) { part.fill(i); hash.update(part); }
  const expected=hash.digest("hex");
  const {id}=await (await start("desktop",16*size,expected)).json();
  for (let i=0;i<16;i++) {
    const response=await put("desktop",id,i,part.fill(i));
    assert.equal(response.status,i===15 ? 201 : 200);
    const {received,project}=await response.json();
    assert.equal(received,(i+1)*size);
    if (i===15) assert.equal(project.sha256,expected);
    else assert.equal(project,undefined);
  }
  const response=await send("mobile/projects/"+id,web);
  assert.equal(response.status,200);
  assert.equal(response.headers.get("content-length"),String(16*size));
  const check=createHash("sha256");
  for await (const segment of response.body)check.update(segment);
  assert.equal(check.digest("hex"),expected);
});

test("desktop reservation resumes in browser after interruption and returns one owner-bound receipt",
  {skip:!process.env.MONGOD},async t=>{
    const {inspectCopy}=await import("../site/mobile/native-copies.mjs");
    const {send,start,put,revoke}=await setup(t);
    const doc=Buffer.from(JSON.stringify({format:"suhina",version:34,project:{
      contents:[{file:"Audio/0.wav"}],tracks:[{name:"Synth"}],transport:{tempo_bpm:129},
    }}));
    const header=Buffer.alloc(12);
    header.write("P1COPY1\n");
    header.writeUInt32LE(doc.length,8);
    const audio=Buffer.alloc(size,37);
    audio.write("RIFF");
    audio.write("WAVE",8);
    const block=Buffer.alloc(5);
    block[0]=1;
    block.writeUInt32LE(audio.length,1);
    const bytes=Buffer.concat([header,doc,block,audio]);
    const first=bytes.subarray(0,size),tail=bytes.subarray(size);
    const {id}=await (await start("desktop",bytes.length,sha(bytes))).json();
    assert.deepEqual(await (await put("desktop",id,0,first)).json(),{received:size});
    async function* interrupted(){ yield tail.subarray(0,-1); }
    assert.equal((await put("mobile",id,1,interrupted(),web)).status,400);
    revoke(2);
    assert.equal((await put("mobile",id,1,tail,web)).status,401);
    revoke(Infinity);
    const bob={...web,cookie:"__Host-pressure-mobile=bob","x-pressure-owner":"bob"};
    assert.equal((await put("mobile",id,1,tail,bob)).status,404);
    assert.deepEqual((await (await send("desktop/projects")).json()).projects,[]);
    const pending=(await (await send("mobile/projects",web)).json()).quota;
    assert.deepEqual([pending.pendingCount,pending.pendingBytes,pending.usedBytes],[1,bytes.length,0]);
    const other=(await (await send("mobile/projects",bob)).json()).quota;
    assert.deepEqual([other.pendingCount,other.pendingBytes,other.usedBytes],[0,0,0]);
    const saved=await put("mobile",id,1,tail,web);
    assert.equal(saved.status,201);
    const receipt=await saved.json();
    assert.equal(receipt.project.sha256,sha(bytes));
    assert.equal(receipt.project.id,id);
    assert.equal(receipt.received,bytes.length);
    assert.equal((await put("mobile",id,1,tail,bob)).status,404);
    assert.equal((await send("mobile/projects/"+id,bob)).status,404);
    revoke(3);
    assert.equal((await put("mobile",id,1,tail,web)).status,401);
    revoke(Infinity);
    const retry=await put("desktop",id,1,tail);
    assert.equal(retry.status,200);
    assert.deepEqual(await retry.json(),receipt);
    for(const [route,headers] of [["desktop",native],["mobile",web]]){
      const {projects,quota}=await (await send(route+"/projects",headers)).json();
      assert.deepEqual(projects,[receipt.project]);
      assert.deepEqual([quota.pendingCount,quota.pendingBytes,quota.usedBytes],[0,0,bytes.length]);
      const response=await send(route+"/projects/"+id,headers);
      assert.equal(response.status,200);
      assert.equal(response.headers.get("x-project-sha256"),sha(bytes));
      const copy=Buffer.from(await response.arrayBuffer());
      assert.ok(copy.equals(bytes));
      const summary=inspectCopy(copy);
      assert.deepEqual([summary.tempo,summary.rows[0].name,summary.samples],[129,"Synth","1 WAV"]);
    }
  });
