// SPDX-License-Identifier: GPL-3.0-or-later
// Private desktop integration fixture. A fresh local database and dummy identity
// are created per invocation. Close stdin to discard the entire fixture.
import { once } from "node:events";
import { desktopStorage } from "./desktop.mjs";
import { isolatedMongo } from "./mongo-fixture.mjs";
import { accountServer } from "./server.mjs";

if (!process.env.MONGOD || process.argv[2] !== "rust-fixture") throw Error("Set MONGOD and pass rust-fixture");
const cleanup = [];
try {
  const {db}=await isolatedMongo({after:f=>cleanup.push(f)});
  const handle=async({token})=>token==="alice"?{owner:token,expires:Date.now()+60000}:{};
  const server=accountServer(handle,db.collection("mobileProjects"),undefined,undefined,await desktopStorage(db));
  server.prependListener("request",req=>{req.headers["cf-connecting-ip"]="192.0.2.1";});
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  cleanup.push(()=>new Promise(resolve=>server.close(resolve)));
  console.log("http://127.0.0.1:"+server.address().port+"/v1/desktop");
  process.stdin.resume();
  await once(process.stdin,"end");
} finally {
  for(const stop of cleanup.reverse())await stop();
}
