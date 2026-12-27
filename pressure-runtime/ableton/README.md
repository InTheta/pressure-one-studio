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

## Choose a route for a Live project

| What you want to keep | How to bring it into Pressure One |
| --- | --- |
| The sound of a Live instrument or rack | Export that track as a WAV in Live. Use the same start and end for all tracks, including effect tails. Load the files together in Pressure One and compare the first downbeat with the original. |
| Editable notes | Export a MIDI clip. Recreate the sound with an installed instrument, or send its notes to Live as described below. |
| A third-party effect or instrument | Scan the installed [VST3 plug-in](https://help.ableton.com/hc/en-us/articles/209071729-Using-VST-plug-ins-on-Windows) separately in each host. Check the preset and automation manually. A Live rack is not a VST3 file. |
| A sample | Import a local audio file for which you have permission. Keep the original project and its media together. |

### Play a Live instrument from Pressure One

This routing recipe still needs a two-host playback check.

1. Create a [virtual MIDI bus](https://help.ableton.com/hc/en-us/articles/209774225-Setting-up-a-virtual-MIDI-bus) and give it a distinct name.
2. In Live, enable Track input for that port. On a MIDI track with the instrument, set MIDI From to the port and channel 1, then set Monitor to In. Leave output to that MIDI bus disabled to prevent feedback.
3. In Pressure One, choose the same port and channel 1 under [MIDI To](../../docs/spec/midi-output.md). Play one short note. Check that the note stops when released. If both instruments sound, disable the local instrument.
4. MIDI carries the performance. Record the instrument in Live and export a WAV for the mix, or use a separate audio loopback route. Keep input monitoring off on the return until you have checked the routing.

MCP can coordinate commands in each application when both connections work.
It does not transport a continuous audio signal or guarantee sample-accurate timing.
