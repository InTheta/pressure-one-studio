---
description: Pressure One Cloud Studio (mobile.pressureone.app) guide covering the integrated timeline, Main waveform, Pattern MIDI editor, Returns, Pressure Agent, Suno access, and live versus pending status
read_when: Cloud Studio, mobile.pressureone.app, cloud timeline, Main waveform, cloud MIDI, pattern editor, cloud returns, Pressure Agent, cloud Suno
type: howto
status: current
last_verified: 2026-12-29
covers:
  - pressure-runtime/src/account/cloud.rs
---

# Cloud Studio (`mobile.pressureone.app`)

Cloud Studio is Pressure One's browser-based audio workspace for phones, tablets, and wide screens. It is a **live beta**: email-code sign-in, the integrated timeline, **Main** mix waveform, **Pattern** editor, mixer **Returns**, floating **Pressure Agent**, and local 48 kHz WAV export are live. Google sign-in is limited to designated testers, physical phone and tablet checks are pending, and **Cloud Mastering** / **Cloud WAV** native rendering (`PRESSURE_NATIVE_RENDER=1`) are available to eligible accounts.

The desktop editor can work offline. Cloud Studio uses the native Rust engine for saved master previews and Cloud WAV exports, including **AirLift FX**. Live browser playback includes returns and skips Main inserts. External VST3, CLAP and VST2 plug-ins run on desktop.

*The phone and 4K studio views show five tracks from Sunshine Motel – Velvet Club in a local test account. The other tool previews use sample data.*

[View the native desktop arrangement and mixer at 4K](../../assets/pressure-one/native-desktop-4k.png)

## First mix on a phone

Tap **+ New**, then **+ Add stems** for a file or **New pattern** to sketch notes. Open **Create → Write** to choose a song, speech, sound, Lyria or video draft. Switch to **Agent** to describe what you want. A draft does not spend Suno credits. Model calls and generation can have separate costs.

On **Stems**, tap any waveform to move the playhead for all tracks. Use **Mute** and **Solo** to compare parts. Rotate to landscape for the mixer and arrangement. Tap the project name for **Quick start**, **Connections** and mastering. Choose **Save**, then **Projects** to reopen the mix.

<img src="../../assets/pressure-one/phone-stems.png" width="260" alt="Phone Stems view with synced waveforms, mute and solo, transport and bottom navigation">

## Sign in from the desktop

In desktop Beta 4, open **Cloud projects**. Choose **Continue with Google** (test accounts), **Use password**, **Create account** or **Forgot password?** to open Cloud Studio in your default browser. Check the email and compare the eight characters in the browser with the desktop window before approving. Only approve a request you started. Return to the app and your projects load automatically. Start again if five minutes pass.

For an email code, enter your address in the desktop app and choose **Email me a code**. Enter the eight digits from your inbox. This also works in Beta 3. Choose **Continue offline** to work locally without an account.

## Continue a project on another device

- **Take a mix to desktop.** Save it in Cloud Studio. In desktop beta 4, sign in to the same account and choose **Web mixes → Refresh web mixes → Bring mix into Arrange**. Check the import notes, then choose **Open mix in new tab**. Supported master effects, sends, returns and sidechains follow the tracks.
- **Edit the notes.** A Cloud pattern opens as its original audio plus a muted MIDI track with matching cuts. Add a desktop instrument, mute the audio and unmute the MIDI. The original patch and slice mapping remain in Cloud Studio.
- **Send tracks to Cloud Studio.** Export up to eight MP3 stems from the same start point. The files must fit within 10 MiB and six minutes combined. In **Web mixes**, select **Choose MP3 files…** or paste one path per line. Enter a title, choose **Review MP3…**, check the account and files, then choose **Upload as new web mix**. A single MP3 gives you a stereo reference. This creates a separate mix, so your original stays intact.
- **Preserve the native session.** Use **File → Save to Cloud…** in a compatible desktop build for the saved desktop project, MIDI, device settings and linked WAV, MP3 or FLAC files inside its folder. Standard accounts allow eight copies of up to 192 MiB each, within 1 GiB total. Expanded accounts allow 100 copies of up to 256 MiB each, within 10 GiB total. Uploads in progress count towards the limits. Larger transfers use 16 MiB chunks and the receiving desktop verifies the complete archive against the saved checksum. Restore it on a desktop with the required plug-ins installed. In Cloud Studio, open **Cloud projects → Desktop copies · Read-only preview** and choose **Preview** to check the arrangement and download the original archive. This is a read-only arrangement preview. To edit in the browser, upload a separate web mix. Saving desktop edits locally leaves the archived version unchanged. Native devices, automation and third-party plug-ins play in the desktop editor.

