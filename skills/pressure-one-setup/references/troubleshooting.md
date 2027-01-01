# Pressure One setup troubleshooting

Find the symptom, do the step, then run `setup check` again. Retry an install or `apply` once. If it fails twice the same way, stop and show the message.

## Installer

| Message | Do |
| --- | --- |
| Pressure One is open | Ask the person to save and close it. Never end the process |
| An agent is still connected (uninstall) | Ask them to close Claude Code, Codex and similar apps |
| Another copy of Pressure One is at (uninstall) | Ask whether to remove the agent connections too, then add `-Agents remove` or `-Agents keep` (`--agents`) |
| These agent connections could not be removed, or could not tell (uninstall) | Pressure One is still installed. Ask them to close Claude Code and Codex, then retry once. Or, if they agree to leave those entries, use `-Agents keep` (`--agents keep`) |
| The earlier version is damaged or incomplete | The installed version is unchanged. Install the version they want with `-Version` (`--version`) |
| This stopped partway | Nothing is lost. Run the same command again |
| The skill has files that were changed or added | It was left alone. Ask before moving it, then install again |
| Could not reach GitHub | Check the connection. GitHub also limits anonymous requests per hour. A known version needs no lookup: `-Version 0.1.0-beta.4` or `--version 0.1.0-beta.4` |
| Does not match its published SHA-256 | Try once more. If it repeats, stop. Do not install the file another way |
| Not enough disk space | Ask them to free the amount shown, or choose a folder with `-InstallDir` or `--dir` |
| Something this script did not install | Another copy or other files are there. Choose a new or empty folder. Do not move or delete what is there |
| ONE MORE STEP (Linux) | The app is installed. Give them the `sudo apt install` line it printed |
| Older than the build needs (Linux) | The build needs glibc 2.39, as in Ubuntu 24.04. It cannot run on that system |

`irm` missing or script errors in a Command Prompt: run it in PowerShell.

## First launch

- **Windows protected your PC.** More info → Run anyway. The publisher shows as unknown because this beta is not signed.
- **Smart App Control blocked it.** The beta cannot run on that PC. Do not suggest turning Smart App Control off.
- **macOS could not verify the app.** Close the message without moving the app to the Trash. Then, within about an hour: System Settings → Privacy & Security → Open beside Pressure One → Open Anyway. On a managed Mac or PC, the administrator decides.
- **A companion program is blocked on macOS.** It prints nothing, does not finish and may leave a prompt on screen. The person has to open Pressure One itself first. Whether that also frees the companion programs is not confirmed. If one stays blocked, tell the person to close the prompt, say that agents cannot connect on this Mac with this beta, and stop. Do not remove the quarantine mark.

## Setup steps

| Step | If it is not `ready` |
| --- | --- |
| `app.files` | Run the installer again. It repairs a changed copy |
| `app.audio` | Ask them to choose an output under Options → Settings → Audio |
| `app.agent_access` | Only the person can turn on AI agents edit projects. Pressure One must be open |
| `claude.cli`, `codex.cli` | They install and sign in to that app first. Skip it if they do not use it |
| `*.pressure_live`, `*.pressure` | `missing`: apply. `changed`: often an older copy of Pressure One. Show both paths and ask which to keep |
| `codex.suno` | Browser sign-in. Desktop Suno goes through Codex. A sign-in in Claude Code does not count |
| `*.openrouter_mcp` | `claude mcp login` or `codex mcp login` with the name shown in the step |
| `openrouter.key` | They enter it in the app or at `pressure-runtime key`. Never in chat |
| `cloud.account` | Optional. File → Cloud projects… in the app |
| `stems.model` | Needs a yes to the terms and size in the plan |

`setup undo` removes what `apply` added and keeps the person's other settings. Ask before using it.

## Demo and edit

- **`recover status` shows no editor.** Pressure One is closed, or agent access is off.
- **Missing or changed saved project.** The active tab changed. Read `recover status` again and check that it is Night Signal.
- **Connection denied.** The person declined. Ask before trying again.
- **No sound.** Check the output, the system volume and that the demo is playing. An edit can succeed without sound.
- **Hats is no longer at -12 when you go to put it back.** Someone changed it. Leave it, and tell the person its earlier level.

## Connect without the setup engine

Beta 4 has no `setup` command. Register the two servers through the agent's own command, with the full path to the programs (`.exe` on Windows). First run `claude mcp get pressure_live` or `codex mcp get pressure_live`. If an entry exists, show it and ask.

```sh
claude mcp add --scope user pressure_live -- "APP/suhina-cli" mcp --attach
claude mcp add --scope user pressure -- "APP/pressure-runtime" sources
codex mcp add pressure_live -- "APP/suhina-cli" mcp --attach
codex mcp add pressure -- "APP/pressure-runtime" sources
```

Suno and OpenRouter tools, if agreed. Sign-in opens in the browser:

```sh
codex mcp add suno --url https://api.suno.com/mcp
codex mcp login suno
claude mcp add --scope user --transport http openrouter https://mcp.openrouter.ai/mcp
claude mcp login openrouter
codex mcp add openrouter --url https://mcp.openrouter.ai/mcp
codex mcp login openrouter
```

In Beta 4, stem splitting needs a model file the person already has.
