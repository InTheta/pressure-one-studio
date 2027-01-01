# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""Build the public reactor from a clean checkout and record a local receipt."""
import argparse
import hashlib
import json
import os
import re
from pathlib import Path
import subprocess

parser = argparse.ArgumentParser()
parser.add_argument("output", type=Path)
args = parser.parse_args()
root = Path(__file__).resolve().parents[1]
target = Path(os.environ.get("CARGO_TARGET_DIR", root / "wasm-bridge/target")).resolve() / "public-v1"
rustup = Path(os.environ.get("RUSTUP_HOME", Path.home() / ".rustup")).resolve()
cargo = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")).resolve()

def run(*cmd):
    return subprocess.check_output(cmd, cwd=root, text=True).strip()

def clean_head():
    if run("git", "status", "--porcelain"):
        raise SystemExit("Use a clean public checkout")
    return run("git", "rev-parse", "HEAD")

commit = clean_head()
# Keep the checkout-specific arguments outside Cargo’s cache keys. Remap paths
# and local crate identities together, including on Windows without a shell.
wrapper = r"""
use std::{env,process::{Command,exit}};
fn main() {
    let mut args = env::args_os().skip(1);
    let mut cmd = Command::new(args.next().unwrap());
    // The standalone workspace has path dependencies outside its own root.
    // Cargo salts their metadata with the absolute package location. Derive the
    // local disambiguator from the repository-relative manifest instead. Leave
    // registry crates and build scripts alone.
    let root = std::path::PathBuf::from(env::var_os("REMAP_ROOT").unwrap());
    let dir = env::var_os("CARGO_MANIFEST_DIR").map(std::path::PathBuf::from);
    let local = dir.as_ref().and_then(|d| d.strip_prefix(&root).ok());
    let args: Vec<_> = args.collect();
    let wasm = args.iter().any(|a| a == "wasm32-wasip1");
    for arg in args {
        if let Some(path) = local.filter(|_| wasm) {
            if arg.to_string_lossy().starts_with("metadata=") {
                let id = path.to_string_lossy().replace('\\', "/");
                cmd.arg(format!("metadata={id}"));
                continue;
            }
        }
        cmd.arg(arg);
    }
    for name in ["SOURCE","CARGO","TOOLCHAIN","TARGET"] {
        cmd.arg(env::var_os(format!("REMAP_{name}")).unwrap());
    }
    exit(cmd.status().unwrap().code().unwrap_or(1));
}
"""
env = dict(os.environ, REMAP_ROOT=str(root), CARGO_TARGET_DIR=str(target),
           CARGO_ENCODED_RUSTFLAGS="-Ctarget-feature=+simd128")
for path, name in [(root, "source"), (cargo, "cargo"), (rustup, "toolchain"), (target, "target")]:
    env["REMAP_" + name.upper()] = f"--remap-path-prefix={path}=/{name}"
target.mkdir(parents=True, exist_ok=True)
tool = target / ("remap.exe" if os.name == "nt" else "remap")
subprocess.run(["rustc", "--crate-name", "remap", "-", "-o", tool], cwd=root,
               text=True, input=wrapper, check=True)
env["RUSTC_WRAPPER"] = str(tool)
cmd = ["cargo", "build", "--locked", "--release", "--manifest-path",
       "wasm-bridge/Cargo.toml", "--target", "wasm32-wasip1", "--lib"]
subprocess.run(cmd, cwd=root, env=env, check=True)
if clean_head() != commit:
    raise SystemExit("Checkout changed during build")
data = (target / "wasm32-wasip1/release/suhina_web.wasm").read_bytes()
# Check the finished bytes, including diagnostics embedded in dependencies.
if not data.startswith(b"\0asm") or re.search(rb"(?i)(?:[a-z]:[\\/](?:users|build|work)[\\/]|/(?:home|Users|private/tmp|tmp|__w)/)", data):
    raise SystemExit("Unmapped local path or invalid module")
for path in [root, cargo, rustup, target, Path.home()]:
    for fragment in [str(path), path.as_posix()]:
        if fragment.encode().lower() in data.lower():
            raise SystemExit("Local path in module, refusing output")
receipt = dict(commit=commit, sha256=hashlib.sha256(data).hexdigest(), bytes=len(data),
               compiler=run("rustc", "-V"), command=cmd, simd=True, remapped=True)
args.output.write_bytes(data)
Path(str(args.output) + ".json").write_text(json.dumps(receipt, indent=2) + chr(10), encoding="utf8")
print(json.dumps(receipt))
