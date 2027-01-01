// SPDX-License-Identifier: GPL-3.0-or-later
// Run in the scratch directory populated by the native probe.
const { WASI } = require("node:wasi");
const { readFileSync } = require("node:fs");
const assert = require("node:assert/strict");
const reactor = new WebAssembly.Module(readFileSync(process.argv[2]));
const rows = readFileSync("devices.txt", "utf8").trim().split(/\r?\n/);
assert(rows.length > 0);
for (const [index, row] of rows.entries()) {
    const [id, name] = row.split(" ");
    assert.equal(Number(id), index);
    const wasi = new WASI({ version: "preview1", args: [], env: {}, preopens: {} });
    const instance = new WebAssembly.Instance(reactor, wasi.getImportObject());
    wasi.initialize(instance);
    const b = instance.exports;
    const ptr = b.probe_device(index);
    const audio = new Float32Array(b.memory.buffer, ptr, b.probe_length());
    const native = readFileSync(index + ".bin");
    assert.equal(audio.length * 4, native.length, name);
    let peak = 0, maxError = 0, sum = 0;
    for (let i = 0; i < audio.length; i++) {
        const delta = audio[i] - native.readFloatLE(4 * i);
        peak = Math.max(peak, Math.abs(audio[i]));
        maxError = Math.max(maxError, Math.abs(delta));
        sum += delta * delta;
    }
    const rms = Math.sqrt(sum / audio.length);
    console.log(name, peak, maxError, rms);
    assert(peak > 0 && maxError <= 0.0001 && rms <= 0.00001, name);
}
