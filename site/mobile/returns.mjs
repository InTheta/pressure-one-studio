// SPDX-License-Identifier: GPL-3.0-or-later
// Return channels: post-fader sends into a reverb or a delay that runs fully wet.
// The account service imports the limits and checks. apps/pressure-render/src/returns.rs
// holds the same limits and plays the same routing in the cloud.
import { decibels, trackName } from "./arrange.mjs";

export const returnLimit = 4;
// As in apps/pressure-render: the longest tail, its fade and the level that counts as silence.
const tailLimit = 30, tailFade = 2, silence = 10 ** (-96 / 20);

// Saved values are seconds and ratios. `scale` turns them into the unit on screen.
export const returnTypes = {
  reverb: { name: "Reverb", params: {
    decay: { name: "Decay", min: .2, max: 10, default: 1.8, unit: "s", scale: 1, step: .1 },
    predelay: { name: "Predelay", min: .001, max: .25, default: .02, unit: "ms", scale: 1000, step: 1 },
  } },
  delay: { name: "Delay", params: {
    time: { name: "Time", min: .02, max: 2, default: .375, unit: "ms", scale: 1000, step: 1 },
    feedback: { name: "Feedback", min: 0, max: .9, default: .4, unit: "%", scale: 100, step: 1 },
  } },
};

const record = value => value !== null && typeof value === "object" && !Array.isArray(value);
const within = (value, min, max) => Number.isFinite(value) && value >= min && value <= max;

export function validateReturns(returns) {
  if (!Array.isArray(returns) || returns.length > returnLimit) throw Error("returns");
  return returns.map(bus => {
    if (!record(bus) || Object.keys(bus).length !== 4 || !Object.hasOwn(returnTypes, bus.type) ||
        !within(bus.gain, 0, 1.5) || typeof bus.mute !== "boolean" || !record(bus.params)) throw Error("return");
    const { params } = returnTypes[bus.type];
    if (Object.keys(bus.params).length !== Object.keys(params).length) throw Error("return parameters");
    const clean = {};
    for (const [id, { min, max }] of Object.entries(params)) {
      if (!Object.hasOwn(bus.params, id) || !within(bus.params[id], min, max)) throw Error("return parameter");
      clean[id] = bus.params[id];
    }
    return { type: bus.type, gain: bus.gain, mute: bus.mute, params: clean };
  });
}

// One level per return, in the returns' order.
export function validateSends(sends, count = 0) {
  if (!Array.isArray(sends) || !count || sends.length !== count || !sends.every(level => within(level, 0, 1)))
    throw Error("sends");
  return [...sends];
}

// Seconds until a return falls below the silence level after its input ends.
function ring({ type, params }) {
  if (type === "reverb") return params.predelay + params.decay * 1.6;
  return params.time * (params.feedback > 0 ? 1 + Math.ceil(Math.log(silence) / Math.log(params.feedback)) : 1);
}
export function tailSeconds(returns, tracks) {
  const heard = returns.filter((bus, i) => !bus.mute && bus.gain > 0 && tracks.some(track => track.sends?.[i] > 0));
  return Math.min(tailLimit, Math.max(0, ...heard.map(ring)));
}

// Fade a tail that ran to the limit, then drop the silence after the last sound. The
// arrangement itself, the first `frames`, is never shortened.
export function finishTail(buffer, frames) {
  if (buffer.length <= frames) return buffer;
  const channels = Array.from({ length: buffer.numberOfChannels }, (_, c) => buffer.getChannelData(c));
  const fade = tailFade * buffer.sampleRate;
  if (buffer.length - frames >= tailLimit * buffer.sampleRate)
    for (const samples of channels)
      for (let i = Math.max(frames, buffer.length - fade); i < buffer.length; i++)
        samples[i] *= (buffer.length - 1 - i) / fade;
  let length = buffer.length;
  while (length > frames && channels.every(samples => Math.abs(samples[length - 1]) < silence)) length--;
  return { length, numberOfChannels: channels.length, sampleRate: buffer.sampleRate,
    getChannelData: c => channels[c].subarray(0, length) };
}

