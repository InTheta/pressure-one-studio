---
name: pressure-one-setup
description: Install, update, check or repair Pressure One on Windows, macOS or Linux, connect it to Claude Code or Codex, and make a first audible edit in the demo. Use when someone asks to set up, install, connect, fix or remove Pressure One, or when its MCP tools are missing.
---

# Set up Pressure One

Get the person from nothing to one edit they can hear. Do the work yourself. Ask them only for what a person must do, and ask for it together.

## Rules

- Never ask for, read, print or accept a key, password or sign-in code in chat. If someone pastes a key, tell them to delete it at the provider and make a new one. Do not use it.
- Never spend credits. No generation, split, unlock or model call through Suno or OpenRouter during setup.
- Never turn off or work around SmartScreen, Gatekeeper, antivirus or execution policy. The person clears the first-launch warning.
- Never use `sudo`. If a Linux library is missing, give the person the command the installer prints.
- Report only what you checked. A command that ran is not proof that sound came out.

## 1. Agree the plan once

Preview the install. This changes nothing.

Windows, in PowerShell:

```powershell
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/InTheta/pressure-one-studio/pressure/site/install.ps1))) -DryRun
```

macOS and Linux:

```sh
curl -fsSL https://raw.githubusercontent.com/InTheta/pressure-one-studio/pressure/site/install.sh | sh -s -- --dry-run
```

Then send one message with the whole plan and wait for one yes:

- the version, download size and folder from the preview
- which agents to connect: Claude Code, Codex or both
- **Suno** (optional): browser sign-in. Uses their own plan
- **OpenRouter tools** (optional): browser sign-in, no key. Model calls are billed by OpenRouter
- **Stem splitting** (optional): HTDemucs 4, a 166 MB download. It is not part of Pressure One and comes from Hugging Face. Its author allows the model **for scientific purposes only**. Say that someone making music to release should check whether they may use it. Include it only if they accept that. Without it they still have the Low, Mid and High split, stems from Suno and their own stems
- what they will do: clear the first-launch warning, finish sign-ins, turn on agent access

## 2. Install

Run the same command without the dry-run option. Exit code 2 means the person has to act first. The message says how. On any other failure the previous version is still in place.

The installer prints a line that starts with `Programs are in:`. Use that folder. Do not guess it: people can install elsewhere. Below, `pressure-runtime` means the program in that folder, by full path.

Ask the person to open Pressure One now. Pass on the first-launch steps the installer printed.

**On macOS, stop here until they say it opened.** Until then macOS blocks `pressure-runtime` and `suhina-cli` too, with no output and a prompt left waiting. Do not run either before that. Then test once, giving up after 15 seconds:

```sh
P="THE FOLDER THE INSTALLER PRINTED"
"$P/suhina-cli" --version & p=$!; (sleep 15; kill $p 2>/dev/null) & wait $p; echo "exit $?"
```

A version and `exit 0` mean you can go on. Anything else means macOS still blocks the companion programs. Say so, do not try again and do not work around it. The app itself works without an agent. See [troubleshooting](references/troubleshooting.md).

## 3. Connect

Offer Codex (GPT), Claude Code and Suno first. Suno needs Codex even when Claude writes the lyrics. Keep T3 Code and OpenRouter off unless requested. Do the work for the person. Never ask them to type setup commands.

### Setup over MCP

Launch the verified sibling `pressure-runtime` with argument `setup-mcp` as a temporary stdio MCP server for this setup only. Use `pressure_setup` from its tool list. Keep it separate from the project session and close it when finished. If your host cannot attach a temporary server, run the bundled [setup client](scripts/setup_mcp.py) yourself with Python, the absolute runtime path and one JSON request on stdin.

1. Call `{"action":"check"}`. On Windows with WinGet or macOS with Homebrew, install an agreed missing client with `{"action":"install","client":"codex","confirmed":true}`. Use `claude` for Claude Code. Only install `t3` on request and only through Homebrew on macOS. Recheck after installation. If the package manager is unavailable or requires agreement, use the app's download link and leave consent to the user.
2. Use `sign_in` with the chosen client and `confirmed:true` for Codex or Claude. The person completes browser consent. Check the result before proceeding.
3. Use `{"action":"plan","client":"codex","suno":true}` for an agreed Codex and Suno setup. Omit Suno for Claude. Use `openrouter:true` only for an explicitly requested OpenRouter MCP registration. Show the changes, then send the same options with `action:"apply"` and `confirmed:true` after approval. Use `{"action":"connect_suno","confirmed":true}` to register just Suno and launch sign-in. Check again after consent.
4. Never send an API key to the tool. OpenRouter keys go into the app. Use `{"action":"undo","confirmed":true}` only to remove all setup-owned registrations at the person's request. Do not repeat a write after an uncertain reply. Check first.

