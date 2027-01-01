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
target = Path(os.environ.get("CARGO_TARGET_DIR", root / "wasm-bridge/target")).resolve()
rustup = Path(os.environ.get("RUSTUP_HOME", Path.home() / ".rustup")).resolve()
cargo = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")).resolve()

def run(*cmd):
    return subprocess.check_output(cmd, cwd=root, text=True).strip()

def clean_head():
    if run("git", "status", "--porcelain"):
        raise SystemExit("Use a clean public checkout")
    return run("git", "rev-parse", "HEAD")

commit = clean_head()
flags = ["-Ctarget-feature=+simd128"]
for path, name in [(root, "/source"), (cargo, "/cargo"), (rustup, "/toolchain"), (target, "/target")]:
    flags.append(f"--remap-path-prefix={path}={name}")
env = dict(os.environ, CARGO_ENCODED_RUSTFLAGS=chr(31).join(flags))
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
