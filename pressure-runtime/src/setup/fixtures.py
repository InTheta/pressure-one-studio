# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""Black-box setup test. Pass the built pressure-runtime as the only argument."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import uuid


def fake():
    client, *args = sys.argv[2:]
    assert not any(k.upper().startswith("OPENROUTER_") for k in os.environ)
    assert not any("sk-or-" in a for a in args)
    print("sk-or-" + "synthetic-private-output", file=sys.stderr)
    claude = client == "claude"
    if args == ["--version"]:
        print(client, "1.0.0")
        return
    if args == ["auth", "status", "--json"]:
        config = Path(os.environ["CLAUDE_CONFIG_DIR"]) / ".claude.json"
        if not config.exists():
            config.touch()
        probe = os.environ.get("FIXTURE_CLAUDE")
        if probe == "silent":
            time.sleep(18)
        if probe == "refused":
            print(json.dumps(dict(loggedIn=False)))
            raise SystemExit(1)
        print("Welcome" if probe == "banner" else json.dumps(dict(loggedIn=True, authMethod="claude.ai")))
        return
    if args == ["auth", "login", "--claudeai"]:
        assert claude
        (Path(os.environ["CLAUDE_CONFIG_DIR"]) / "claude-login").touch()
        return
    if args == ["login", "status"]:
        print("Logged in using ChatGPT", file=sys.stderr)
        return
    auth = os.environ.get("FIXTURE_AUTH", "oauth")
    if args == ["mcp", "login", "suno"]:
        assert not claude
        if auth == "denied":
            raise SystemExit(1)
        return
    if args == ["app-server"]:
        if auth == "unknown":
            raise SystemExit(1)
        for line in sys.stdin:
            req = json.loads(line)
            if "id" not in req:
                continue
            method = req["method"]
            if method == "initialize":
                result = {}
            elif method == "mcpServerStatus/list":
                result = {"data": [{"name":"suno", "authStatus":"notLoggedIn" if auth == "not_logged_in" else "oAuth",
                                   "tools":{"empty":{}, "no_access":{"audio-list":{}}}.get(auth, {"account-usage":{}})}]}
            elif method == "thread/start":
                result = {"thread":{"id":"fixture"}}
            else:
                assert method == "mcpServer/tool/call" and req["params"]["tool"] == "account-usage"
                result = {"structuredContent":{"suno_account":{"plan":{"name":"synthetic-private-output"}}}}
                if auth == "quota":
                    result = {"isError":True,"structuredContent":{"code":"quota_exhausted"}}
            print(json.dumps({"id":req["id"],"result":result}), flush=True)
        return
    if args == ["mcp", "list", "--json"]:
        print(json.dumps([dict(name="openrouter",enabled=True,transport={"url":"https://mcp.openrouter.ai/mcp"},auth_status=auth)]))
        return
    if args == ["mcp", "get", "openrouter"]:
        print("Status: " + {"oauth":"Connected","unknown":"Failed to connect","not_logged_in":"Needs authentication"}.get(auth, "Failed to connect"))
        return
    assert args[0] == "mcp"
    operation = args[1]
    rest = args[2:]
    if claude:
        assert rest[:2] == ["--scope", "user"]
        rest = rest[2:]
        file = Path(os.environ["CLAUDE_CONFIG_DIR"]) / ".claude.json"
    else:
        file = Path(os.environ["CODEX_HOME"]) / "config.toml"
    if operation == "remove":
        assert rest[0] in file.read_text(encoding="utf8")
        file.unlink()
        return
    assert operation == "add"
    if "--" in rest:
        name, sep, command, *argv = rest
        data = dict(command=command, args=argv)
    elif claude:
        assert rest[:2] == ["--transport", "http"]
        name, url = rest[2:]
        data = dict(type="http", url=url)
    else:
        name, sep, url = rest
        assert sep == "--url"
        data = dict(url=url)
    if claude:
        body = json.dumps({"mcpServers": {name: data}})
    else:
        body = f"[mcp_servers.{name}]\n" + "".join(
            f"{key} = {json.dumps(value, ensure_ascii=False)}\n" for key, value in data.items()
        )
    file.write_bytes(body.encode())


