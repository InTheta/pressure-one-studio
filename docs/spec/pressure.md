---
description: Pressure mix review, elapsed time, Break Lab clip transfers and Dub Roll
read_when: Pressure, mix review, Break Lab, Dub Roll, elapsed time, loop hold, triplets
type: spec
status: current
last_verified: 2026-12-23
covers:
  - crates/ui/src/app/pressure.rs
  - crates/ui/src/app/pressure/studio.rs
  - crates/ui/src/app/pressure/workspaces.rs
  - crates/ui/src/app/pressure/workspaces/preview.rs
  - crates/ui/src/app/pressure/workspaces/transport.rs
  - crates/ui/src/app/pressure/workspaces/tasks.rs
  - crates/ui/src/arrangement/arrangement_view/elapsed.rs
  - devices/dub-roll/src/lib.rs
  - devices/dub-roll/panel.json
  - crates/ipc/src/agent_peer.rs
---
# Pressure mix review in Suhina

Pressure opens with the full timeline width. F10 or the application bar toggles a right side panel. Closing it returns its width to the DAW.
The panel samples mixer levels during playback on the UI thread. Freeze a report for review.
A project switch or edit invalidates the report. Solo, automated volume, frozen and nonregular
channels are protected. One deliberate apply runs one undoable mixer command. External review
requires explicit consent and sends the typed request, protection flags, role labels, levels and numeric track identifiers.
No browser, network or model is required to edit or review locally.

## Floating agent prompt

In Arrangement, select **Agent prompt** or press **Ctrl+F10**. The card shares the draft, focus, model, effort and task permission with the side panel. Escape dismisses a focused menu before the card. The prompt uses the side panel in Launcher and when the timeline is too small. You can still use an external MCP client with the prompt closed.

## Handoff to T3 Code

With agent access enabled, choose **T3 Code** in the prompt's provider picker or the Agents mode bar. The picker copies your unsent text to the review box. The MCP tab remains available for server configuration. Enter the ID of an idle local T3 Code thread and a text prompt. Use **Check T3 thread** to read the provider and model without sending anything. Check the destination, approve the exact prompt and select **Send to T3 Code**. Editing either field clears approval. The bundled demo does not allow sends.

The worker uses the installed T3 command and passes the text on standard input. No project data, media or credentials are attached automatically. A successful handoff means the command accepted the message. Read the response in T3 Code and check the thread before repeating an uncertain send. The thread retains its own tools, permissions, model and billing. Editor focus does not restrict those tools. Avoid threads waiting for user input because a message can answer a pending question.

## Suno MCP

For song creation, check the Suno account and open **Model** in the song editor. New songs start with **v6.1** when the account lists it. Choose a different version to override it. Reopening a saved draft preserves its selection. **Suno default** leaves model selection to the provider. A custom model replaces the version choice. The worker checks access before submission. The writing model and the Suno generation model are independent.

The Suno MCP view in the F10 panel uses the launcher's helper and the existing Codex OAuth
session. Opening the view sends nothing. A button requests account usage or recent song titles.
When authentication is required the user can start browser sign-in. These actions run off the UI
thread and send no project data. They cannot generate music or spend credits.

Opening the **Suno** view checks plan, entitlements, audio and download balances,
visual credits and available prices in the background. These reads use the connected
account without sending any project media. A new check is eligible after five minutes
or a submission. **Refresh plan** requests a fresh reading. Review shows the last
reported two-stem, twelve-stem or sound price when available. The audio price list
does not quote standard song generation. Visuals use a separate quote.

