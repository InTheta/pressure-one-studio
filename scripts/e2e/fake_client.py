# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""A minimal offline client. Only write to setup's isolated staging directory."""
import json
import os
from pathlib import Path
import sys

client, *args = sys.argv[1:]
home = Path(os.environ["HOME"]).resolve()
if "OPENROUTER_API_KEY" in os.environ or any("sk-or-v1-" in arg for arg in args):
    sys.exit(4)
if args == ["auth", "status", "--json"]:
    print(json.dumps(dict(loggedIn=True, authMethod="claude.ai", subscriptionType="pro")))
elif args == ["login", "status"]:
    print("Logged in using ChatGPT")
elif args[:2] in (["mcp", "add"], ["mcp", "remove"]):
    if home != Path(os.environ["CODEX_HOME"]).resolve() or not home.is_relative_to(Path(os.environ["TMPDIR"]).resolve()):
        sys.exit(3)
    claude = client == "claude"
    dest = home / (".claude.json" if claude else "config.toml")
    if args[1] == "remove":
        dest.unlink()
    else:
        sep = args.index("--")
        name, _, command, *tail = args[sep-1:]
        if claude:
            text = json.dumps({"mcpServers": {name: {"type": "stdio", "command": command, "args": tail}}})
        else:
            text = f"[mcp_servers.{name}]\ncommand = {json.dumps(command)}\nargs = {json.dumps(tail)}\n"
        dest.write_bytes(text.encode("utf8"))
else:
    sys.exit(2)
