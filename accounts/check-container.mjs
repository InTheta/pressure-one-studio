// SPDX-License-Identifier: GPL-3.0-or-later
// Run in a one-off studio container on the private IPC volume with no real secrets.
import {nativeRenderer} from "./render.mjs";
import {encode} from "../site/mobile/wav.mjs";
import assert from "node:assert/strict";
import "./server.mjs";
assert.equal(process.getuid(), 1000);
const samples=new Float32Array(48000).fill(.5);
const track={name:"Fixture",gain:.5,mute:false,solo:false,clips:[{start:.25,offset:.5,length:.5}],audio:Buffer.from(encode({length:48000,sampleRate:48000,getChannelData:()=>samples})).toString("base64")};
const wav=await nativeRenderer("/ipc/render.sock")([track]);
assert.equal(wav.length,44+36000*4);
assert.equal(wav.readInt16LE(44+6000*4),0);
assert.ok(Math.abs(wav.readInt16LE(44+18000*4)/32768-.25)<.001);
console.log("Rust render in isolated worker passed", wav.length);
