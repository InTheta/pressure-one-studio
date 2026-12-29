# Pressure One Mobile

This is a cloud-only audio editor for mobile browsers. The [mobile beta](https://mobile.pressureone.app/) is live. Email activation and sign-out have been checked in Chromium with a phone viewport. Google sign-in is limited to designated testers. Physical phone and tablet checks are pending. The native desktop workflow remains independent and offline-capable. Web mixes and native project backups have different formats. A web mix can store editable MIDI patterns inside rendered WAV tracks and a chain of native cloud effects. It cannot run desktop VSTs or load a complete native session.

## First session on a phone

Choose **+ New**. Use **+ Add stems** for audio or MIDI, or **New pattern** to start with notes. In **Create → Write**, choose Song, Speech, Sound, Lyria or Video. Each category keeps a separate draft while the editor is open. For a Suno song, write lyrics and style, or leave lyrics blank for an instrumental. Open **More options** for exclusions and sliders. Review the model and price in Suno before generation. Download a draft to keep it independently of the mix.

Choose **Agent** to fill a draft or propose an edit. For a free first test, add two tracks, type *mute 2*, choose **Preview locally**, then apply or undo. A model request uses the selected provider. Review attached context first. See the [connection guide](../docs/guide/cloud-studio.md).

To continue on desktop, sign in with the same email, refresh **Web mixes** and open the saved mix in a new tab. To listen on a phone after editing on desktop, export a stereo MP3 or up to eight aligned MP3 stems, then choose **Upload as new web mix** and open it from **Projects**. Current desktop source builds offer **Choose MP3 files…** so you can select those files without pasting paths. Keep the native project for editable devices and automation.

## Workspace

From 720 × 541 CSS pixels, including tablets in either orientation, the studio fills the viewport. It follows the desktop editor: project tabs, a centered transport, the library on the left, track headers on the right and channel strips with Main below. Bars and track controls each use one shared height, 26 and 20 pixels with a mouse, 36 and 32 with touch. The ruler and grid use seconds and work before any audio is added. Drop WAV, FLAC or MP3 files on the page, choose **Choose files** on an empty timeline, or use **+ Audio track** under the last clip. The timeline leaves a quarter of the mix length free after the last clip.

- Saved mixes are tabs. Choose one to open it, or **+ New** for an empty mix. The control bar holds the library toggle, transport and **Mixer**, **Create**, **Pattern** and **Suno** controls. Open the mix menu from the mix name to rename, copy or delete a mix, and to manage your account.
- Pan and zoom from the corner above the track headers. The status bar shows messages and the space used.
- A lit track number means the track is on. Press it to mute. The header bar and the channel fader set the same level, shown in dB. Double-click either for 0 dB. Press a header or strip to select its track.
- **Main** meters the summed output. Its readout keeps the highest peak since playback started and turns red above 0 dB. It is not a level control.
- With the timeline focused, Up and Down choose a track and Delete removes the selected clip.
- The compact **Pressure Agent** prompt floats over the timeline. Press Enter to preview a local edit such as “mute 2”, then apply it. It makes no network model request and shows no model setup. Choose **Drafts & models** or **Create** to dock the full panel for model requests, drafts and the step sampler. Collapse the panel to return to the prompt. It starts as a pill on screens under 860 pixels high. The mixer starts closed under 640.
- From 1024 pixels the library and agent sit beside the timeline. Below that they slide over it.

Press **Ctrl K** or **Command K** to search. On phones open **Library**. Choose a project to open it, a track to focus its level, or a clip to select it and move the playhead. On an upright phone, tap **Projects** to open a saved mix or **+ New** to start from audio, MIDI, a pattern or an agent draft. Tap a waveform to seek across the mix. **Mute** and **Solo** let you compare parts while the transport stays in reach. Tap the mix name for settings and **Save** to keep your changes in the cloud. Rotate to landscape and switch between **Mixer** and **Arrange**. The Suno filter searches loaded titles. Choose **Search more Suno songs** to check older pages until another title matches or you reach the end. Each click checks up to 20 pages. The result count shows how many songs were searched. Searches stay in this tab and clear at sign-out.

Clips use the desktop track color. Waveforms are tinted by their low, middle and high frequencies. Meters show recent post-gain sample peaks during playback. They do not affect WAV export.

## Step sampler

Import a sample or open a mix, then open **Create** and **Step sampler**. Pick a clip, enter a whole tempo from 40 to 240 BPM and tap the sixteenth notes to trigger. The sampler reads the dry clip from its trimmed start. Each hit stops at the next hit, the end of the clip or the end of the bar, with a short fade at the cut.

For an agent preview, type `pattern 120 1 7 10` in Brief and choose **Preview locally**. The first number is BPM and the rest are step numbers from 1 to 16. You can also select **Sampler steps** for a model-assisted preview. Review and apply to set the pads. Undo is available until the source or steps change.

Choose **Add pattern track** to render one bar of 4/4 into a new stereo WAV at the source rate. The original stays in the mix. Solo the new track to hear it alone, duplicate the clip to extend it, and save to keep the audio. The track counts toward the normal mix limits. The pad settings are temporary. No samples go to a model.

## Connections and edits

In **Suno**, choose **Connect Suno** and approve access in the sign-in tab. Access is read-only unless you tick an option first: **add songs to Arrange** or **generate and split stems**. While sign-in is open, use **Reopen Suno sign-in**, **Check connection** or **Cancel**. The studio returns to your library with the newest finished songs first. Choose **Load more songs** for older takes or **Show latest songs** to start again at the top. If you decline, cancel or run out of time, connect again. Both options start off each time. Access lasts up to an hour or until disconnect, sign-out or a service restart. The default connection requests api:v0, library:read and profile:read. Suno can add visuals. **Use in Create** copies details into the draft.

Tick the **add songs to Arrange** option when connecting to use **Add to Arrange**. Opening a song on Suno only needs a link. Arrange needs an audio file. If Suno asks for a download credit, the import stops without spending it. You can import an existing local MP3 or WAV instead. A Suno download unlock covers the song and its existing stems. Creating a new split is a separate operation. The app strips MP3 tags and checks for matching audio in the open mix. **Get stems** shows existing groups. Choose a group and add individual completed parts. For a new split, connect with the **generate and split stems** option and review the price before confirming. Save the mix to keep the new tracks.

## Patterns, samples and returns

Choose **Pattern** to edit a piano roll, import a MIDI file or slice a source clip. You can also drop a single .mid or .midi file into the workspace. Render the pattern to a track, then save the mix. The track carries the editable pattern in its WAV file. Keep the original audio in the mix to edit slices later. The current desktop importer opens the printed sound and a muted MIDI track with the same cuts. To play your own instrument, add it to the MIDI track, mute the print and unmute the notes. Synth patches and slice mapping stay in the Cloud pattern. A shorter replacement that would cut off a clip edit must go on a new track.

Use the mixer’s **Returns** to add up to four shared reverb or delay channels. Raise a track’s send to hear it through that effect. Sends follow track level, mute and solo. Return levels and effect settings are saved with the mix. The browser and cloud engine each render the returns, so the sound can differ.

## Cloud mastering

For accounts with cloud rendering, click **FX** on Main or choose **Mastering** in the mix menu. Save, then choose **Preview saved master** to hear the processed version. A change to the mix clears the preview. Insert up to twelve native effects in order. Each has bypass, move and remove actions. The vocal sidechain acts on a track before the Main chain. The optional stereo imager and maximizer follow the inserts. Save before exporting 48 kHz stereo WAV (16-bit) or FLAC (24-bit). With an active Reverb, Delay or Dub Roll, the export continues after the last clip until the tail is silent, for up to 30 seconds. A tail still sounding then fades out over its last two seconds. Other exports keep the length of the mix. Browser playback and local WAV export include returns but skip the Main effects. The master supports self-contained native audio effects. Desktop instruments, MIDI effects, external files and third-party plug-ins are outside this chain.

Regenerate the catalog with `pressure-render --catalog` when the device registry changes. The worker needs a private temporary filesystem large enough for a six-minute stereo 24-bit export with a 30 second tail. Allow 160 MiB. Allow the application assets at ingress, including `/effects.mjs`, `/suno-import-client.json`, `/suno-studio-client.json`, `/timeline.mjs`, `/timeline.css`, `/returns.mjs`, `/returns.css`, `/midi.mjs`, `/midi-editor.mjs` and `/midi.css`.


Open **Connections** in the mix menu for Splice. Connecting checks the tools available to this account. It does not retrieve samples or spend credits.

In **Create**, try “mute 2” or a batch like “track 1 80%, mute 2” with **Preview locally**. For a clip edit, select a clip in Arrange first. For model-assisted edits, enter an OpenRouter model and key, review the attached text, then ask for a preview. The status distinguishes local editing from a key entered for one request. It does not verify credentials in advance. A pasted key clears after use. **Connect OpenRouter** creates a key in your account and keeps it in memory for this session. Disconnect forgets it here. Revoke it in OpenRouter to disable it at the provider. Apply or undo a reviewed proposal. Saving a Suno draft does not submit a generation or spend Suno credits.

## Using the mixer

Visit the mobile origin over HTTPS. Use Safari's Share menu or Chrome's Install app menu to add it to the home screen. Sign up with an eight-digit email code. Returning users can use a code, a password or Google when configured. Account settings let you update your profile, verify an email change and request a password reset. Choose a saved mix and Open, or add stems to a new mix. Choose Save to cloud to upload the full mix, including the audio bytes (FLAC tags and artwork removed), embedded metadata and filenames. Remove sensitive metadata before import. No audio is sent to a music provider.

Use **Add stems** to select downloaded audio you have permission to use, including Suno exports and licensed Splice samples. The optional Suno connection opens songs on Suno. For an existing take, **Use in Create** fills a draft. For audio, choose **MP3** or **WAV** and use **Add to Arrange**. Use **Download file** to keep an authorized copy outside the mix, including WAVs that exceed the mix limit. **Get stems** lists existing parts. Suno can restrict formats by plan. Create drafts do not generate audio.

Each account has eight fixed project slots. A mix holds up to eight aligned mono or stereo files at 44.1 or 48 kHz. Choose 16/24-bit PCM WAV, 16/24-bit FLAC with a declared duration, or MPEG-1 Layer III MP3. FLAC and MP3 playback requires browser decoding support. The app checks frame boundaries and skips ID3 tags for playback. Encoder padding can affect alignment. Use WAV for precise loops.

New mixes store the audio bytes (FLAC tags and artwork removed) in MongoDB as BSON binary. Existing base64 mixes remain readable. The web API uses base64 in JSON and does not re-encode the sound. The mix limit is 10 MiB before base64 encoding and six minutes summed across tracks, including MP3 padding. At 48 kHz, 16-bit stereo WAV uses the byte budget in about 54 seconds. A three-minute 128 kbps MP3 uses about 2.75 MiB. Long mixes and WAV export need more memory on the device.

Saving replaces a single document atomically. An outdated revision cannot overwrite or delete a newer mix. Export edits before refreshing a conflicting mix. Delete mix removes the selected open document from active storage. Backup retention depends on the operator.

Use **Mixer** for levels, mute, solo and automatic balancing. On a phone rotate to landscape for **Arrange**. Tablets show both in either orientation. Tap the ruler to seek. Drag down on it to zoom in at the pointer, or up to zoom out. The + and − buttons zoom around the playhead. Use the arrows to pan. The project BPM in the Main header sets the 4/4 bar and beat grid. It does not retime audio. The Main waveform sums audible clips before sends and mastering, including gain, mute, solo and phase cancellation. The M and S buttons control the same tracks as Mixer. Seeking during playback continues from the new position. Select a clip to audition, split, move, trim or duplicate it. Clips on one lane cannot overlap. Duplicate shifts later clips on that lane. Undo and redo work in the current session. Each track retains at least one clip and supports up to 64. Playback and WAV export follow the same clip positions, including silence between clips.

If the browser interrupts audio, the mixer pauses at the current position. Tap Play to resume after checking the output device. If audio fails to start within five seconds, the controls become available again.

Mute takes priority. Export WAV renders stereo 48 kHz 16-bit PCM in the browser at no extra charge. Keep summed levels below clipping. Export requires an active session before rendering and again before download. The downloaded WAV is outside app control.

Save before leaving. Closing or reloading this tab can lose unsaved edits. Sign-out, confirmed session expiry or a change of account clears the in-memory mix. A hidden tab or network interruption pauses playback and hides the workspace. Keep the tab open so your mix can return once the server confirms the same account. A five-second session check detects remote revocation or network failures, subject to browser scheduling and an eight-second request timeout. This cannot guarantee instantaneous detection of a silent network failure. The browser does not support offline edits or keep a persistent copy of the project. A failed logout may leave the HTTP-only session cookie valid. Reconnect and sign out again.

## Create

After sign-in, choose Create. The brief and draft sit side by side when space permits. Each destination retains its own brief until you clear it or sign out. Undo fill restores the draft before the latest suggestion. Choose Suno song, Suno sound, Suno speech, Lyria or video. Read mix details adds the current mix title, track names, levels and mute or solo states to the context box. Review it before sharing. Add key, tempo, style or lyrics yourself. The phone does not analyse the recording.

The panel runs from the brief to the result. **Preview locally** handles quick mix edits free in the browser. **Writing model · OpenRouter** is the cloud route for **Fill draft** and **Ask for a preview**. Choose **Connect OpenRouter**, or enter a model ID and key under **Use an API key**. Press the refresh button to load the catalog with input and output USD per million tokens. Low, Medium and High reasoning are available when the model advertises it. Default omits the override. A model may charge for reasoning tokens. The line above **Fill draft** always names where a request goes.

**Use a desktop subscription instead (optional)** pairs an existing Codex or Claude Code sign-in. Install the official CLI on your computer. Open **Setup guide → Choose a writer** in Pressure One desktop, sign in with ChatGPT or Claude in the provider browser window, or check an existing sign-in, and keep this step open. In Cloud Studio choose **Codex** or **Claude Code**, click **Pair desktop** and paste the private code into the desktop guide within five minutes. Click **Pair desktop** there. Choose a desktop model and reasoning effort. **Fill draft** and **Ask for a preview** then send the brief and any attached text through the cloud relay. Read the exact request on desktop and choose **Run once** or **Decline** within two minutes. Provider usage limits and charges can apply. Review the returned draft or proposed edit in Cloud Studio.

Only your click changes the provider. An existing pairing is offered, not selected. The choice lasts for the tab, including a reload. If the desktop disconnects, requests stop with an error and never move to OpenRouter. Choose **Switch to OpenRouter (API billing)** to go back. The relay holds text in memory temporarily and has no access to CLI tokens, files or desktop tools. Pairing expires after an hour or when the cloud session ends. Disconnect on either side to stop new requests. A request already running may finish at the provider.

Without pairing, open **Copy and paste without pairing** in the same section to carry a brief to Claude Code, Codex or T3 Code and paste the JSON reply back.

For songs, sounds and speech, choose **Review in Suno** after connecting with the **generate and split stems** option. For songs, choose **Suno model** in Create or change it during review. The list comes from your Suno account. **Auto · v6.1 if available** selects v6.1 during review only if your account offers it. Otherwise Suno chooses. **Suno default** always leaves the choice to Suno. Changing the model needs a fresh review. Finished takes show the model Suno reports. Check the fields and, where available, pick an owned voice. No charge is submitted until you confirm. Some Suno calls have no price quote. Check the returned takes, then choose **Add to Arrange** on an unlocked result with download permission. Use **Get stems** on a finished song to inspect existing groups first. For a new split, review the 2-part or 12-part price if offered. Confirm your rights and the cost before submitting.

Fill draft sends the brief and context directly to the selected OpenRouter text model using your key. Text inference can incur charges. A pasted key is cleared on use. No audio or project file is included. You can also fill the fields manually. Review the result and save a JSON draft for desktop. It does not submit a generation job. The downloaded file may contain private lyrics and remains on the device after logout.

## Deployment checklist

Follow the account service setup in [README.md](README.md). Ship both the accounts directory and its sibling site/mobile directory together, including the shared WAV module, plus site/manrope.woff2 and site/Manrope-LICENSE.txt. Allow these two assets at the host root. PRESSURE_ACCOUNT_PORT selects loopback port 8789 (default) or a staging port from 8790 through 8797. Use Node 22 or newer. Mongo uses the same database and a mobileProjects collection with unique owner/slot document IDs. Limit database and backup access, enable storage encryption, define retention and deletion policy and review privacy notices before accepting uploads. Project data is private to the account at the API, not end-to-end encrypted.

- Keep desktop bearer routes isolated from the mobile cookie API. See the desktop deployment notes in README.md.
- Route mobile.pressureone.app over HTTPS to the same loopback service. Allow GET of the root, the assets listed in server.mjs and the exact Google callback path, and POST /v1/mobile and /v1/mobile/save. The dedicated host serves the application at root. Exclude site/mobile from static website publication. A static Pages copy alone has no API.
- Allow 64 KiB JSON on /v1/mobile for Suno draft review. The service enforces 2 KiB for other non-save actions.
- Set PRESSURE_SUNO_ENABLED=1 to enable Suno. Forward GET /suno-client.json and /api/auth/callback/suno with the query intact and logging off. Use one service instance for the entire OAuth session. Restarting the service clears its in-memory grants.
- Google sign-in requires both read-only files `/run/secrets/google-client-id` and `/run/secrets/google-client-secret`. Register the web origin `https://mobile.pressureone.app` and redirect URI `https://mobile.pressureone.app/api/auth/callback/google`. Preserve callback query parameters and redirects without logging them. Allow the root with `?login=google` or `?login=failed`.
- Overwrite CF-Connecting-IP at trusted ingress. Preserve Origin, Cookie, Set-Cookie, Sec-Fetch-Site and X-Pressure-Owner. Disable edge caching, content rewriting and request or response body and credential logging. Do not enable CORS. Apply edge request and concurrency limits, especially for large saves and downloads. Allow 14 MiB JSON for save and 2 KiB elsewhere. The service has a 60-second request timeout. Benchmark memory under concurrent uploads before release.
- Validate HTTPS, Secure cookie behaviour, service worker scope, standalone launch, actual mail delivery with consent, sign-out, expiry and downloads on physical iOS and Android. Repeat these checks after deployment changes.

## Local qualification

Run npm ci --ignore-scripts in accounts. Run npm test. The full integration case opts in via MONGOD pointing to a local mongod executable and Playwright available as playwright or via PLAYWRIGHT_MODULE pointing to its ESM entry point. Provide its matching Chromium executable via the regular Playwright browser cache. Without MONGOD the integration case skips.

Set MOBILE_BROWSER to chrome or msedge to run the mixer integration case with an installed browser. The default is Playwright Chromium. The test measures synthetic audio before the device output. It cannot verify physical speakers.

Set FFMPEG to an FFmpeg executable with libmp3lame to include the three-minute MP3, FLAC and 24-bit WAV import, save, reopen, seek and export checks.

The integration harness starts its own temporary loopback Mongo database, captures codes in memory, synthesizes PCM and runs Chromium in mobile emulation. It checks origin rejection, private CRUD, slot collisions, stale writes, session revocation, logout, network loss, layout overflow, simultaneous timeline and mixer, file drops, mixer state persistence and downloaded sample values. It uses no real inbox or private audio.

## Native cloud export

When enabled for your account, save the mix, open its name and choose **Export saved mix · Cloud WAV**. The server renders that exact revision through the headless Rust engine to 48 kHz stereo PCM16. Standard **Export WAV** remains local. Both use the saved tracks, clip start times, source offsets, lengths, mute, solo and gain. Different decoders and resampling may produce different waveform samples. A browser can count up to two frames (2304 samples) more of an MP3 than the renderer decodes. Clips that end in that gap play what was decoded and keep their place. Clips that reach further past the end are refused. There is no plug-in execution, provider request or additional file upload during a native render.

Hosting requires a private socket shared between the account service and an isolated worker. Run the accounts process with PRESSURE_NATIVE_RENDER=1 and mount the socket directory read-only at /ipc. Access requires an unexpired renderAccess record keyed by the authenticated owner with a BSON date expiresAt. This is an entitlement check, not billing. The feature defaults off. Never accept a client-supplied owner as proof of access.

Run accounts/render-worker.mjs in a separate network-disabled, read-only container with a memory limit, capped CPU and processes, no credentials, a private temporary filesystem and a writable /ipc directory. Put the pressure-render binary at /worker/pressure-render. Use the same unprivileged UID for the two services. One process renders one validated job with a 43 second deadline. Its output is limited to 119 MB. Update the pressure-render binary, the worker and the account service together: an older account service refuses an export with a tail that passes six minutes. The worker uses generated file names in a fresh temporary directory. Set PRESSURE_RENDER_BIN to an absolute executable path on Linux to include native tests in node --test accounts/render.test.mjs.

## Draft a single part

Select a clip and open Create. Choose Suno sound or Lyria. Describe a part in Brief and optionally add a key, BPM and musical notes in Context. **Draft part for selected clip** uses that text and the clip duration, then shows where the part should return. Review the fields and remove private information before sharing. Undo fill restores the previous draft. Saving a draft downloads JSON for the desktop. No media, provider request or charge is involved in preparing it. An isolated result or exact timing is not guaranteed.

## Move between desktop and Cloud Studio

Export MP3 on desktop. In Options, open Pressure One account, then Web mixes. Choose Use last MP3 export, enter a title, review the file and confirm Upload as new web mix. For separate tracks, export up to eight MP3 stems from the same start point and paste one path per line before review. The combined limit is 10 MiB and six minutes of audio. Each file becomes a track in one new mix. Keep a native project backup for editable desktop instruments, plug-ins and automation.

To continue editing a saved cloud mix on desktop, open **Options → Pressure One account → Web mixes → Refresh web mixes**. Choose **Bring mix into Arrange**. Review the import notes, then choose **Open mix in new tab**. Your current project stays open.

The new project keeps clip positions, offsets, lengths, levels, mutes, solos and tempo. If the mix has no saved tempo, the grid defaults to 120 BPM and clips keep their timing in seconds. The current desktop build restores supported native master effects, sidechain routing, returns and sends. Review the import notes for any omissions. Cloud WAV renders the saved mix on an eligible account.

To retrieve a source on desktop, refresh Web mixes, check the slot number, choose **Show originals** and select **Download original** beside the track. This gives you the original track audio. Use web WAV export to preserve the audible result of edits and mixer changes. Use a separate desktop cloud copy for a native project backup.