To transfer without signing the desktop into Cloud Studio, run `pressure-runtime copy-pack "Song.p1proj" "Song.p1copy"` locally. Upload that archive in the browser. Keep the printed SHA-256. On the receiving machine run `pressure-runtime copy-restore "Song.p1copy" SHA256` with that value. This checks the archive and writes a new folder under Music/Pressure/Cloud copies. Only open projects from a trusted source.

## Third-party plug-ins

Third-party plug-ins, such as VST3, run in the desktop app only. Install and license each one on every computer where you open the project. Pressure One does not copy them for you.

- **Built-in effects** travel with the project and need no install.
- **In the cloud**, you hear third-party plug-ins through the mix saved with your song. **Needs Beta 5.** That mix is finished audio: you can play it, but not change the plug-ins in it.
- **Planned, not in Beta 5:** bouncing single tracks for the cloud, and editing a desktop session in the browser.

## Integrated timeline and Main waveform

![Cloud Studio at 4K with five tracks from Sunshine Motel and the mixer](../../assets/pressure-one/cloud-desktop-4k.png)

- **Bar/beat ruler and drag zoom:** The ruler follows the project BPM (`4/4` bar and beat markers). Tap to seek, drag vertically on the ruler to zoom at the pointer, or use `+`/`−` and the pan arrows.
- **Main mix waveform:** Sums audible clips before sends and mastering, reflecting track gain, mute, solo, and phase cancellation.
- **Mix limits:** Up to 8 tracks (16/24-bit PCM WAV, declared-duration FLAC, or MPEG-1 Layer III MP3 at 44.1 or 48 kHz), within 10 MiB and six minutes combined.

## Pattern editor, MIDI import, and audio slicing

![Cloud Studio Pattern editor with piano roll, MIDI import and Keys synth](../../assets/pressure-one/cloud-midi.png)

- **Piano roll and MIDI import:** Open **Pattern** to edit notes on a grid, import `.mid`/`.midi` files (or drop one into the workspace), choose built-in sounds, or slice an existing audio clip (**Fit tempo**, **Lay out slices**).
- **Editable WAV tracks:** Rendering a pattern writes a stereo WAV track that retains the editable pattern inside the file while staying ordinary audio for playback and export.

## Mixer Returns

![Cloud Studio Mixer with shared Reverb and Delay returns and per-track sends](../../assets/pressure-one/cloud-returns.png)

- **Shared Reverb and Delay:** Add up to four shared **Returns** in the mixer and raise per-track sends. Sends follow track level, mute, and solo, and return settings save with the cloud mix.

## Bring in a licensed Splice sample

**Cloud Studio.** If you already have the file, choose **Choose files** on an empty timeline or **+ Audio track** (**+ Add stems** on smaller screens). You can also drop the file onto the timeline. No Splice connection is needed.

To check account access, open the mix name → **Connections → Connect Splice**. Select **Continue to Splice** and approve in the new tab within five minutes. Return to the studio and look for the number of verified MCP tools. Reopen **Connections** to refresh the status. This only checks which tools Splice offers for this session. It does not search the catalog, sync files or spend credits. Use **Disconnect Splice** to end the connection.

**Desktop.** Open **Setup guide → Connections**. The Suno row has the one button you need. Checking reads account and credit information without generating music. If already connected, open **Browser → Suno**.

If setup is needed, follow the steps shown. Install the Codex CLI if prompted. Choose **Copy Suno command** and paste it into a terminal once to preserve both hyphens in `--url`. Choose **Sign in to Suno**, finish in the browser and return to **Check Suno plan**. Desktop Suno uses Codex even when another writer drafts the text.

To skip the terminal, use **Connect Suno** in Cloud Studio. That connection works only in the browser. You can still edit, save and export offline on desktop without signing in.