def windows_owned_target(target, env):
    # Elevated runners may give new files to Administrators. Establish the
    # expected outcome from the file itself before asking setup to touch it.
    shell = Path(env["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
    script = ("$ErrorActionPreference='Stop'; "
              "$acl = Get-Acl -LiteralPath $env:FIXTURE_TARGET; "
              "$user = [System.Security.Principal.WindowsIdentity]::GetCurrent().User; "
              "$user.Equals($acl.GetOwner($user.GetType())) -and !$acl.AreAccessRulesProtected")
    result = subprocess.run([shell, "-NoProfile", "-NonInteractive", "-Command", script],
                            env=dict(env, FIXTURE_TARGET=str(target)), cwd=target.parent,
                            capture_output=True, timeout=90, check=True)
    assert result.stdout.strip() in (b"True", b"False")
    return result.stdout.strip() == b"True"


def test(root):
    windows = os.name == "nt"
    suffix = ".exe" if windows else ""
    app = root / ("app É 'space'" if windows else 'app É "space"')
    app.mkdir()
    worker = app / ("pressure-runtime" + suffix)
    shutil.copy2(sys.argv[1], worker)
    (app / ("suhina-cli" + suffix)).touch()
    tools = root / "bin"
    tools.mkdir()
    for client in ["claude", "codex"]:
        shim = tools / (client + (".cmd" if windows else ""))
        prefix = "@echo off\n" if windows else "#!/bin/sh\nexec "
        tail = "%*" if windows else '"$@"'
        shim.write_text(f'{prefix}"{sys.executable}" "{Path(__file__).resolve()}" fake {client} {tail}\n')
        shim.chmod(0o755)
    env = {k: os.environ[k] for k in ("SystemRoot", "WINDIR", "COMSPEC", "PATHEXT", "SYSTEMROOT") if k in os.environ}
    for key in ("HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "CODEX_HOME", "CLAUDE_CONFIG_DIR", "XDG_CONFIG_HOME", "TMP", "TEMP", "TMPDIR"):
        env[key] = str(root)
    planted = "sk-or-" + uuid.uuid4().hex
    env.update(PATH=str(tools), OPENROUTER_API_KEY=planted, PYTHONDONTWRITEBYTECODE="1")
    claude = root / ".claude.json"
    codex = root / "config.toml"
    originals = {claude: b'{ "nested": {"s": "x"} }\r\n', codex: b"# untouched\r\n[misc]\r\nx = 3"}
    for p, content in originals.items():
        p.write_bytes(content)

    def run(*args, code=2):
        result = subprocess.run([worker, "setup", *args, "--json"], env=env, cwd=root, capture_output=True, timeout=90)
        assert planted.encode() not in result.stdout + result.stderr
        assert b"synthetic-private-output" not in result.stdout + result.stderr
        report = json.loads(result.stdout)
        states = {s["id"]: s["state"] for s in report["steps"]}
        assert result.returncode == code, (result.returncode, states)
        assert report["schema"] == 1
        assert report["ok"] == (code == 0)
        run.steps = {s["id"]: s for s in report["steps"]}
        return states

    def snapshot():
        return {p: (p.read_bytes(), p.stat().st_mtime_ns) for p in root.rglob("*") if p.is_file()}

    def mcp(*actions, server="setup-mcp"):
        requests = [dict(method="initialize"), dict(method="tools/list")]
        requests.extend(dict(method="tools/call",params=dict(name="pressure_setup",arguments=a)) for a in actions)
        data = "".join(json.dumps(dict(q, id=i, jsonrpc="2.0")) + "\n" for i,q in enumerate(requests))
        r = subprocess.run([worker,server], env=env,cwd=root,input=data.encode(),capture_output=True,timeout=90,check=True)
        assert planted.encode() not in r.stdout+r.stderr and b"synthetic-private-output" not in r.stdout+r.stderr
        results = [json.loads(row)["result"] for row in r.stdout.splitlines()]
        assert ("pressure_setup" in {t["name"] for t in results[1]["tools"]}) == (server=="setup-mcp")
        return [None if row.get("isError") else json.loads(row["content"][0]["text"]) for row in results[2:]]

    helper = Path(__file__).resolve().parents[3] / "skills/pressure-one-setup/scripts/setup_mcp.py"

    def skill(action, declined=False):
        result = subprocess.run([sys.executable, helper, worker], env=env, cwd=root,
                                input=json.dumps(action).encode(), capture_output=True, timeout=90)
        assert planted.encode() not in result.stdout + result.stderr
        assert b"synthetic-private-output" not in result.stdout + result.stderr
        if declined:
            assert result.returncode == 1 and not result.stdout
            assert b"Check the current state" in result.stderr and b"Traceback" not in result.stderr
            return
        result.check_returncode()
        return json.loads(result.stdout)

    if windows:
        # No real package manager or agent is available in this profile. A WinGet
        # alias should be found even before the editor inherits the updated PATH.
        links = root / "Microsoft/WinGet/Links"
        links.mkdir(parents=True)
        for name in ("codex", "claude"):
            def install_probe():
                reply = subprocess.run([worker, "setup-install", name], cwd=root,
                                       env=dict(env, PATH=str(app)), timeout=30, check=True, capture_output=True)
                return json.loads(reply.stdout)
            assert not install_probe()["ok"]
            package = "OpenAI.Codex" if name == "codex" else "Anthropic.ClaudeCode"
            portable = links.parent / "Packages" / (package + "_Microsoft.Winget.Source_8wekyb3d8bbwe")
            portable.mkdir(parents=True)
            for directory in (links, portable):
                alias = directory / (name + ".exe")
                alias.touch()
                failed = install_probe()
                assert not failed["ok"] and "version check" in failed["message"]
                alias.unlink()
            assert skill(dict(action="install", client=name, confirmed=True))["ok"]
        assert not skill(dict(action="install", client="t3", confirmed=True))["ok"]
    result = subprocess.run([worker, "setup-install", "unknown"], env=env, cwd=root,
                            capture_output=True, timeout=90, check=True)
    install = json.loads(result.stdout)
    assert install["schema"] == 1 and install["ok"] is False and install["message"] == "Unknown app."
    ids = {step["id"] for step in skill(dict(action="plan", client="claude"))["steps"]}
    assert "claude.pressure" in ids and not ids.intersection({"claude.openrouter_mcp", "codex.suno", "codex.pressure"})
    connect = dict(action="connect_suno",confirmed=True)
    skill(dict(action="connect_suno"), declined=True)
    assert mcp(connect, server="sources") == [None]
    assert mcp(dict(action="apply"),dict(action="undo"),dict(action="connect_suno"),
               dict(action="install",client="codex"),dict(action="install",client="other",confirmed=True),
               dict(action="check",secret="no")) == [None]*6
    assert all(p.read_bytes()==b for p,b in originals.items())
    env["FIXTURE_AUTH"]="denied"
    assert skill(connect)["code"] == "sign_in_required"
    assert b"mcp_servers.suno" in codex.read_bytes() and b"pressure_live" not in codex.read_bytes()
    del env["FIXTURE_AUTH"]
    saved_config = codex.read_bytes()
    assert skill(connect)["ok"] and codex.read_bytes()==saved_config
    undo = dict(action="undo",confirmed=True)
    assert skill(undo)["ok"]
    assert codex.read_bytes()==originals[codex]
    codex.write_bytes(b"[mcp_servers.suno]\nurl='https://example.invalid/'\n")
    assert mcp(connect)[0]["code"]=="connection_changed"
    assert b"example.invalid" in codex.read_bytes()
    codex.write_bytes(originals[codex])
    plan = dict(action="plan",client="codex",suno=True)
    apply = dict(plan,action="apply",confirmed=True)
    reports = mcp(plan,apply,apply,dict(action="check",client="codex"),undo)
    assert [next(s["state"] for s in r["steps"] if s["id"]=="codex.suno") for r in reports[:4]] == ["missing","needs_person","needs_person","ready"]
    assert all(p.read_bytes()==b for p,b in originals.items())
    claude_apply = dict(action="apply",client="claude",confirmed=True)
    added = mcp(claude_apply)[0]
    assert next(s["state"] for s in added["steps"] if s["id"]=="claude.pressure")=="ready"
    assert b"openrouter" not in claude.read_bytes() and codex.read_bytes()==originals[codex]
    assert mcp(undo)[0]["ok"] and claude.read_bytes()==originals[claude]
    before = snapshot()
    assert run("plan", "--with", "stems")["stems.model"] == "missing"
    run("apply")
    assert before == snapshot()
    opts = ("apply", "--yes", "--with", "suno,openrouter-mcp")
    states = run(*opts)
    assert states["codex.suno"] == states["claude.openrouter_mcp"] == "needs_person"
    assert states["codex.pressure"] == states["claude.pressure_live"] == "ready"
    saved = snapshot()
    assert all(planted.encode() not in v[0] for v in saved.values())
    assert run(*opts) == states
    assert saved == snapshot()
    env["SUHINA_DATA"] = str(root)
    (root / "settings.txt").write_bytes(b"agents = on\n")
    remotes = ("codex.suno", "codex.openrouter_mcp", "claude.openrouter_mcp")
    checked = run("check", code=0)
    assert all(checked[k] == "ready" for k in remotes), checked
    assert all(run.steps[k]["optional"] for k in ("cloud.account","openrouter.key","stems.model"))
    env["FIXTURE_AUTH"] = "not_logged_in"
    checked = run("check")
    assert all(checked[k] == "needs_person" for k in remotes), checked
    assert "indeterminate" not in run.steps["codex.suno"]
    env["FIXTURE_AUTH"] = "unknown"
    assert run("check", code=0)["codex.suno"] == "needs_person"
    assert all(run.steps[k]["optional"] is True for k in remotes)
    assert run.steps["codex.suno"]["indeterminate"] is True
    assert "claude.cli" not in run("check","--clients","codex",code=0)
    # Codex lists Suno without tools both offline and after a refused sign-in.
    env["FIXTURE_AUTH"] = "empty"
    assert run("check", code=0)["codex.suno"] == "needs_person"
    unsure = run.steps["codex.suno"]
    assert unsure["indeterminate"] is True and "sign in again" in unsure["detail"]
    assert unsure["action"] == dict(kind="command", value="codex mcp login suno")
    reply = json.loads(subprocess.run([worker], env=env, cwd=root, input=b'{"op":"suno_status"}',
                                      capture_output=True, timeout=90, check=True).stdout)
    assert reply["ok"] is False and reply["code"] == "unreachable" and reply["needs_login"] is False
    # Suno answered, so another sign-in is never the advice.
    env["FIXTURE_AUTH"] = "no_access"
    assert run("check", code=0)["codex.suno"] == "needs_person"
    refused = run.steps["codex.suno"]
    assert refused["code"] == "access_denied" and refused["action"]["kind"] == "none"
    assert "indeterminate" not in refused and "permissions" in refused["detail"]
    env["FIXTURE_AUTH"] = "quota"
    assert run("check", code=0)["codex.suno"] == "ready"
    assert "limit" in run.steps["codex.suno"]["detail"] and run.steps["codex.suno"]["action"]["kind"] == "none"
    # A Claude that answers without proving a sign-in can sign in. One that says nothing starts no browser.
    marker = root / "claude-login"
    for probe, opens in (("refused", True), ("banner", True), ("silent", False)):
        env["FIXTURE_CLAUDE"] = probe
        subprocess.run([worker], env=env, cwd=root, input=b'{"op":"claude_login"}',
                       capture_output=True, timeout=90, check=True)
        assert marker.exists() == opens, probe
        marker.unlink(missing_ok=True)
    del env["FIXTURE_CLAUDE"]
    del env["FIXTURE_AUTH"]
    assert run("check", code=0)["codex.suno"] == "ready"
    assert "indeterminate" not in run.steps["codex.suno"]
    if windows:
        (tools/"claude.cmd").rename(tools/"hidden")
        assert run("check",code=0)["claude.cli"]=="missing"
        assert run.steps["claude.cli"]["optional"]
        assert run("check","--clients","claude")["claude.cli"]=="missing"
        (tools/"codex.cmd").rename(tools/"hidden2")
        assert run("check")["clients.cli"]=="missing"
        (tools/"hidden2").rename(tools/"codex.cmd")
        (tools/"hidden").rename(tools/"claude.cmd")
    current = codex.read_bytes()
    codex.write_bytes(originals[codex])
    run("check")
    assert "restart" in run.steps["codex.pressure"]["detail"]
    codex.write_bytes(current)
    (root / "settings.txt").unlink()
    del env["SUHINA_DATA"]
    # Reproduce interruption immediately after the atomic profile replacement.
    journal = root / ".pressure-one/setup.json"
    data = json.loads(journal.read_bytes())
    for key, item in data.items():
        if key.endswith(".codex.pressure"):
            item["pending"] = hashlib.sha256(codex.read_bytes()).hexdigest()
    journal.write_bytes(json.dumps(data).encode())
    assert run(*opts) == states
    moved = root / "moved"
    app.rename(moved)
    worker = moved / worker.name
    assert run(*opts)["codex.pressure"] == "changed"
    # A different profile must never silently abandon owned entries.
    env["CODEX_HOME"] = str(root / "other")
    assert run("undo", code=1)["app.profiles"] == "failed"
    assert run.steps["app.profiles"]["reason"] == "owned_skipped"
    env["CODEX_HOME"] = str(root)
    old_path = env["PATH"]
    env["PATH"] = str(root / "no-tools")
    codex.chmod(0o444)
    try:
        assert run("undo", code=1)["codex.pressure"] == "failed"
        assert run.steps["codex.pressure"]["reason"] == "client_missing"
    finally:
        codex.chmod(0o644)
    assert run("undo", code=0)["codex.pressure"] == "ready"
    env["PATH"] = old_path
    assert all(p.read_bytes() == content for p, content in originals.items())
    for p in originals:
        p.unlink()
    assert run("plan")["claude.cli"]=="needs_person"
    assert not claude.exists()
    run("apply", "--yes")
    assert run.steps["claude.cli"]["detail"].startswith("Registered. One step left for you:")
    assert "finds songs" in run.steps["claude.pressure"]["title"]
    assert "edits the open project" in run.steps["claude.pressure_live"]["title"]
    run("undo", code=0)
    assert all(not p.exists() for p in originals)
    existing = ("[mcp_servers.pressure]\ncommand = " + json.dumps(str(worker), ensure_ascii=False)
                + '\nargs = ["sources"]\n').encode()
    codex.write_bytes(existing)
    assert run("apply", "--yes", "--clients", "codex")["codex.pressure"] == "ready"
    run("undo", code=0)
    assert codex.read_bytes() == existing
    codex.write_bytes(b"[mcp_servers.pressure]\ncommand = 'elsewhere'\n")
    assert run("apply", "--yes", "--clients", "codex")["codex.pressure"] == "changed"
    codex.write_bytes(codex.read_bytes().replace(b"--attach", b"--changed"))
    assert run("undo")["codex.pressure_live"] == "changed"
    assert b"elsewhere" in codex.read_bytes() and b"--changed" in codex.read_bytes()
    # The edited registration is still on this profile's ledger. The owner
    # removes it manually before changing the profile to a symlink below.
    codex.write_bytes(b"# removed by owner")
    assert run("undo", code=0)["codex.pressure_live"] == "ready"
    codex.write_bytes(b"[broken")
    run("apply", "--yes", "--clients", "codex", code=1)
    assert "Malformed" in run.steps["codex.cli"]["detail"]
    assert codex.read_bytes() == b"[broken"
    codex.write_bytes(b"# read only")
    codex.chmod(0o444)
    try:
        run("apply", "--yes", "--clients", "codex", code=1)
        assert "read-only" in run.steps["codex.pressure"]["detail"]
    finally:
        codex.chmod(0o600)
    target = root / "dotfiles"
    codex.rename(target)
    try:
        codex.symlink_to(target.name)
    except OSError:
        if not windows:
            raise
        print("Windows link creation unavailable")
    else:
        owned = not windows or windows_owned_target(target, env)
        result = run("apply", "--yes", "--clients", "codex")
        if owned:
            assert result.get("codex.pressure") == "ready", (result, run.steps["codex.cli"]["detail"])
            assert codex.is_symlink() and b"mcp_servers.pressure" in target.read_bytes()
            run("undo", code=0)
        else:
            assert result["codex.cli"] == "needs_person", result
            assert "user-owned" in run.steps["codex.cli"]["detail"]
            assert "codex.pressure" not in result and "codex.pressure_live" not in result
        assert codex.is_symlink() and target.read_bytes() == b"# read only"
        target.unlink()
        assert run("plan","--clients","codex")["codex.cli"] == "needs_person"
        codex.unlink()
    if windows:
        (tools / "codex.cmd").unlink()
        assert run("plan", "--clients", "codex")["codex.cli"] == "missing"
    print("setup fixtures passed")


if __name__ == "__main__":
    if sys.argv[1] == "fake":
        fake()
    else:
        with tempfile.TemporaryDirectory() as folder:
            test(Path(folder))