Use **Upload audio…**, paste a file's path, or drop one local WAV or MP3 on the Suno view
(see [What can be dropped](#what-can-be-dropped-on-the-suno-view)). Choosing the file only
stages a local path. **Review upload** validates the audio and fingerprints the bytes. Confirm and submit separately to
upload. Replacing a source invalidates its approval. Uploads are limited to 400 MB.
After an approved split, Create checks the returned group for ready stems for up
to six reads while the panel is open. **Find split stems** can check again without
requesting another split.

Recent songs lists up to 24 results. Prepare stages an unlocked audio request
for review in Create without authorising a charge. Link file accepts an absolute path to the
user's own local audio for the current list. Drag a ready song to use the browser's
ordinary audio drop targets, snap and undo. Downloading alone never adds a clip.

## Live comparison

track.previewMix takes a tracks list and an equally long list of relative fader values in dB.
The session builds a temporary playback graph from the current project. The stored mixer,
save, export and undo history retain A. The audition rejects a solo, an active take, frozen,
muted or volume-automated channels, returns and groups, repeated channels and trims beyond
two dB. track.endPreviewMix restores the project graph. Ordinary edits or undo cancel B.
The UI also ends B when the side panel closes. Apply uses track.setMixerValues as one edit.
Four temporary pins retain relative trims and their comments in the current panel report only.
This is direct monitoring without a compensating master gain. The external review server
still exposes only current_mix. It cannot execute preview or apply commands.

## Arrangement audio into Break Lab on Windows

Open the floating Break Lab editor and drag an audio clip by its title onto the waveform.
The editor accepts 0.05 to 20 seconds. Split longer clips first. The transfer renders
the grabbed clip with its current offset, looping, gain, warp and fades before track effects.
Pressure cancels the lane move and starts a Windows file copy drag. WAVs are kept
in Break Lab Transfers next to the project, or in the temporary folder for an unsaved set.

## Time display

Hover the Arrangement bar numbers or drag vertically to show the magnifier.
The lower clock follows the tempo map. It shows minutes and seconds, adds hours
on longer sets and shows milliseconds at fine zoom. The readout shows the
transport position and arrangement end, or the time under the mouse on the strip.
The end includes markers and loop braces but excludes render tails.

## Dub Roll

Add the native **Dub Roll** audio effect to a vocal, drum or instrument track.
Start playback and let the desired sound pass through it. Press **Hold** to
repeat the most recent division. Select 1/2 through 1/64 notes and turn on
**Triplet** for two thirds of that length. **Move** scans back through the
captured signal at the next repeat boundary, up to four beats in eight seconds
of stereo history. Release Hold to return to the input. History is transient.
Playback from a seek needs the source audio before a hold to refill the buffer.

Turn **Filter** left for low pass or right for high pass. **Auto** sets sweep
depth and the second menu sets cycle length in beats or four-beat bars.
**Drive** rounds peaks, **Dub Echo** adds a filtered stereo dotted-eighth repeat
and **Feedback** controls its decay. **Mix** blends the effect with the source.

MCP uses device.add with id dub-roll, then device.setParam and device.setAutomation.
The parameter IDs in order are hold, division, triplet, move, filter, resonance,
auto, cycle, drive, echo, feedback and mix. Division and cycle choices start at
zero. For a rising roll, automate division from 1 to 2 to 3, briefly enable triplet,
then release hold on the downbeat. Use the same processing after a slicer or on a
sample track. No separate MIDI trigger or third-party instrument is required.

## Local agent prompts on Windows

The direct Codex desktop MCP connection can be allowed once, for this running
session, or on future launches. The app checks the Windows named-pipe peer,
the CLI next to the running app, and its live parent’s package family, image
and start time. Client-provided names are display text only. A script,
a different executable or a failed identity check only gets one-off approval.
This assumes a trusted local installation and OS account. It does not protect
against replacement of the CLI or manipulation of local processes.

Session or persistent consent covers other waiting connections with the same
verified identity. Clear **Always allow Codex** in the Agents settings to
prompt again for future connections. Disconnect a current connection in
the **MCP** count menu on the control bar or **Options → MCP connections**. Each row shows a connection ID so clients with the same name can be disconnected separately. Turning off agent access ends current connections and clears
session approval. File write permissions still apply independently.

## Arrangement versions in Pressure

In the F10 panel, capture A before editing. Split, move or trim clips,
then capture B. Save the project to keep both versions. The two slots live in
the native project extensions. Each stores the timeline, including take lanes
and markers. Both use the current mixer, tempo map and shared source content.
They do not duplicate audio. Removing a referenced track or clip source can
make a version unavailable. The editor validates the timeline before use.

Select A or B to hear it at the running transport position. The engine schedules
a graph transition, allowing about 80 ms of lead time for audio that requires
preparation. Return to Current or hide the panel to leave the preview. Save and
export use Current. Restore makes the auditioned timeline editable and returns
to Current. Undo reverses capture, replacement or restoration. Switching the
preview leaves the edit history alone.

For MCP, use the explicit project ID from `project.list` for each command.
Call `arrangement.captureVersion` with `slot` A or B and set `replace` to true
only when replacing a capture. Read `arrangement.versions` for clip counts and
the selected preview. Call `arrangement.auditionVersion` with A, B or Current
during playback, or `arrangement.restoreVersion` with A or B to edit a version.
Use `project.save` to persist changes. Stop recording and end any mix preview
before comparing.

## Reconnect Codex after Pressure restarts

Keep the same `suhina-cli mcp --attach` process running. After a disconnect,
call `project.list` first. The bridge waits up to 30 seconds for the desktop
endpoint, repeats the client's discovery or initialization handshake and waits
for the new tab list. Pressure still checks the connection's identity and asks
for approval when needed. Match the saved path in the fresh list, then call
`project.info` with the new ID before editing. A numeric ID can refer to a
different project after a restart.

An interrupted command may already have taken effect. The bridge never retries
it. Inspect the project before deciding whether to repeat an edit. If Codex
started the bridge before a CLI update, reconnect the MCP server once to load
the installed executable. Restarting Pressure alone keeps that old CLI running.

## Studio workspace

F10 has Stems, Suno, Create, Agents and Master views. Local audio is staged outside
the project. Selection is per take. Add uses the browser's guarded new-track drop
at beat zero with separate lanes. A completed provider job never edits a project.
Suno retrieval uses existing group and clip IDs and does not authorize credit use.
Suno and Lyria prompt jobs require a separate per-request cost confirmation.
The model receives the prompt without project audio. See the [attached generation
commands](../../pressure-runtime/README.md#generation-over-attached-mcp) for how
to query job receipts, cancel, recover after restart and audition a result. Master lists the current Main chain and
appends a chosen built-in or an enabled effect from plugin.list using device.add
or device.addPlugin. Comparisons lock these edits.

Stem import sets `clip.addFiles` to `warp: "off"` to preserve original speed across parts, even with conflicting tempo metadata.

## Native Studio mode

The Studio launcher enables an application-wide workspace switcher. With tab restoration selected and no tabs to restore it starts with a blank project. Arrangement retains
the upstream editor and F10 drawer. The Suno view takes the room of the timeline and the mixer.
Agents separates frozen meter review from explicitly authorized live MCP tasks.
Mastering uses the current Main channel with device.add, device.addPlugin,
device.read, device.setParam and device.setEnabled. The workspace and provider state
stay outside the project format. The companion pressure-runtime is a separate Cargo
workspace and runs on worker threads. Its source MCP server cannot authorize spending.

In Agents, **External MCP** shows the active tab, its connection state and **Copy MCP config**.
The button copies a `pressure_live` server entry for the `suhina-cli` beside the app, or
`suhina-cli` on PATH when it is not there. Task history covers tasks started in the app. Calls
from external clients are not listed.
**In-app prompt** keeps threads for each open project. Each thread has its own draft, provider,
model, reasoning level and task history. Threads stay in memory until the project closes.
Switching threads or projects clears task approval. **Dictate prompt** focuses the request for the
system's own dictation. The app records no speech.

Live control checks project.list, project.info, the active ID and source before each
operation. Native connection decisions still apply. Track names, mixer data and clip
positions may be shared, never source paths or audio. Each task allows up to twelve
bounded edits. The receipt records successful commands. Partial edits remain undoable.

The composer is one card: the request, the provider, model and effort pickers,
**Allow this task** and the send button, which is named "Run with" and the provider.
Click the empty space beside the controls to focus the request. Tab moves through
the controls in display order and ends on Send. When opened with the keyboard,
each picker starts on the current choice. Selecting an item or pressing Escape
returns focus to the picker. After clearing a draft, Ctrl+Z restores the text.
You must approve the restored request again.
Ctrl+Enter in the request does what the send button does and needs the same approval.
When it cannot send, the reason appears under the approval. The line under the card
always names who receives the data and that it uses a plan or credits. **Task scope and
data** shows the rest. Icon buttons keep a name for screen readers and a tooltip.
Connection details and verified receipts stay folded. Connection problems, provider
problems and every other task outcome are always spelled out.

### Detect key

Open the project scale menu with an audio clip selected to scan its source file.
With no loaded clip selected, choose **Detect key from…** and pick a file used
by an Arrangement or Launcher clip. **Use detected** applies the estimate to
the project scale. The scan runs locally on the source before pitch edits.
It does not analyse the master mix or change the pitch of the audio.

### Focus

**Focus in Pressure One** limits the next task to one part of the project. It is in the
right-click menus of a track (its header or strip), arrangement clips, a device's header, an
automation lane (its painted range when the click falls in one) and an empty spot of a lane
(the time selection there, else the track). **Focus on selection** in the prompt lists what is
selected. Either opens the prompt in the F10 panel, whose **Prompt** and **Review** tabs keep
the mix review one click away, or stays in Agents when that is open.

Press Enter on **Focus on selection** to move to the first item. Up and Down wrap
around the list. Home and End jump to the first and last items. Escape returns
to the button without changing the selection. Press Enter on an item to set the
focus and move to the request field.

The prompt shows the focus with what a task can change there and a **Remove focus** button.
Setting or removing a focus clears the approval. Each thread keeps its own.

| Focus | A task can change |
| --- | --- |
| Track | level, pan, mute, solo, name, devices, its clips on or off |
| Main | its devices |
| Built-in device | any of its parameters, on or off |
| Plug-in or other device | on or off |
| Clips | those clips on or off |
| Time range | clips wholly inside it, on its tracks, on or off |
| Automation lane | its points: add, move, delete. With a range, only points inside it |

The request carries the target's ids. A device is named by its place and its own id, so another
device in the same place is not mistaken for it. A focus whose target is gone or was replaced
cannot be sent. The worker (`pressure-runtime/src/agents/focus.rs`) refuses commands outside the
focus before they run and checks the device's id again before each edit. It reads every point of
a lane back after an edit. Point edits are only possible with a lane focus. The tracks and clips
of the project are still shared, to place the target. Playing and stopping stay possible.
Workers say `focus_options: 1`. With an older one a focused request is not sent.

Moving a point at a range's edge can bend the envelope up to the next point outside it. A device
inside a device group, a launcher slot and a note selection cannot be focused.

The live task composer offers presets and custom IDs with low, medium or high
reasoning effort. Workers advertise cli_task_options version 1 for Codex and
Claude Code and router_task_options version 1 for OpenRouter. Without the
matching capability, the composer sends no overrides. CLI default sends a
blank model ID. The status check reads Codex's local models_cache.json and the newest Claude
Code model catalog. Only listed, enabled CLI model IDs appear. These cached suggestions may lag
account changes. When unavailable, CLI default and Custom remain usable. Refresh connections
after updating the CLI catalog. No inference request is needed for model discovery. OpenRouter starts with qwen/qwen3.7-flash. Its custom IDs may
also include slashes and colons. Presets do not guarantee account access.
Switching providers resets both options. Changes revoke approval. Task history
shows the requested model and effort, not proof of provider fulfillment.
Mix and mastering reviews retain their own defaults.

### Playback responsiveness

The Main parameter list only constructs rows in or near the viewport.
Built-ins use the registered controls and live project values, and embedded
graphs retain the session’s parameter conversion. Refreshing the editor
does not build a full parameter command response for each built-in or
serialize the project track list for the Agents view. The mixer sampler
reads transport and levels directly from the engine monitors. Full-workspace
meters request a redraw every 33 ms during playback, even with an idle
pointer. The editor schedules no continuous frame loop for stopped meters.

Use [live timing over MCP](../../pressure-runtime/README.md#live-timing-over-attached-mcp)
to distinguish an expensive frame from an audio underrun, a late plug-in or
signal-path delay. A longer compensation path does not by itself imply a miss.

### Controls and narrow windows

The Suno view keeps the editor transport. Agents and Mastering share a compact transport. Play becomes Pause while
running. Pause uses transport.stop with return set to here, which also ends an
active take. Stop follows the editor's normal return behavior. Record uses the
Arrangement recorder and Undo uses the session history. The main stereo meter
has a separate bounded region and stacks below the icons in compact windows.

Panes reflow to two columns at 740 available points and three at 1110. The
page scrolls vertically. Search, refresh, file linking and adding prepared
audio have icon targets with names and hover hints. Add to arrangement uses
the same guarded stem import for prepared songs and selected files.

Press F6 outside a text field to focus the current workspace. Left and Right
cycle through Editor, Suno, Agents and Mastering. F7 opens the Suno view and goes back. Tab and Shift+Tab
move focus through the full workspace controls. Page Down and Page Up reveal
the lower rows. With multiple projects open, use the second row or Ctrl+Tab
to change projects without changing workspace. Changing projects cancels a
pending task and its approval. The Suno form of each tab waits there for it.

Right-click a project tab or press the Menu key on the active tab to open its
menu. Choose to close that tab, the other tabs, tabs to its left or
right, or all tabs. Opening the menu keeps the active project. Closing runs
from right to left and checks each project for unsaved changes. Cancel or a
failed save stops the remaining closes. Already closed projects stay closed.
Closing the final tab returns to the start panel.

The record control needs a running output and an armed track. During recording
the transport shows Recording and keeps Stop available. Disabled controls
explain their prerequisites on hover. Stem rows shorten long names in the
middle and keep the original name available to assistive technology.

For a repeatable headless Windows check run
`suhina-theme-render suhina-studio --studio-matrix --out studio-previews`.
The four synthetic scenes cover 480, 777 and 1440 logical points at 90%,
100%, 125% and 150%. They use simulated meter levels and local fixture data.
Each combination generates a composited image and a raw PNG. Physical window
and keyboard checks are separate.

### Client recovery

The native recovery client opens a fresh MCP connection through the installed
sibling CLI. It lists tabs, reads the active project and checks a supplied
target before issuing a new project command. No provider runs and no failed
command is replayed. A dead host-owned stdio handle is separate from this new
connection. The host must reload its own registration to replace that handle.

## Audition and import local takes

In the browser, open Takes and choose a file or drag across its waveform to hear
a specific section. The cue uses the browser preview voice and leaves arrangement
playback and selection alone. Peak envelopes load in the background for the first
128 available files of the active take. A missing or unreadable file has no
invented waveform. Source and codec are separate. A WAV container cannot prove
lossless ancestry.

Select the stems to keep, check the destination, then add them together. Each
goes on its own track with warp off. Drop the group at a beat or pass an optional start beat to the approved import command. The default start is zero. One Undo removes the group.
Full mixes are separate and imported individually. The optional `requireAll`
on `clip.addFiles` rejects skipped inputs for Studio. Omit it for stock behavior.

Approved attached MCP clients can operate the same picker. See the
[Studio command sequence](../../pressure-runtime/README.md#studio-command-sequence).

## Browse and organize local audio

In the native browser, open Collections. Choose **Load stems…** for one set of parts or
**Load tracks…** to keep songs separate. Select WAV or MP3 files in the system
picker. Review the filenames, edit the collection name and choose **Save to
library**. Studio copies verified audio into Music/Pressure/Local. The originals
stay where they are. Use a new name for each collection.

Search for a collection or filename. Expand a take and select up to 16 stems
or a single track. Loading files into the library leaves the project alone.
Press Shift+Left or Shift+Right to seek in a sample preview.

## Splice in the browser

**Splice** is a place in the Browser's sidebar, under Studio. The first time, **Add samples to
Browser** lists the downloaded samples as an ordinary folder; from then on the place opens on
them, with search, preview, waveforms and drag. **Choose folder…** uses another folder and is
kept in the settings (`splice_folder`). On Windows, macOS and Linux it looks for the folder in
the desktop app's preferences, the usual places and other drives, and an empty one does not
hide one with samples. A folder without samples says so, and one that cannot be read is not
offered to browse. The buttons over the samples open detected Splice apps, browse Create
exports, scan for INSTRUMENT and Bridge, and add a scanned plug-in on a new track. **What to
install** lists each part, whether it was found, and its official page, as the setup guide does.
In the guide, **Open Splice in Browser** stays below the scrolling checklist so it remains in view
and keeps keyboard focus when the scan results arrive.
Splice handles catalogue search, licensing and downloads.
See [Splice setup](../../pressure-runtime/splice.md).
## Suno in the browser

Takes, Collections, Suno and Lyria are places in the normal browser. Suno
uses a separate search scope. Search text in a local folder stays local.
Browse songs, liked items, workspaces, playlists and albums. Only ready local
files can be dragged. Use the song menu to prepare an unlocked
WAV or MP3, inspect known stem splits, or set up a new Create request.

The list loads 50 songs at a time. While Suno has more, **Load more** stays under the list and
the footer says how many are loaded, then that all are. Down on the last row loads more too. Songs, selection and scroll stay when a
page arrives. Search looks through the whole library in My songs and workspaces. In Liked,
playlists and albums it filters each page, so a page can be empty with more to load.

A song is a card in the Detail, Wave and Image views, with or without local audio.
Only workspaces, playlists and albums have the folder icon. A song with no local file
shows a note for its picture and says why there is no waveform: it is on Suno only, still
being prepared, or unavailable. No waveform or artwork is made up or fetched for it.
Songs with the same title show the start of their IDs. The date, length and style show
when the library reports them.

**Play** on a remote song, on its row, under the list, in its menu or in its details, asks
the worker (`suno_play`) for its audio. A local copy plays at once. Otherwise the worker
fetches an MP3 the account has already unlocked, decodes all of it, keeps it in the local
Suno cache and the browser's preview voice plays it. The row then is that local file. It
never confirms a download credit. **Add to arrangement · MP3** and **Add to arrangement · WAV**
(**Add MP3** and **Add WAV** under the list) put a song or an existing stem on a new track in that
file type. A local copy of the type is used at once. Otherwise the worker asks for it the same
free way, also when the other type is already here, and keeps both in the song's cache folder.
A type Suno does not offer shows **No WAV** or **No MP3** and adds nothing: the other type is
never used in its place. Only a song Suno itself says needs a credit shows **Needs credit**. It
offers **Use local file…** first, then **Unlock**, which has its own confirmation. Other
refusals say what they are: **No access**, **Sign in**, **Not connected**, **Limit reached** or
**Unavailable**. **Play on Suno** opens the song's own page. Selecting a song fetches nothing, with Auto on or off.
Selecting another song, or **Stop loading**, keeps audio that arrives late silent. One
request runs at a time, and only the last song asked for follows it.

A click selects a song. A double-click on a remote song, Enter in the list, or
**Song details** under the list or in the menu opens its details over the list: status,
ID, every stem split known on this computer, and the actions of the menu. Escape closes
them. A double-click on a song with local audio adds it to the project, as a sample does.

The first known split is offered in the menu, all of them in the details. A specific split can be addressed
by its song and group IDs over MCP. Unavailable split IDs cannot be inferred
from a title. The clip menu can reference audio still in its original Suno
cache by ID. No clip audio is uploaded.

The **Suno** view has the whole room of the timeline, the mixer and the detail area. Open it
with its switch, **View → Suno** or F7. The transport and the Browser stay, and Ctrl+B hides the
Browser. Nothing in the editor is changed by it: F7, **Editor**, the Launcher and Arrangement
buttons or the mixer button go back to the same panels, scroll and zoom. Every way to a draft
(**Use in Create**, a clip's Suno entries, F10's Create) opens this view. There is no second
form under the timeline. Over MCP the view keeps its name `generation`.

The provider, the plan as Suno last reported it, the cost as far as it is known and the button
that leads to the review (**Create song**, **Review upload** and so on) stay in view while the
form scrolls. That button sends nothing. Save draft keeps local inputs and Save preset stores
reusable settings. In the single-column layout, **Cancel job** stays above the scrolling review
until submission. Cancelling there returns to the top of the form.

| Room for the view | Layout |
| --- | --- |
| from 1562 points | the form, its helpers (**Draft from one brief**, **New stem brief**) and the results side by side |
| from 1256 points | the form, then results and helpers beside it |
| less | one page that scrolls down: a draft that waits for a decision, the form, the helpers, the results |

Paid operations use a separate validation, review, confirmation and single submission.
See [Create requests](../../pressure-runtime/README.md#native-browser-and-create-requests).

### The Create page

**Songs**, **Speech**, **Sounds** and **Visuals** are pages. Songs has **Simple** (one
description) and **Advanced** (lyrics and styles), which a request names `simple` and `custom`.
The cards fold, and stand in up to three columns where each has 310 points.

| Part | What it does |
| --- | --- |
| Model | the account's `allowed_models`, and its custom models. Before a check there is only the default |
| Upload audio… | choose a local file for the review |
| Audio | Cover, Extend, Mashup, Join full song, Split stems, Upload a file |
| Voice | a voice listed by the account |
| Inspo | reference songs, with a Simple description only, or a file to upload for it |
| Lyrics | section names, a count, and a warning for a bracket left open |
| Styles | suggested terms, and what Suno says about a finished song |
| More options | excluded styles, the sliders, vocal gender, duration and its rules, Max mode, then IDs to paste |
| Title and workspace | the title, with Advanced only, and where Suno saves the result |

Nothing outside the form enters a request. A control the last account check did not list is
disabled with the reason. The plan's name decides nothing. An account that was not checked
blocks nothing here, and the worker still checks.

#### What can be dropped on the Suno view

| From | What happens |
| --- | --- |
| Explorer, Finder or a Linux file manager | the file is attached for an upload review |
| the Browser: samples, library, takes, pinned, recent | the same, for WAV and MP3 |
| the Browser: Suno songs and their stems, on this computer or not | the song is referred to by its ID. Nothing is uploaded |
| an audio clip of the arrangement | the clip is rendered to a WAV in **Clip uploads** beside the project (or the temporary folder), with its warping, loop, gain and fades and without its track's devices, and attached |

Hold a dragged clip, row or file over the Suno switch for half a second to open the view. A
clip's menu has **Use clip in Suno…** for the same. A clip may last 10 minutes. Launcher clips,
MIDI clips and whole tracks are not taken.

While something is dragged, the view shows three targets with what each does, or why it does not.

- **Audio:** a file to upload, or a song to rework. A song becomes a Cover unless the form
  already reworks one.
- **Inspo:** up to ten songs, which takes the form to Simple and keeps what Advanced holds. A
  file is uploaded first and becomes a reference once Suno reports its ID.
- **Voice:** nothing. Suno's tools take only voices saved in the account. **Put it in Audio**
  offers the other way.
- **Anywhere else:** a file goes to Audio, a song to Inspo, or to Audio while the form reworks a song.

One file at a time, WAV or MP3, up to 400 MB, on a local drive. Another type, a folder, a link, a
missing, empty or too large file, or several files change nothing, and the view says why.
**Undo drop** brings the form back while nothing else changed. A drop, a paste or a chosen file
starts no worker, uploads nothing and spends nothing, and ends an approval made before it.

#### Drafts

Each project tab has its own form. It stays through other views and tabs. For a saved project
the words and choices are also kept in `suno-drafts.json` in the settings folder and are there
after a restart. The path of a file to upload, an approval and a price are never kept. A request
that was on its way when its tab was left comes back as **Outcome unknown** and is never sent again.

**Visuals.** Image and Video keep separate prompts. **Browse models** asks Suno for the
selected media type. The picker shows labels, and the request uses the model ID.
Changing models resets model-specific options. Use existing Suno IDs for a start and
optional end frame, reference images, or a video to continue. Choose only one of those
sources. A model can require a song, allow it or omit it. Timing and lip sync need a song.
The resolution limits the clip lengths. Standard speed appears only for a listed discount.
There is no upload or take-count control here.

Review a draft, then request its quote. This sends the prompt and options to Suno.
Both media types need a price in `video_credits` and a new review token before cost
acceptance, confirmation and submission. Editing the draft invalidates the review.

**Sliders.** Weirdness, Style Influence and Audio Influence are fractions from 0 to 1, shown as
percent. Variety is a whole step from 0 to 4. Each starts at Auto, which leaves it out of the
request, and zero is a value of its own. Audio Influence needs a song that is
reworked or, for a new song, a voice: Suno does not take it for a reference song alone. The steps of
Variety are Off, Normal, High, Extra and Max.
Left and Right move a slider by one, with Shift by ten, Home and End go to its ends, and Delete,
a double-click or **Auto** gives it back to Suno. The value beside it can be typed.

**Project details.** Tempo and scale are offered as chips, **Match project** fills a sound's
tempo and key, and a selection of 15 to 360 seconds offers its length. A selected clip's scale
comes before the project's. All of it is read from the project file. No audio is analyzed, and a
detail joins a request only when it is clicked.

**What a mode takes.** Advanced sends no description, references or MIDI. Simple sends no lyrics,
style, title, excluded styles or Max mode. What the other mode was given stays in the form. Text
longer than Suno takes is counted and blocks the review. Each card has a button that empties it.

**Speech** speaks a script in a tone, or writes the words from a prompt with Simple. Its tool takes
no model, sliders or Max mode. **Sounds** takes a type, a tempo and a key.

**Explanations.** An "i" after an option says what it does, what it costs and which plan it needs,
under the pointer, with the keys on it and to a screen reader. The words follow Suno's tool
declarations. An option that cannot be set is listed as Unavailable with the reason: the mode, the
model, a missing song or voice, or the plan. Personalize, Variety for speech and style guides exist
on suno.com only. Max mode is off until it is turned on and costs a multiple of the normal credits.
The plan check does not report whether the plan has it, so Suno may still refuse.

**Drafts.** The lyrics, style and description cards can ask Codex, Claude Code or OpenRouter for a draft. The worker says
which it has. **Find Codex and Claude** asks it, without contacting a provider. OpenRouter also
takes a model ID, a fine-tuned one included. The brief on screen is all that is sent. It is
filled from the title, styles and words of the same mode and follows them until it is edited. A draft
replaces the field only with its Replace button.

**Learn from a Suno song** reads a finished song in the account: its analysis, the words it
sings, or an answer to one question. It never hears the project and makes no lyrics or stems.

**Sounds** makes two short sounds or loops from text and needs Suno Pro or Premier. **Split
stems** is a paid split of a finished song. **Find existing stems** opens the browser for a
split that was made before. **New stem brief** prepares a part for the selected time or clips. The preview uses the tempo
and meter at the start, the selected key where known and the selection length through tempo changes.
Review any track names before copying text to Suno Studio. No audio or project is uploaded. A Studio
subscription alone does not expose single-part generation through the connected tools.

**Use in Suno Sounds** stages a short loop when the account offers sounds-create. **Use in Lyria**
stages a text prompt for one isolated part. Neither model hears the session. Review the editable
draft and its cost separately. For a returned file, use **Brief start** in the import controls to
restore the original position even after changing the selection. Check timing by ear before import.
Changing projects clears the remembered beat.

## Mastering measurements and matched playback

Use **Measure WAV** to analyze a mono or stereo render or **Compare A/B** to
select two renders of the same mix at the same sample rate. Measurement
runs off the UI and audio threads. Each load creates fresh EBU R128 meters.
Integrated loudness needs at least 400 ms. Short-term loudness and loudness
range need three seconds. Unavailable values appear as a dash. The meter
duplicates mono into both channels. The single-file view reports the last
three seconds. A comparison shows the trailing three seconds at the cursor
in 100 ms steps. Seeking changes the window while whole-file measurements stay
fixed. Clear unloads the result. Rerender after edits to hear new settings.

Multiple stereo correlation windows estimate a constant offset up to one
second in either direction. A positive B delay means B starts later. The
monitor skips the later render's leading delay and uses the common length.
Match attenuates both to the quieter integrated level or −14 LUFS, whichever
is lower, allowing at least 1 dB of measured true-peak headroom. Manual trim
is relative to this setting and can deliberately undo the match. A common
pad keeps the estimated monitor peaks below −0.1 dBTP. The files are unchanged.

One playback cursor feeds both renders, with a 10 ms crossfade when switching.
Blind randomizes the assignment and hides filenames, levels and trims until
Reveal. Playback uses the system default stereo output independently of the
project driver and Main volume. Stop arrangement playback and recording first.
Leaving Mastering or starting transport stops the comparison. The live chain
reports the adopted graph's delay before Main and on Main in frames. Hardware
buffers and undeclared plug-in delay are outside that figure.

## Review a mastering proposal

In Mastering, stop transport and choose **Measure project**. The assistant
renders the active arrangement at 48 kHz on a worker. It reports loudness,
true-peak headroom, range, stereo correlation and the side-to-mid energy ratio.
A dash means the measurement is unavailable. The short-term reading describes
the end of the file. These are measurements of the current arrangement,
independent of any reference WAVs loaded in the comparison panel.

Describe a goal and ask Codex or Claude Code for a proposal. The signed-in
CLI receives the goal and a frozen measurement and control inventory through
a read-only tool. The model cannot audition audio, edit the project or accept
its own recommendation. Alternatively, stage a native starting chain or
choose a supported continuous parameter on an installed, running Main effect.
To try a different hosted processor, first add it explicitly on a project
copy. Review existing limiters before adding any new processor.

Check the proposed device order and parameter changes, then **Prepare A/B**.
Two temporary WAVs are rendered without changing the arrangement. The
comparison uses A for current and B for proposed until Blind randomizes them.
Switch at matched loudness and check more than one section. Unavailable
plug-ins or render warnings block comparison. Automatic alignment requires
shared audio with a reasonably constant offset. The monitor's gain correction
and trims never become mix edits.

**Discard** drops the preview. **Apply to Main** makes one undoable edit.
An intervening edit, a tab change or a change in the hosted processor state
can invalidate the review. Measure again before asking for new settings.
Saving and exporting remain separate decisions. A suggested setting is not
a guarantee that the rendered master will meet a target.

## Playback diagnostics and audio consent

Studio agents may propose a sample rate and engine buffer on the current
device. The editor owner must accept in the local window. A chat instruction,
a review ID or project access alone cannot authorize the change. Read status
after an interruption. A changed target or output invalidates the request.
The original restrictions on application settings still apply.

An isolated playback trace may observe changes to one hosted Main processor
during normal periodic state reads. Compare writable parameter IDs and values
at the measurement boundaries, report read-only movement separately and keep
the opaque state dirty indicator. Equal endpoint readings do not prove
identical internal state. Project edits, user interaction, changed devices
and failed reads invalidate a trace. Only the disposable runner may save the
result to a new temporary location. Never overwrite the input.

### Profiles and latency readings

Mastering can open Audio profiles and start a ten-second latency reading.
The reading samples the current output without changing the transport,
opening an input or resetting counters. Keep the same route, project and
transport mode. Report the driver timestamp estimate separately from the
input estimate, engine block and callback period. No physical loopback
measurement is implied. An unavailable input estimate stays unknown.

A review can request a named profile or a particular device on the existing
host. Use local approval for every apply, including saved profiles. A device
switch must not implicitly start capture. A saved profile must never be a
fallback authorization for a different route.

## First run

The setup guide (`workspaces/guide.rs`) has three steps, each with one main action, and can be left
and opened again from **Setup guide** at any point. Closing it stops nothing that is under way.

1. **Music.** **Hear and edit the demo** makes Night Signal and opens it in Arrangement. A row over
   the project then leads through three presses: play, mute the melody (`track.setMute`), undo. Any
   edit of the person's own finishes the second step too. **Start my own song** uses the empty
   project on screen or a new one, and offers a generated drum loop (CC0, 8 bars at 132 BPM). With no
   sound output the row leads to Settings › Audio first.
2. **Stem splitting.** The HTDemucs download is ticked, with its size and its author's terms beside
   it. Only the button that accepts the terms starts it. It runs in the background with its progress,
   **Cancel download** and, after a failure, a way to try again, in the guide and in a row over the
   project while the guide is closed. Playback and editing go on.
   **Split the demo** makes four bars of Night Signal with a synthesized sung line (CC0), so that all
   four stems are heard, as one stereo clip in a new project and splits it there. The stems are added
   as one undo step once that project is stopped, never while it plays. Closing that project stops the
   model. What is installed is read again whenever the step is entered or the models' window changes it.
3. **Connections.** One row each for Codex, Claude Code, OpenRouter, Suno and Splice: its state and
   the one button that state needs. Opening the page asks the sibling worker once, with
   `setup check --json`, or `status` on a worker without it. Commands for a terminal are under
   **More ways to connect…** only.

A step the engine marks `optional` is an extra: when it cannot be read it says **Not checked yet**,
never that something is wrong.

The Agents page has the same switch as Settings in place (**Allow agents to edit projects**), and the
Suno list a **Connect Suno** button while nothing can be listed.

Both demos are made in Pressure Demos under the settings folder. Their first **Save** asks for a name and
a place. A song with clips only on the timeline opens in Arrangement.

The OpenRouter page advises a separate key with a small monthly limit and an expiry, sends it to the
worker's standard input, and drops it from the field at once. Afterwards it shows the limit and expiry
from `key status --json`, warns when either is missing or the limit is used up, and removes the key after a second question. OpenRouter checks a key before it is stored, so saving one needs a connection. A
management, revoked or spent key is refused, each with its own words.
A worker without the setup engine is never asked for `key status` or `key remove`: it would read both
as a request for a hidden prompt.

## Night Signal · offline listening guide

Choose **Help → Open Night Signal demo** with transport and previews
stopped. The editor creates a fresh folder in Pressure Demos under the local
settings directory. It opens a separate project after verifying six stereo
stems at 48 kHz, 16 bars at 132 BPM. The source project stays in its tab.
Never retry an interrupted open without checking the tab list first.

The original score is generated on a worker from Rust code. The fixed
proposal cuts 2 dB at 200 Hz and adds 3 dB at 5 kHz. No model, account,
hosted plug-in or remote service participates. Review the matched renders,
switch between A and B, try Blind test, then reveal before applying.
The monitor trims never enter Main. Apply creates one undoable edit.
Undo EQ requires the same session, revision and most recent edit. Undo
can leave an unsaved indicator. The initial file stays unchanged unless
you explicitly save. Keep the WAVs beside the project when moving it.

This guided view belongs to the newly opened demo tab. A regular project
opened from its saved file remains an editable stock session. The audio
and score carry CC0-1.0, with provenance and license in the demo folder.
