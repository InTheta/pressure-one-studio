---
description: Setting up Pressure One on Windows, macOS and Linux, by hand or through Claude Code or Codex - the install scripts, the first-launch warning, a first edit in the demo, connecting agents, an OpenRouter key with a limit, going back a version and removing the app
read_when: install Pressure One, setup, install.ps1, install.sh, first launch, SmartScreen, Gatekeeper, Open Anyway, connect Claude Code, connect Codex, OpenRouter key, rollback, uninstall, agent skill
type: howto
status: draft
last_verified: 2026-12-31
covers:
  - site/install.ps1
  - site/install.sh
  - skills/pressure-one-setup/SKILL.md
---

# Set up Pressure One

You can hear the demo and make an edit without an account, a key or an agent. Install it yourself, or ask Claude Code or Codex to do it.

Parts marked **Needs Beta 5** do not work in Beta 4.

## Before you start

| System | You need |
| --- | --- |
| Windows | 64-bit Windows 10 or 11 on an Intel or AMD processor. Arm PCs are untested. Nothing else to install |
| macOS | macOS 13 or later, Apple silicon or Intel. Nothing else to install |
| Ubuntu / Linux | x86_64 with glibc 2.39 or later, such as Ubuntu 24.04, and a desktop session. A standard Ubuntu desktop needs nothing else |

Allow about 500 MB of free disk space on Windows and Linux, and 800 MB on a Mac. The first download is 80 to 165 MB.

WSL, minimal images and custom Linux desktops can lack audio or graphics libraries. The install script names the missing ones and ends with the command to run. This is the full list for Ubuntu 24.04:

```sh
sudo apt install libasound2t64 libdbus-1-3 libssl3t64 libgcc-s1 libegl1 libgl1 libfontconfig1 \
  libwayland-client0 libwayland-egl1 libxkbcommon0 libxkbcommon-x11-0 libx11-6 libx11-xcb1 \
  libxcursor1 libxi6 libxrender1
```

Saving an OpenRouter key on Linux also needs a running keyring, such as GNOME Keyring.

## Install it yourself

The install script downloads the newest release, compares its SHA-256 with the one published beside it, and installs for you alone. It never asks for administrator rights.

**Windows.** Open PowerShell and run:

```powershell
irm https://raw.githubusercontent.com/InTheta/pressure-one-studio/pressure/site/install.ps1 | iex
```

**macOS and Linux.** Open Terminal and run:

```sh
curl -fsSL https://raw.githubusercontent.com/InTheta/pressure-one-studio/pressure/site/install.sh | sh
```

Without `curl`, use `wget -qO-` in place of `curl -fsSL`.