**Optional tempo-synced previews.** [Splice Bridge](https://support.splice.com/en/articles/8652855-what-is-splice-bridge) requires Sounds+, Creator or Creator+ and a VST3 or AU host. Use Windows 10+ or macOS 13+ for setup. The Bridge page lists macOS 10.15+, but the [required desktop app](https://support.splice.com/en/articles/8652653-which-operating-systems-are-compatible-with-the-splice-desktop-app) requires macOS 13+ and does not support Linux.

Follow [Splice’s installation steps](https://support.splice.com/en/articles/8652856-how-do-i-install-splice-bridge) in the Splice desktop app under **Apps & Plugins**. In Pressure One, scan for the VST3 and try it on a MIDI track. Keep Splice open, choose the project key there and preview a loop during playback. Pressure One is outside Splice’s officially tested DAW list. Plug-in detection alone does not verify playback or sync.

## Connect Suno

![Cloud Studio Suno library browser and floating Pressure Agent prompt](../../assets/pressure-one/cloud-suno.png)

**Cloud Studio.** Open **Suno** in the library. Leave both options unchecked, choose **Connect Suno** and approve in the browser. Your latest songs should appear. Read-only access lasts up to an hour. **Use in Create** fills a draft without adding audio. To change permissions, choose **Disconnect Suno** and reconnect with only the option you need.

- **Add songs to Arrange** allows downloads of eligible songs and stems. Choose MP3 or WAV, then **Add to Arrange**. A locked song stays locked. **Download file** saves a separate copy if the file exceeds the mix limits.
- **Generate and split stems** allows paid requests. Review the song, action and credit cost before confirming a new split or generation. If the result is uncertain, check Suno activity before trying again.

**Desktop.** Open **Setup guide → Connections**. When the Suno row says **Not set up**, choose **Show steps**: install Codex, use **Copy Suno command**, run the copied command in a terminal, then choose **Sign in to Suno** and finish in the browser. Checking reads account and credit information. Desktop Suno uses Codex even when another writer drafts the text. Cloud sign-in is separate.

In the desktop browser, open **Suno → My songs** and choose **Refresh**. Use **Local audio** for files already on the computer. If a song requires an unlock, stop before approving a charge.

## Choose how an agent works

**Try a local edit first.** With a track loaded, open the floating **Pressure Agent**, type `track 1 80%` and choose **Preview locally**. Check the proposed level, then choose **Apply edit**. Use **Undo edit** to restore it. This path makes no model request.

### Ask a model from Cloud Studio

Open **Create** and choose one route. Review the brief and attached text before sending. Model usage can count against your plan or incur charges.

- **OpenRouter.** Choose **Connect OpenRouter** and return to the original tab, or enter a key for one request. Choose a model and review its rates. Set spending limits with OpenRouter. The connected key stays in this tab until disconnect or sign-out.
- **Desktop subscription.** Expand **Use a desktop subscription instead**, select **Codex** or **Claude Code**, then **Pair desktop → Copy private code**. On your computer, open **Setup guide → Connections**, check that the agent is **Ready**, then open **More ways to connect… → Pair with Cloud Studio** and paste the code. Choose **Pair desktop** there and leave the guide open. Back in the browser, choose **Check pairing**. If the code expired, request a new one.

For an edit, select **What to edit** and choose **Ask for a preview**. On the paired route, inspect each request on the computer and choose **Run once** or **Decline**. Review the returned proposal before applying it. **Disconnect desktop** ends pairing.

### Give an external client access to a saved cloud mix

Where enabled, save the mix and open **Create → Control a project from Claude or Codex → Copy server URL**. Add it as a remote MCP server in the client. Follow the authorization link, check the client and select one saved project. Leave editing unchecked for read-only access and choose **Allow access**. Ask the client to inspect the track list first. An edit grant lets the client change the saved mix directly. Use **Manage access → Disconnect** to revoke it.

### Work in the desktop editor

- **Agents → In-app.** Turn on **AI agents edit projects** under **Options → Settings → Agents and updates**. It is off by default. Check that the agent is **Ready** under **Setup guide → Connections**. Select the project and provider, describe the task and review the mix data you will share. Select **Allow this task** and **Run with** the chosen provider. Each task needs fresh approval.
- **Agents → T3 Code.** Enter an idle thread’s ID and choose **Check T3 thread**. Verify the provider and model, review the prompt, select **Approve this external prompt** and choose **Send to T3 Code**. This text handoff needs no live editor access. The thread retains its own tool permissions.
- **Agents → External MCP.** Enable **AI agents edit projects** in Settings. Choose **Copy MCP config**, add the configuration to a compatible client and start the connection. Approve the expected client in the editor. Have it run `project.list` and `project.info` to confirm the intended tab before editing. Copying the configuration alone grants no access.

## Live vs pending

| Capability | Status | Notes |
| --- | --- | --- |
| Email-code sign-in, timeline, Main waveform, Pattern/MIDI, Returns, local 48 kHz WAV export | **Live beta** | Checked in Chromium with synthetic fixtures |
| Floating Pressure Agent (`Preview locally`), OpenRouter, desktop Codex/Claude Code pairing | **Live beta** | Local previews are free; OpenRouter/desktop CLI use your own credentials |
| Suno library browse, `Use in Create`, opt-in `Add to Arrange` / `Get stems` | **Live beta** | Requires explicit per-session opt-in; credit spending requires confirmation |
| Google sign-in | **Restricted** | Limited to designated testers |
| Physical iOS and Android phone/tablet QA | **Pending** | Desktop Chromium mobile emulation verified |
| Cloud Mastering (`FX` on Main, up to 12 native effects) & Cloud WAV native render | **Restricted beta** | Save the mix to preview Main effects, including AirLift FX. Local playback and local WAV include returns and omit Main effects. |
