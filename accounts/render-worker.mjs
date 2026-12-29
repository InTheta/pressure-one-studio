// SPDX-License-Identifier: GPL-3.0-or-later
// Standalone service. Mount only the renderer and a private socket directory.
// No network, credentials, database, shared sample directory or user-provided paths.
import { createServer } from "node:http";
import { spawn } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

// The larger format: 390 seconds of 48 kHz stereo 24-bit FLAC. Same value as flacLimit in render.mjs.
const outputLimit = 119000000;

export function worker(binary) {
  let busy = false;
  return createServer({ requestTimeout: 10000 }, async (req, res) => {
    if (req.method !== "POST" || req.url !== "/render") return res.writeHead(404).end();
    if (busy) return res.writeHead(429).end();
    const size = Number(req.headers["content-length"]);
    if (!Number.isInteger(size) || size < 1 || size > 14 * 1024 * 1024) return res.writeHead(413).end();
    busy = true;
    let cwd;
    try {
      cwd = await mkdtemp(join(tmpdir(), "mix-"));
      const child = spawn(binary, [], { cwd, stdio: ["pipe", "pipe", "ignore"],
        env: {}, timeout: 43000, killSignal: "SIGKILL" });
      const done = new Promise(resolve => {
        child.once("error", () => resolve(false));
        child.once("close", code => resolve(code === 0));
      });
      const abort = () => { if (child.exitCode === null) child.kill("SIGKILL"); };
      res.once("close", abort);
      child.stdin.on("error", abort);
      child.stdout.on("error", abort);
      req.on("error", abort);
      req.pipe(child.stdin);
      const parts = [];
      let bytes = 0;
      child.stdout.on("data", part => {
        bytes += part.length;
        if (bytes > outputLimit) abort();
        else parts.push(part);
      });
      const ok = await done;
      await rm(cwd, { recursive: true, force: true });
      cwd = undefined;
      if (!ok || !req.complete || bytes < 48) return res.writeHead(422).end();
      const data = Buffer.concat(parts);
      const type = data.toString("ascii",0,4) === "fLaC" ? "audio/flac" : "audio/wav";
      res.writeHead(200, {"content-type":type,"content-length":bytes}).end(data);
    } catch { res.writeHead(503).end(); }
    finally {
      if (cwd) await rm(cwd, { recursive: true, force: true });
      busy = false;
    }
  });
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  process.umask(0o077);
  const socket = "/ipc/render.sock";
  await rm(socket, {force:true});
  worker("/worker/pressure-render").listen(socket);
}