### CLI fallback for the agent

If the program has no `setup` command, it is Beta 4 or older. Then use [Connect without the setup engine](references/troubleshooting.md).

```text
pressure-runtime setup check --clients claude,codex --json
pressure-runtime setup plan  --clients claude,codex --with suno --json
pressure-runtime setup apply --clients claude,codex --with suno --yes --json
```

Pass only the clients and extras they agreed to. Leave out `--with` if there are none. Before `apply`, compare the plan with what they agreed. Ask again only if it differs, such as a new size, new terms or a `changed` step.

Exit codes: 0 done, 1 failed, 2 needs a person. Steps with `"optional": true` never count. On exit 0 you are done: mention optional steps once, as extras, and do not run `check` again to clear them. Exit 2 right after `apply` is normal: it lists what the person still has to do.

Handle each required step by its `state`:

| `state` | Do |
| --- | --- |
| `ready` | Nothing |
| `missing` | Run `apply` for it if it was agreed. Otherwise leave it |
| `changed` | An entry with that name points elsewhere. Show it and ask. Never overwrite it |
| `needs_person` | Collect these and ask for them in one message, with each `action` |
| `failed` | Read `detail`, fix the cause, run `check`, then retry once. See [troubleshooting](references/troubleshooting.md) |
| `skipped` | Say it was skipped and why |

## 4. Ask the person, once

Send one list with only the lines that apply:

1. Finish the Suno and OpenRouter sign-ins in the browser windows that open.
2. In Pressure One, open **Options → Settings → Agents and updates** and turn on **AI agents edit projects**.
3. Choose **Help → Open Night Signal demo**, then press **Space** to hear it.
4. Approve the connection prompt when it appears.

For OpenRouter inside the app, they need a separate key. Point them to the [OpenRouter section of the guide](https://github.com/InTheta/pressure-one-studio/blob/pressure/docs/guide/setup.md#openrouter). They enter the key in the app or at the hidden prompt of `pressure-runtime key`, in their own terminal. `pressure-runtime key status --json` tells you whether it is saved.

## 5. Make one edit and put it back

New MCP entries load in the next session, so use the bundled client now. Never use `edit.undo` here: while you wait, the person may have made an edit of their own, and it would undo that one.

1. Run `pressure-runtime recover status`. Check that `info` describes Night Signal. If not, ask them to select its tab. Never edit another project. Keep this `target`.
2. Send one request on stdin to `pressure-runtime recover command`, with `target` copied exactly:

   ```json
   {"target": {}, "id": "project.tracks", "params": {}}
   ```

3. Find **Hats**. Note its track ID and its exact `volume_db`. If it is already at -12 dB, skip this edit, say so and go to the report.
4. Ask the person to play the demo and listen. Then read the tracks again, because they may have moved Hats meanwhile. Note its level now: this is the earlier level to put back. If it is now at -12 dB, skip this edit and say so. Otherwise send `track.setVolume` with `{"tracks": ["ID"], "db": -12}` and read the tracks once more. Go on only if Hats is at -12.
5. Ask if they heard the hats drop.
6. Put it back. Run `recover status` and read the tracks again first. If the `target` is the same as before, the same track ID is still Hats and its level is still -12, send `track.setVolume` for that ID with the exact earlier level, then read it once more. Otherwise stop: change nothing, say what is different and tell them the earlier level. Use `"-inf"` if the earlier level was silence.

If a request is interrupted, read the state before anything else. Never repeat an edit you are unsure about.

## 6. Report

Run `setup check --json` once more. If an entry you added is gone, a running agent wrote its settings over it: ask them to close that agent, run `apply` again and restart it. Tell them in a few lines what is ready, what they skipped, what still needs them, whether they heard the edit, and that a new agent session will show the `pressure_live` and `pressure` tools. To go back a version or remove the app, run the installer with `-Rollback` or `-Uninstall` (`--rollback`, `--uninstall`). Uninstall also removes the connections setup added. If it stops because a connection is still there, pass on the message and ask whether to try again or leave it. If it stops because another copy is installed, ask the person whether to add `-Agents remove` or `-Agents keep` (`--agents`). Projects stay either way.
