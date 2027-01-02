# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""Send one setup action over a temporary MCP session. No credentials or shell."""
import json
from pathlib import Path
import subprocess
import sys


def call(worker, action):
    if not worker.is_absolute() or worker.name not in ("pressure-runtime", "pressure-runtime.exe"):
        raise ValueError("Expected an absolute runtime path")
    requests = [
        {"id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "pressure-setup", "version": "1"}}},
        {"method": "notifications/initialized"},
        {"id": 2, "method": "tools/list"},
        {"id": 3, "method": "tools/call", "params": {"name": "pressure_setup", "arguments": action}},
    ]
    payload = "".join(json.dumps(dict(r, jsonrpc="2.0")) + "\n" for r in requests)
    result = subprocess.run([worker, "setup-mcp"], input=payload.encode(), capture_output=True,
                            timeout=420, check=True)
    replies = [json.loads(line) for line in result.stdout.splitlines()]
    if [r["id"] for r in replies] != [1, 2, 3] or not any(
            t["name"] == "pressure_setup" for t in replies[1]["result"]["tools"]):
        raise ValueError("Unexpected server")
    answer = replies[2]["result"]
    if answer.get("isError"):
        raise ValueError("Request declined")
    return json.loads(answer["content"][0]["text"])


if __name__ == "__main__":
    try:
        print(json.dumps(call(Path(sys.argv[1]), json.load(sys.stdin))))
    except (ValueError, OSError, KeyError, TypeError, IndexError, subprocess.SubprocessError):
        sys.exit("Setup was not confirmed. Check the current state before repeating any change.")
