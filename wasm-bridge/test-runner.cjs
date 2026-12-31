// SPDX-License-Identifier: GPL-3.0-or-later
// Cargo runner for wasm32-wasip1 tests. No inherited environment or directory access.
const { WASI } = require("node:wasi");
const { readFileSync } = require("node:fs");
const wasi = new WASI({ version: "preview1", args: process.argv.slice(2), env: {}, preopens: {} });
const moduleBytes = new WebAssembly.Module(readFileSync(process.argv[2]));
process.exitCode = wasi.start(new WebAssembly.Instance(moduleBytes, wasi.getImportObject()));
