# Pressure One | Windows bridge preflight

Run from this directory in PowerShell on the machine hosting Live and the
MCP server. This optional support script reads the process and TCP listener
tables once. It opens no socket, starts no DAW, reads no set or preferences,
and changes no configuration. It is independent of the editor and Cargo.

```powershell
pwsh -NoProfile -File ./check-bridge.ps1
pwsh -NoProfile -File ./test-bridge.ps1
```

The target is the local Ableton Studio MCP bridge (TCP 9877 in the observed
setup). Supply `-Port 9878` only if your bridge already uses that port.
The result is one JSON object. Process counts are hints based on Windows
image names. A client can be Python-hosted or start on demand.

| Exit | State | Next step |
| --- | --- | --- |
| 0 | candidate | Ask the attached Ableton MCP for `get_session_info` and verify a real session response. An error can arrive as plain text even on tool success. |
| 1 | live_absent | No matching Live process was seen. Check whether the intended Live instance is open. |
| 2 | no_listener | Live was seen. Check the port and selected control surface. |
| 3 | owner_mismatch | Another or unidentified process owns a loopback listener. Check the port locally before sending anything. |
| 4 | non_loopback | A wildcard or other network binding exists. Review exposure before use. |
| 5 | inspection_failed | Windows could not supply the snapshot. Check NetTCPIP availability and local permissions. |

Only explicit 127.0.0.1 and ::1 bindings qualify. A single snapshot can race
process changes. It cannot authenticate a listener, establish protocol
compatibility, identify the intended set or grant permission to edit it.
Pressure One's own MCP attachment is separate.

For the 2.x bridge, check for AbletonStudioMCP in the User Library's Remote
Scripts folder and in Settings > Link, Tempo & MIDI > Control Surface.
The package recommends None for both MIDI ports. Check for a conflicting
legacy AbletonMCP selection. See [the official remote script guide](https://help.ableton.com/hc/en-us/articles/209072009-Installing-third-party-remote-scripts)
and [bridge setup](https://pypi.org/project/ableton-studio-mcp/2.6.1/).
The tests use synthetic snapshots only.
