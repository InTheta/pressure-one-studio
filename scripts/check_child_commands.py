# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""Reject new direct process constructors in the desktop and worker source trees."""
import re
import subprocess
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
# Only the launcher itself and existing test constructors are allowed.
allowed = Counter({
    "crates/child/src/lib.rs": 1,  # shared launcher
    "crates/automation/src/server/split_tests.rs": 1,  # isolated test process
    "crates/fs/src/lib.rs": 1,  # mkfifo fixture
    "crates/plugins/src/lib_tests.rs": 1,  # sleeping child fixture
    "crates/plugins/src/scan_pool.rs": 3,  # sort and sh in the worker tests
    "crates/session/src/devices_tests.rs": 1,  # mkfifo fixture
    "crates/session/src/extensions/programs_tests.rs": 2,  # program fixtures
    "crates/session/src/player_settings_tests.rs": 1,  # test child
    "crates/ui/src/app/account/preview/freeze.rs": 1,  # test-only cloud restore
    "crates/ui/src/app/pressure/master/measure/reference/tests.rs": 1,  # ffmpeg fixture
    "crates/ui/src/app/pressure/workspaces/focus_tests.rs": 2,  # UI actions, not processes
    "crates/ui/src/app/video/tests.rs": 1,  # ffmpeg fixture
    "pressure-runtime/src/account/cloud/mixes/tests.rs": 3,  # media and loopback tests
    "pressure-runtime/src/account/cloud_tests.rs": 1,  # loopback fixture
    "pressure-runtime/src/agents.rs": 1,  # unused mock command in tests
})
files = subprocess.check_output(
    ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--",
     "apps/*/src/*.rs", "crates/*/src/*.rs", "pressure-runtime/src/*.rs"], cwd=ROOT
).decode().split("\0")
pattern = re.compile(r"\bCommand\s*::\s*new\s*\(")
for path in filter(None, files):
    count = len(pattern.findall((ROOT / path).read_text(encoding="utf8")))
    if count > allowed[path]:
        raise SystemExit(f"{path}: use suhina_child::command for helper processes")