// A room made of decaying noise. Highs fade sooner than lows. Its length, tone and energy
// follow the cloud's reverb (returns-browser.test.mjs), its reflections are its own.
export function impulse(rate, { decay, predelay }) {
  const start = Math.round(predelay * rate), length = Math.ceil(decay * 1.6 * rate);
  const pole = hertz => 1 - Math.exp(-2 * Math.PI * hertz / rate);
  const top = pole(6300), split = pole(4500), rumble = pole(110);
  const low = Math.exp(-Math.log(1000) / (decay * rate)), high = low ** 1.8;
  let seed = 1;
  return [0, 1].map(() => {
    const out = new Float32Array(start + length);
    let a = 0, b = 0, body = 0, floor = 0, lows = 1, highs = 1, energy = 0;
    for (let i = 0; i < length; i++) {
      seed = Math.imul(seed, 1664525) + 1013904223 | 0;
      a += top * (seed / 2 ** 31 - a);
      b += top * (a - b);
      body += split * (b - body);
      const mixed = body * lows + (b - body) * highs;
      floor += rumble * (mixed - floor);
      const sample = mixed - floor;
      lows *= low;
      highs *= high;
      energy += sample * sample;
      out[start + i] = sample;
    }
    const gain = Math.sqrt(roomEnergy(decay) / energy);
    for (let i = start; i < out.length; i++) out[i] *= gain;
    return out;
  });
}
// Each channel's energy for a unit impulse, fitted to the cloud reverb from 0.2 to 10 seconds.
const roomEnergy = decay => .0465 * decay ** 2 / (decay + .45);

// Play and Seek wire the returns again. Keep the last few rooms.
const rooms = new Map();
function roomBuffer(rate, params) {
  const key = [rate, params.decay, params.predelay].join();
  let buffer = rooms.get(key);
  if (!buffer) {
    const channels = impulse(rate, params);
    buffer = new AudioBuffer({ length: channels[0].length, numberOfChannels: 2, sampleRate: rate });
    channels.forEach((samples, channel) => buffer.copyToChannel(samples, channel));
    if (rooms.size >= returnLimit) rooms.delete(rooms.keys().next().value);
    rooms.set(key, buffer);
  }
  return buffer;
}

// Chromium and WebKit play a feedback loop one block (128 frames) later than its DelayNode says.
// Measure this browser's loop once, so that every repeat lands where the cloud's does.
let loopLate = 0, measured;
function measureLoop() {
  return measured ??= (async () => {
    const context = new OfflineAudioContext(1, 4096, 48000);
    const line = new DelayNode(context, { delayTime: 1024 / 48000 }), feedback = new GainNode(context, { gain: .5 });
    const source = new ConstantSourceNode(context);

    source.connect(line).connect(feedback).connect(line);
    line.connect(context.destination);
    source.start();
    source.stop(1 / 48000);
    const samples = (await context.startRendering()).getChannelData(0);
    const late = samples.findIndex((s, i) => i > 1500 && Math.abs(s) > .1) - 2048;
    if (late > 0 && late <= 128) loopLate = late;
  })().catch(() => { /* Repeats may be a block late. The first echo is not. */ });
}