To read the script first, open the address in a browser. You can also [download a release](https://github.com/InTheta/pressure-one-studio/releases) and unpack it yourself.

The checksum shows that the download is complete and unchanged. It comes from the same GitHub release, so it does not prove who built it.

| System | Where it goes | How to open it |
| --- | --- | --- |
| Windows | `%LOCALAPPDATA%\Programs\Pressure One` | Start menu |
| macOS | `~/Applications` | Finder → Go → Home → Applications |
| Linux | `~/.local/share/pressure-one` | Application menu |

Running the script again installs a newer release if there is one, and otherwise changes nothing.

## The first time you open it

The betas have no paid Windows or Apple signature, so your system may warn you once. The install script marks the app as downloaded, as a browser would, so you get the system's normal check.

### Windows

1. Windows may say **Windows protected your PC**. Choose **More info**.
2. Check that the app is **Pressure.exe**. The publisher shows as unknown.
3. Choose **Run anyway**.

If Smart App Control blocks the app, this beta cannot run on that PC. Leave Smart App Control on.

### macOS

1. Open Pressure One. macOS says it cannot check the app. The wording depends on your version. Close the message, but do not move the app to the Trash.
2. Within about an hour, open **System Settings → Privacy & Security** and scroll down to **Security**. Choose **Open** beside the note about Pressure One, then **Open Anyway**.
3. Enter your login password when asked.

Apple [advises against](https://support.apple.com/guide/mac-help/mh40617/mac) opening apps this way unless you trust where they came from. If you are not sure, stop here.

A new version asks again. Until you have done this, macOS also blocks the companion programs that agents use, without an error message.

### Linux

There is no first-launch warning. The checksum is the only check.

If you would rather not continue on any system, [remove the app](#remove-it).

## Make your first edit

1. Choose **Help → Open Night Signal demo**.
2. Select **Arrangement** and press **Space**. If you hear nothing, check **Options → Settings → Audio**.
3. Turn down **Hats** and listen to the change.
4. Choose **Edit → Undo**.

## Let your agent do it

Paste this into Claude Code or Codex:

> Read https://raw.githubusercontent.com/InTheta/pressure-one-studio/pressure/skills/pressure-one-setup/SKILL.md and set up Pressure One for me.

The agent shows you one plan, waits for your yes, then installs, checks and connects everything. You clear the first-launch warning, finish any sign-ins in the browser and turn on agent access. It should never ask for a key or password in the chat.

To keep the skill for later, install it with one line. On Windows:

```powershell
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/InTheta/pressure-one-studio/pressure/site/install.ps1))) -Skill all
```

On macOS and Linux:

```sh
curl -fsSL https://raw.githubusercontent.com/InTheta/pressure-one-studio/pressure/site/install.sh | sh -s -- --skill all
```

Use `claude` or `codex` instead of `all` for one of them. Claude Code reads it from `~/.claude/skills` and Codex from `~/.agents/skills`. If you set `CLAUDE_CONFIG_DIR` or `CODEX_HOME`, it goes into `skills` there. If you changed the skill yourself, the script leaves it alone and tells you. Start a new session, then ask it to set up Pressure One.

## Connect an agent yourself

**Needs Beta 5.** The setup command checks your computer, shows a plan and changes nothing until you add `--yes`. Run it from the app's program folder:

- Windows: `%LOCALAPPDATA%\Programs\Pressure One\app`
- macOS: `~/Applications/Pressure One.app/Contents/MacOS`
- Linux: `~/.local/share/pressure-one/app`

```text
pressure-runtime setup check
pressure-runtime setup plan  --clients claude,codex
pressure-runtime setup apply --clients claude,codex --yes
```

In PowerShell, write `.\pressure-runtime.exe`. On macOS and Linux, write `./pressure-runtime`.

Add `--with` for extras, separated by commas:

| Extra | What it does |
| --- | --- |
| `suno` | Connects Suno to Codex. You sign in through the browser. Uses your Suno plan |
| `openrouter-mcp` | Gives your agent OpenRouter's tools. You sign in through the browser, without a key. Model calls are billed |
| `stems` | Downloads HTDemucs 4 for stem splitting, 166 MB. Its author allows it for scientific purposes only |

Existing entries in your Claude Code and Codex settings stay as they are. `pressure-runtime setup undo` removes only what setup added.

Then, in Pressure One, open **Options → Settings → Agents and updates** and turn on **AI agents edit projects**. It is off until you do. Start a new agent session and approve the connection when Pressure One asks.

In Beta 4, choose **Agents → External MCP → Copy MCP config** in the app and add it to your agent.

## OpenRouter

There are two separate connections:

- **In the app**, OpenRouter needs an API key.
- **In Claude Code or Codex**, the `openrouter-mcp` extra signs in through the browser and needs no key.

Model calls through either are billed to your OpenRouter account.

### Make a separate key

1. Open [OpenRouter → Keys](https://openrouter.ai/settings/keys) and create a key named **Pressure One**. Do not reuse a key from another app.
2. Set a small credit limit. A monthly reset is a good start.
3. Set an expiry date. You can make a new key when it runs out.
4. Copy the key straight into Pressure One, or run `pressure-runtime key` and paste it at the hidden prompt.

The key is saved in Windows Credential Manager, the macOS Keychain or your Linux keyring. Never paste it into a chat, a project or a command.

An ordinary key is enough. A management key can create other keys, so Beta 5 refuses to use one.

**Needs Beta 5.** `pressure-runtime key status` shows whether a key is saved, its limit, what remains and when it expires. It makes no model call.

### Remove it

1. **Needs Beta 5.** Run `pressure-runtime key remove`. In Beta 4, delete it in the system's own password app.
2. Delete the key on the OpenRouter page. This is the step that stops it working everywhere.

Removing Pressure One does not delete a saved key.

## Third-party plug-ins

Third-party plug-ins, such as VST3, run in the desktop app only. Install and license each one on every computer where you open the project. Pressure One does not copy them for you.

- **Built-in effects** travel with the project and need no install.
- **In the cloud**, you hear third-party plug-ins through the mix saved with your song. **Needs Beta 5.** That mix is finished audio: you can play it, but not change the plug-ins in it.
- **Planned, not in Beta 5:** bouncing single tracks for the cloud, and editing a desktop session in the browser.

## Go back a version

The script keeps the version it replaced. Close Pressure One first. On Windows:

```powershell
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/InTheta/pressure-one-studio/pressure/site/install.ps1))) -Rollback
```

On macOS and Linux:

```sh
curl -fsSL https://raw.githubusercontent.com/InTheta/pressure-one-studio/pressure/site/install.sh | sh -s -- --rollback
```

An older version may not open projects saved by a newer one, so keep copies before you update. **Help → Check for updates** in the Windows app does not keep the old version. Use the script when you want one to go back to.

## Remove it

Close Pressure One and your agents. Run the same command as above with `-Uninstall` (Windows) or `--uninstall` (macOS and Linux).

**Needs Beta 5.** This also removes the Claude Code and Codex connections that the setup command added. An entry you changed yourself stays, and the script names it. If one that setup added cannot be removed, the app stays too, and you can try again or add `-Agents keep`. If another copy of Pressure One is on the computer, the script stops and asks you to add `-Agents remove` or `-Agents keep` (`--agents` on macOS and Linux), because the connections may belong to that copy. In Beta 4, or on a Mac where you never approved the app, the script prints the commands to remove them yourself.

This removes the app, the kept version and the menu entry. Your projects, settings, saved keys and stem model stay.

## Script options

| Windows | macOS and Linux | Effect |
| --- | --- | --- |
| `-DryRun` | `--dry-run` | Say what would happen and change nothing |
| `-Version 0.1.0-beta.4` | `--version 0.1.0-beta.4` | Install that version |
| `-InstallDir FOLDER` | `--dir FOLDER` | Install in another new or empty folder. Use it again for later runs |
| `-Archive FILE` | `--archive FILE` | Install a release archive you already have, with SHA256SUMS beside it |
| `-Agents keep` | `--agents keep` | With uninstall: leave the agent connections. `remove` takes them out |
| `-Launch` | `--launch` | Open the app when done |
| `-Quiet` | `--quiet` | Print only problems and the result |

Exit codes are 0 for done, 1 for failed and 2 when something needs you first. If a download, a check or the disk fails, the version you had stays in place.

For other messages, see the skill's [troubleshooting page](../../skills/pressure-one-setup/references/troubleshooting.md).

## Sources

- Apple: [Safely open apps on your Mac](https://support.apple.com/en-us/102445), [Open a Mac app from an unknown developer](https://support.apple.com/guide/mac-help/mh40616/mac)
- OpenAI: [Codex skills](https://developers.openai.com/codex/skills)
- OpenRouter: [MCP server](https://openrouter.ai/docs/guides/overview/mcp-server), [limits](https://openrouter.ai/docs/api/reference/limits)
