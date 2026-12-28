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
  assert.equal(mobile.tracks[0].audio,audio.toString("base64"));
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
  assert.deepEqual(Buffer.from(await saved.arrayBuffer()), audio);
  const results = await Promise.all(Array.from({length:9},()=>post(audio)));
  assert.equal(results.filter(r=>r.status===201).length,7);
  assert.equal(results.filter(r=>r.status===409).length,2);
  assert.equal(rows.size,8);
  assert.equal(rows.get("alice/0").revision,revision);
});