// One return, from `input` to `output`. set() follows edits while it plays.
function effect(context, bus, input, output) {
  const now = () => context.currentTime;
  if (bus.type === "delay") {
    // The first echo is outside the loop, so only the repeats need the correction.
    const looped = time => time - loopLate / context.sampleRate;
    const first = new DelayNode(context, { maxDelayTime: 2.1, delayTime: bus.params.time });
    const loop = new DelayNode(context, { maxDelayTime: 2.1, delayTime: looped(bus.params.time) });
    const feedback = new GainNode(context, { gain: bus.params.feedback }), echoes = new GainNode(context);
    input.connect(first).connect(echoes);
    echoes.connect(loop).connect(feedback).connect(echoes);
    echoes.connect(output);
    return { nodes: [first, loop, feedback, echoes], set({ time, feedback: amount }) {
      first.delayTime.setTargetAtTime(time, now(), .05);
      loop.delayTime.setTargetAtTime(looped(time), now(), .05);
      feedback.gain.setTargetAtTime(amount, now(), .01);
    } };
  }
  // The room hears one mono sum, as in the cloud.
  const mono = new GainNode(context, { channelCount: 1, channelCountMode: "explicit" });
  input.connect(mono);
  const nodes = [mono];
  let current, key, closed = false;
  const room = params => {
    const convolver = new ConvolverNode(context, { buffer: roomBuffer(context.sampleRate, params), disableNormalization: true });
    const fader = new GainNode(context, { gain: current ? 0 : 1 });
    mono.connect(convolver).connect(fader).connect(output);
    if (current) {
      const old = current;
      old.fader.gain.setTargetAtTime(0, now(), .02);
      fader.gain.setTargetAtTime(1, now(), .02);
      setTimeout(() => {
        if (!closed) mono.disconnect(old.convolver);
        old.convolver.disconnect();
        old.fader.disconnect();
      }, 200);
    }
    current = { convolver, fader };
    key = JSON.stringify(params);
  };
  room(bus.params);
  let timer;
  return { nodes, set(params) {
    clearTimeout(timer);
    // Building a room takes a few milliseconds. Wait until the value settles.
    if (JSON.stringify(params) !== key) timer = setTimeout(() => room(params), 120);
  }, close() {
    clearTimeout(timer);
    closed = true;
    current.convolver.disconnect();
    current.fader.disconnect();
  } };
}

// Route `sources`, the tracks' outputs after their faders, through the returns into `output`.
export function routeReturns(context, returns, tracks, sources, output) {
  const master = new GainNode(context);
  master.connect(output);
  const buses = returns.map((bus, i) => {
    const input = new GainNode(context), level = new GainNode(context, { gain: bus.mute ? 0 : bus.gain });
    const sends = sources.map((source, t) => {
      const send = new GainNode(context, { gain: tracks[t].sends?.[i] ?? 0 });
      source.connect(send).connect(input);
      return send;
    });
    level.connect(master);
    return { input, level, sends, effect: effect(context, bus, input, level) };
  });
  const glide = (param, value) => param.setTargetAtTime(value, context.currentTime, .008);
  return {
    sync() {
      buses.forEach(({ level, sends, effect }, i) => {
        glide(level.gain, returns[i].mute ? 0 : returns[i].gain);
        sends.forEach((send, t) => glide(send.gain, tracks[t]?.sends?.[i] ?? 0));
        effect.set(returns[i].params);
      });
    },
    // A disconnected feedback loop stops at once instead of ringing after Pause.
    stop() {
      glide(master.gain, 0);
      setTimeout(() => {
        buses.forEach(({ input, level, sends, effect }) => {
          effect.close?.();
          for (const node of [input, level, ...sends, ...effect.nodes]) node.disconnect();
        });
        master.disconnect();
      }, 80);
    },
  };
}

