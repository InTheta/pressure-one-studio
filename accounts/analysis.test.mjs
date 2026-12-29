// SPDX-License-Identifier: GPL-3.0-or-later
import { test } from "node:test";
import assert from "node:assert/strict";
import { analyzeAudio, warpAudio, adjustTempo } from "../site/mobile/analysis.mjs";
import { assertSameSamples } from "./audio-assert.mjs";

class TestBuffer {
  constructor({sampleRate, length, numberOfChannels}) {
    Object.assign(this, {sampleRate, length, numberOfChannels});
    this.channels = Array.from({length:numberOfChannels}, () => new Float32Array(length));
  }
  getChannelData(i) { return this.channels[i]; }
  copyToChannel(c,i) { this.channels[i].set(c); }
}

function audio(seconds, sample, sampleRate=16000) {
  const b = new TestBuffer({sampleRate,length:Math.round(seconds * sampleRate),numberOfChannels:2});
  for (let i = 0; i < b.length; i++) {
    b.channels[0][i] = sample(i/sampleRate,i);
    b.channels[1][i] = -b.channels[0][i];
  }
  return b;
}

test("tempo, half and double on anti-phase synthetic clicks", async () => {
  for (const bpm of [76, 120, 128, 172]) {
    const clicks = audio(12,(t,i) => i % Math.round(60*16000/bpm) < 35 ? .6 : 0);
    const result = await analyzeAudio(clicks);
    assert.ok(Math.abs(result.bpm-bpm)<.6,JSON.stringify(result));
    assert.ok(result.tempoConfidence>.5 && result.tempoConfidence<=1);
    assert.equal(result.key,null);
  }
  assert.equal(adjustTempo(128,.5),64);
  assert.equal(adjustTempo(128,2),256);
  assert.throws(() => adjustTempo(null,2));
});

test("isolated synthesized major and minor triads give estimates but no beat", async () => {
  for (const [key,freq] of [["C major",[261.63,329.63,392]],["A minor",[220,261.63,329.63]]]) {
    const result=await analyzeAudio(audio(4,t => freq.reduce((s,hz) => s+.2*Math.sin(2*Math.PI*hz*t),0),44100));
    assert.equal(result.key,key);
    assert.ok(result.keyConfidence > .2 && result.keyConfidence<=1);
    assert.equal(result.bpm,null);
  }
});

test("silence and short clips report uncertainty", async () => {
  for (const seconds of [.1,4]) {
    const r=await analyzeAudio(audio(seconds,()=>0));
    assert.equal(r.key,null);
    assert.equal(r.bpm,null);
    assert.equal(r.keyConfidence+r.tempoConfidence,0);
    assert.ok(r.warnings.length>=2);
  }
});

test("WSOLA changes duration, keeps pitch, stereo phase and original buffer", async t => {
  const b=audio(2,t=>.5*Math.sin(t*440*2*Math.PI),48000);
  const original=b.getChannelData(0).slice();
  t.after(()=>{delete globalThis.AudioBuffer;});
  globalThis.AudioBuffer=TestBuffer;
  for (const target of [60,90,120,160,240]) {
    const result=await warpAudio(b,120,target);
    assert.equal(result.length,Math.round(b.length*120/target));
    assert.equal(result.sampleRate,48000);
    const [x,y]=result.channels;
    let crossings=0;
    for(let i=1;i<x.length;i++){
      if(x[i]>0 && x[i-1]<=0)crossings++;
      assert.ok(Number.isFinite(x[i]) && Math.abs(x[i]+y[i])<1e-6);
    }
    assert.ok(Math.abs(crossings*48000/x.length-440)<3);
    assertSameSamples(b.getChannelData(0),original,"original channel");
    assert.notEqual(x,b.getChannelData(0));
  }
  await assert.rejects(warpAudio(b,0,120));
  await assert.rejects(warpAudio(b,60,160));
});

test("module workers transfer real AudioBuffers without detaching the original",
  { skip: !process.env.PLAYWRIGHT_MODULE }, async t => {
    const { chromium } = await import(process.env.PLAYWRIGHT_MODULE);
    const { fileURLToPath } = await import("node:url");
    const browser = await chromium.launch();
    t.after(() => browser.close());
    const page = await browser.newPage({serviceWorkers:"block"});
    await page.context().route("**/*", route => {
      const url = new URL(route.request().url());
      if (url.origin !== "https://fixture.invalid") return route.abort();
      if (url.pathname === "/") return route.fulfill({contentType:"text/html",body:"<!doctype html>"});
      if (!["/analysis.mjs","/wav.mjs"].includes(url.pathname)) return route.abort();
      return route.fulfill({contentType:"text/javascript",path:fileURLToPath(
        new URL("../site/mobile"+url.pathname,import.meta.url))});
    });
    await page.goto("https://fixture.invalid/");
    const result=await page.evaluate(async()=>{
      const { analyzeAudio, warpAudio } = await import("/analysis.mjs");
      const source=new AudioBuffer({sampleRate:16000,length:16000*6,numberOfChannels:1});
      const data=source.getChannelData(0);
      for(let i=0;i<data.length;i+=8000)data.fill(.5,i,i+30);
      const { bpm }=await analyzeAudio(source);
      const warped=await warpAudio(source,bpm,90);
      return [bpm,source.getChannelData(0)[0],warped instanceof AudioBuffer,warped.length];
    });
    assert.deepEqual(result,[120,.5,true,128000]);
  });