// The Returns panel in the mixer. The page owns the tracks and calls these hooks.
export function mountReturns(host, { readTracks, check, changed }) {
  let returns = [], live;
  measureLoop();
  const element = (tag, props = {}, ...children) => {
    const node = Object.assign(document.createElement(tag), props);
    node.append(...children);
    return node;
  };
  const letter = i => String.fromCharCode(65 + i);
  const title = i => letter(i) + " " + returnTypes[returns[i].type].name;
  // Adding or removing a return changes the wiring under a running transport.
  function rewire(edit) {
    check();
    const was = live;
    if (was) api.stop();
    edit();
    if (was) api.connect(was.context, was.sources, was.output, true);
    api.draw();
    changed();
  }
  function add(type) {
    if (returns.length >= returnLimit) return;
    const { params } = returnTypes[type];
    rewire(() => {
      returns.push({ type, gain: 1, mute: false,
        params: Object.fromEntries(Object.entries(params).map(([id, p]) => [id, p.default])) });
      for (const track of readTracks()) track.sends?.push(0);
    });
    host.querySelector(".return:last-child .sends input")?.focus();
  }
  function remove(i) {
    rewire(() => {
      returns.splice(i, 1);
      for (const track of readTracks()) {
        track.sends?.splice(i, 1);
        if (!returns.length) delete track.sends;
      }
    });
    host.querySelector("button:not(:disabled)")?.focus();
  }
  function level(name, label, max, value, set) {
    const input = element("input", { type: "range", min: 0, max, value: Math.round(value * 100) });
    const output = element("output");
    input.setAttribute("aria-label", label);
    const show = () => {
      output.textContent = decibels(input.value / 100);
      input.setAttribute("aria-valuetext", output.textContent + " dB");
      input.style.setProperty("--level", input.value / max * 100 + "%");
    };
    show();
    input.oninput = () => { check(); set(input.value / 100); show(); changed(); };
    return element("label", {}, element("span", { textContent: name, title: name }), input, output);
  }
  function number(bus, id, i) {
    const p = returnTypes[bus.type].params[id];
    const shown = value => Number((value * p.scale).toFixed(2));
    const input = element("input", { type: "number", min: shown(p.min), max: shown(p.max), step: p.step,
      value: shown(bus.params[id]) });
    input.setAttribute("aria-label", title(i) + " " + p.name.toLowerCase() + " (" + p.unit + ")");
    const store = value => {
      check();
      bus.params[id] = Math.min(p.max, Math.max(p.min, value / p.scale));
      changed();
    };
    input.oninput = () => {
      const value = input.valueAsNumber;
      if (value >= shown(p.min) && value <= shown(p.max)) store(value);
    };
    // Leave a usable value behind, never an empty or out-of-range field.
    input.onchange = () => {
      if (Number.isFinite(input.valueAsNumber)) store(input.valueAsNumber);
      input.value = shown(bus.params[id]);
    };
    return element("label", {}, element("span", { textContent: p.name }), input, element("small", { textContent: p.unit }));
  }
  function card(bus, i) {
    const mute = element("button", { type: "button", className: "return-mute", textContent: letter(i), title: "Mute return" });
    mute.setAttribute("aria-label", "Mute " + title(i));
    mute.setAttribute("aria-pressed", String(bus.mute));
    mute.onclick = () => {
      check();
      bus.mute = !bus.mute;
      mute.setAttribute("aria-pressed", String(bus.mute));
      changed();
    };
    const drop = element("button", { type: "button", textContent: "×", title: "Remove return" });
    drop.setAttribute("aria-label", "Remove " + title(i));
    drop.onclick = () => remove(i);
    const settings = element("div", { className: "settings" },
      level("Level", "Level for " + title(i), 150, bus.gain, value => { bus.gain = value; }),
      ...Object.keys(returnTypes[bus.type].params).map(id => number(bus, id, i)));
    const sends = element("div", { className: "sends" }, element("small", { textContent: "Sends" }), ...readTracks().map(track =>
      level(trackName(track), "Send " + track.name + " to " + title(i), 100, track.sends?.[i] ?? 0, value => {
        track.sends ??= returns.map(() => 0);
        track.sends[i] = value;
      })));
    sends.setAttribute("role", "group");
    sends.setAttribute("aria-label", "Sends to " + title(i));
    const node = element("article", { className: "return" },
      element("div", { className: "row" }, mute, element("strong", { textContent: returnTypes[bus.type].name }), drop),
      settings, sends);
    node.setAttribute("aria-label", "Return " + title(i));
    return node;
  }
  const api = {
    load(saved) {
      returns = structuredClone(saved ?? []);
      api.draw();
    },
    settings: () => returns.length ? structuredClone(returns) : undefined,
    draw() {
      host.hidden = !readTracks().length;
      const buttons = Object.entries(returnTypes).map(([type, { name }]) => {
        const button = element("button", { type: "button", textContent: "+ " + name, disabled: returns.length >= returnLimit });
        button.setAttribute("aria-label", "Add " + name.toLowerCase() + " return");
        button.onclick = () => add(type);
        return button;
      });
      host.replaceChildren(element("div", { className: "row returns-head" },
        element("strong", { textContent: "Returns" }), ...buttons), ...returns.map(card));
    },
    connect(context, sources, output, isLive) {
      if (!returns.length) {
        if (isLive) live = { context, sources, output };
        return;
      }
      const route = routeReturns(context, returns, readTracks(), sources, output);
      if (isLive) live = { context, sources, output, route };
    },
    sync() { live?.route?.sync(); },
    stop() {
      live?.route?.stop();
      live = undefined;
    },
    tail: () => tailSeconds(returns, readTracks()),
  };
  api.draw();
  return api;
}
