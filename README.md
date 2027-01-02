<h1 align="center">Pressure One</h1>

<p align="center">
  <strong>Give your agent a track to work on. Keep every edit on the timeline.</strong><br>
  An open-source Rust DAW built on <a href="https://github.com/suhina-daw/suhina-daw">Suhina</a>, with live MCP control for Codex and Claude Code.
</p>

<p align="center">
  <a href="https://github.com/InTheta/pressure-one-studio/releases/download/pressure-v0.1.0-beta.1/Pressure-One-Sunshine-Motel.mp4"><strong>Get the 94-second demo with sound</strong></a> &nbsp; · &nbsp;
  <a href="#try-it-in-two-minutes"><strong>Download desktop beta 5</strong></a> &nbsp; · &nbsp;
  <a href="https://www.pressureone.app/">Try the interactive EQ and A/B</a> &nbsp; · &nbsp; <a href="#mix-master-and-split-stems">Built-in mastering and stems</a> &nbsp; · &nbsp; <a href="#connect-an-agent">Connect an agent</a>
</p>

[![Sunshine Motel – Velvet Club arrangement and mixer in Pressure One at 4K](assets/pressure-one/native-desktop-4k.png)](assets/pressure-one/native-desktop-4k.png)

**Four club mixes in the desktop editor** · [Sunshine Motel](assets/pressure-one/native-desktop-4k.png) · [Switch It](assets/pressure-one/switch-it-4k.png) · [Spaceman](assets/pressure-one/spaceman-4k.png) · [Legends of Love](assets/pressure-one/legends-of-love-4k.png)

**Desktop beta 5** starts with music: press **Play the demo song** on the first screen, change it and undo it. It adds a setup guide, one-line installers, a stem splitter you can download from the app, ready-to-play new projects and exports you can find. [What's new](https://github.com/InTheta/pressure-one-studio/releases/tag/pressure-one-v0.1.0-beta.5). The screenshots show development builds.

### Watch the original session

[![Sunshine Motel in Pressure Studio. Codex finds Suno stems, splits clips, draws a vocal fade and compares the mix and master. Download the full MP4 with sound.](assets/pressure-one/session.gif)](https://github.com/InTheta/pressure-one-studio/releases/download/pressure-v0.1.0-beta.1/Pressure-One-Sunshine-Motel.mp4)

> Find *Sunshine Motel* in Suno. Load the 12 stems. Cut the drums for two bars, repeat half a beat of the vocal four times and fade the repeats. Bring the kick back on bar nine. Master it and let me compare at the same loudness.

**[Sunshine Motel · 1080p MP4 · 15 MB](https://github.com/InTheta/pressure-one-studio/releases/download/pressure-v0.1.0-beta.1/Pressure-One-Sunshine-Motel.mp4)** — At **0:30** watch the cuts land. At **0:49** hear the break. At **1:15** compare the mix and master.

The video records the first Windows beta, then named **Pressure Studio**. The opening prompt summarises the session. The command feed and volume graph are overlays built from the actual MCP calls.

### Watch the other sessions

[Watch all five demos](https://www.pressureone.app/#sessions). Bring It and Orbit replay desktop edits with rendered audio and a command timeline.

[Hear Pocket Full of Rain in 12 parts](https://www.pressureone.app/#studio-rain). A Suno split supplies the tracks. Codex adds vocal EQ, lowers the bass and inserts a limiter on Main via MCP. The final Suno v6.1 request makes a separate variation.

[Watch seven stems become a master in 63 seconds](https://www.pressureone.app/#studio-flow). Follow a local Pressure Agent command through preview and apply, split the drums, add guitar reverb and export a WAV. This recording uses isolated storage and the native Windows renderer.

**Try the two Cloud Studio edits** in a copy of your mix. [Zoom into a beat](https://www.pressureone.app/#studio-zoom) by dragging down on the timeline ruler, then drag up to see the whole arrangement. [Split a drum clip](https://www.pressureone.app/#studio-split) at the playhead and choose Undo to restore it. Both 12-second recordings show the browser editor with local Sunshine Motel excerpts and the synced Velvet Club master.

| Session | Length | Listen for |
| --- | --- | --- |
| [Bring It](https://www.pressureone.app/#bring-it) | 1:04 | The bass pickup before the downbeat, then a vocal break and the return of the drums. |
| [Orbit](https://www.pressureone.app/#orbit) | 0:49 | The drum fill just before the cut, and how the groove returns without losing the pickup. |

## Try it in two minutes

[Release notes](https://github.com/InTheta/pressure-one-studio/releases/tag/pressure-one-v0.1.0-beta.5) · [SHA256SUMS](https://github.com/InTheta/pressure-one-studio/releases/download/pressure-one-v0.1.0-beta.5/SHA256SUMS)

**Install with one command.** It checks the SHA-256, needs no administrator rights and keeps the version it replaces. On Windows, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/InTheta/pressure-one-studio/pressure/site/install.ps1 | iex
```

On macOS or Ubuntu 24.04, in Terminal:

```sh
curl -fsSL https://raw.githubusercontent.com/InTheta/pressure-one-studio/pressure/site/install.sh | sh
```

**Or ask your agent.** Paste this into Claude Code or Codex:

> Read https://raw.githubusercontent.com/InTheta/pressure-one-studio/pressure/skills/pressure-one-setup/SKILL.md and set up Pressure One for me.

This beta has no paid Windows or Apple signature, so both may stop it the first time you open it. The [setup guide](docs/guide/setup.md) says what you will see and what to press. It also covers connecting agents, an OpenRouter key with a limit, going back a version and removing the app.

**Or download it yourself.** Run the command for your download in PowerShell or Terminal before extraction. Compare the result with the matching filename in SHA256SUMS. Stop if it differs.

- **[Windows x64](https://github.com/InTheta/pressure-one-studio/releases/download/pressure-one-v0.1.0-beta.5/Pressure-One-Windows-x64.zip)** — Unsigned portable ZIP. Extract the whole folder and run Pressure.exe with its companion files beside it. If Windows warns you, choose **More info**, then **Run anyway**. Verify with `Get-FileHash -Algorithm SHA256 Pressure-One-Windows-x64.zip`.
- **[macOS · Apple silicon and Intel](https://github.com/InTheta/pressure-one-studio/releases/download/pressure-one-v0.1.0-beta.5/Pressure-One-macOS-universal.zip)** — Ad hoc signed ZIP for macOS 13 or later, not notarized. Extract it in Finder and open the app. macOS stops it once: go to **System Settings → Privacy & Security** within about an hour and choose **Open**, then **Open Anyway**. Beta 5 passed automated tests on GitHub's Macs and has not been tried by hand on a MacBook yet. Verify with `shasum -a 256 Pressure-One-macOS-universal.zip`.
- **[Linux x86_64 · Ubuntu 24.04](https://github.com/InTheta/pressure-one-studio/releases/download/pressure-one-v0.1.0-beta.5/Pressure-One-Linux-x86_64.tar.gz)** — Extract the tar.gz in a new folder. Run `./Pressure-One-Linux-x86_64/Pressure` and keep its support files together. Verify with `sha256sum Pressure-One-Linux-x86_64.tar.gz`.

1. Press **Play the demo song**. Pressure One makes six tracks on your computer and plays them. No account or upload is needed. If you hear nothing, check **Options → Settings → Audio**.
2. Follow the row above the song: mute the melody, listen, then undo it. **Space** plays and stops.
3. Or press **Start my own song**. New projects come with keys and a drum kit ready. Play the keys **A** to **K**, or drop in an audio file.
4. Choose **File → Export…** for a WAV. It goes to **Pressure One** in your Music folder, with **Play** and **Show in folder** when it is done.

**Set up extras** in the guide has the rest, and all of it is optional: [stem splitting](#split-a-recording-into-stems), [agents](#connect-an-agent), Suno, Splice and [OpenRouter](docs/guide/setup.md#openrouter). Work on copies of your projects. Beta 5 uses the same project format as Beta 4. Projects using Lion or Drum Synth need Beta 5 to play those devices. Beta 3 cannot open projects saved by either.

[Bring It demo](https://github.com/InTheta/pressure-one-studio/releases/download/pressure-v0.1.0-beta.1/Pressure-Studio-Bring-It.mp4) · [Orbit demo](https://github.com/InTheta/pressure-one-studio/releases/download/pressure-v0.1.0-beta.1/Pressure-Studio-Orbit.mp4)

## Continue on another computer

[Cloud Studio transfer guide](docs/guide/cloud-studio.md#continue-a-project-on-another-device)

An account is optional, and everything else works without one. In **Cloud projects**, ask for an email code or sign in through your browser. Google sign-in is for testers only. Check that the eight characters in the browser match the app before approving. Signing in uploads nothing.

1. Save your work locally, then choose **File → Save to Cloud…**. Check the
   project name and storage allowance before confirming.
2. On another computer, sign in to the same account. In **Cloud projects**,
   choose the saved version and select **Open**. Pressure One verifies the
   copy and opens it in a new folder. Install the same third-party plug-ins
   and licences for matching playback.
3. In Cloud Studio, open **Cloud projects** and select the project for a
   read-only arrangement preview. To edit in the browser, open a separate
   web mix. Changes there leave the desktop copy intact.

<!-- wording:cloud_limits -->Each copy can be up to 192 MiB, with 8 copies and 1 GiB in total.<!-- /wording --> <!-- wording:cloud_listen -->In the browser you get a read-only arrangement preview, without sound.<!-- /wording -->

<!-- wording:cloud_plugins -->Third-party plug-ins, such as VST3, do not run in the cloud. To use a track with one in a web mix, bounce it first: solo it in the desktop app, export it as audio and add that file to the web mix.<!-- /wording -->

New editable files use `.p1proj`. Existing `.suhina` projects stay editable
under their original filenames. A `.p1copy` is a portable archive with bundled
media. Keep the original until you have checked the restored copy.

## Start on a phone and finish on desktop

1. Sign in to [Cloud Studio](https://mobile.pressureone.app/) and choose **+ New**. Import your own audio or MIDI, or tap **Create**. In **Write**, choose Song, Speech, Sound, Lyria or Video. For a Suno song, enter a style and optional lyrics. Open **More options** for exclusions, weirdness and style influence.
2. Switch to **Agent** for help with a draft or mix. Try *mute 2* with two tracks loaded. Preview locally and apply the change. Check the selected provider and billing before requesting model output. Reviewing a Suno draft is a separate step from approving generation.
3. In **Stems**, tap a waveform to seek, then mute or solo a part. Rotate for **Arrange** and **Mixer**. Save, then reopen the mix through **Projects**.
4. In the desktop app, sign in with the same email, open **Web mixes** and refresh. Choose **Bring mix into Arrange**, check the import notes and choose **Open mix in new tab**. To send audio back, export one MP3 or up to eight aligned MP3 stems within 10 MiB and six minutes combined. Select **Choose MP3 files…**, choose **Review MP3…**, check the account and files, then choose **Upload as new web mix**. Keep your desktop project for editable instruments, plug-ins and automation.

[![Sunshine Motel in Cloud Studio with five track excerpts and the mixer](assets/pressure-one/cloud-desktop-4k.png)](assets/pressure-one/cloud-desktop-4k.png)

### What carries over

Cloud Studio offers 33 native Main effects. Save and preview the master to hear the chain, then choose Cloud WAV or FLAC on an eligible account. Browser playback and local WAV export include returns but skip Main inserts. NAM Amp Modeler and Cab Loader need external files and remain on desktop.

Warp creates a separate, initially muted copy of the whole source. Pattern slice points stay editable after reopening. [Cloud Studio guide](docs/guide/cloud-studio.md)

## Pressure One and Ableton Live 12 Standard

Both support launching clips and arranging on a timeline. [Live](https://www.ableton.com/en/live-manual/12/live-concepts/) edits its native Sets. Pressure One imports supported parts of a Set and saves a separate project. Render tracks that depend on Live devices before moving them. Pressure One also exposes agent controls through MCP.

| Task | Pressure One beta 5 | Live 12 Standard |
| --- | --- | --- |
| Built-in assistant | Choose Codex, Claude Code or OpenRouter and approve each task | No built-in editing assistant identified. [Ableton Knowledge](https://claude.com/connectors/ableton-knowledge) searches product documentation |
| External AI control | Attach an MCP client to the editor’s built-in server | [AbletonBridge](https://github.com/hidingwill/AbletonBridge) connects Claude through a third-party MCP server and Live Remote Script on Windows and Mac |
| Add Suno audio | Connect Codex to Suno, then import available audio and stems | [Suno Bridge beta](https://help.suno.com/en/articles/14695169) uploads the project to Suno and places generated clips in Live 12+ on Mac only, with Premier and credits |
| Find Splice samples | Browse samples already downloaded with Splice | [Integrated catalog and Search with Sound](https://help.ableton.com/hc/en-us/articles/22060471916316-Splice-integration-in-Ableton-Live-FAQ) from Live 12.3 |
| Separate stems | [Low, Mid and High bands, or four parts with a separately downloaded model](#split-a-recording-into-stems) | Native separation [requires Live 12.3 Suite or later](https://help.ableton.com/hc/en-us/articles/23730994755996-Stem-Separation-in-Ableton-Live-FAQ) |

**Preview before importing.** In the Suno browser choose Play on one of your own songs. A cached copy plays locally. Otherwise the worker requests an already unlocked MP3, validates it and caches it before playback. The worker also caches available Suno cover artwork beside the audio for Image view. Refreshing the library can fill missing covers for existing downloads. Locked songs stay locked. This is a download, so allow time for the first play. In Splice, preview and drag the samples you have already downloaded. Splice's own catalogue stays in Splice.

[Compare the same tasks with Splice Create (beta) and Suno Studio 2.1](https://www.pressureone.app/#compare). The Windows Live listener check in Pressure One does not control Live.

| Windows benchmark | Pressure One | Ableton Live 12 Standard |
| --- | --- | --- |
| Main executable, decimal MB | 93.04 (beta 2) | 151.39 (12.4.17) |
| Import a Live Set and export 11 seconds of WAV | 3.60 s median (beta 2 CLI) | No matched timing |

One Windows 11 Pro workstation, i9-10900K, 128 GiB RAM. One file-size reading per application excludes companion programs and libraries. The beta 2 export test used one warm-up and five fresh processes (2.69–6.91 s). Each produced identical 48 kHz stereo float32 WAV bytes. Background load varied. [Full comparison and test limits](https://www.pressureone.app/#bench). No comparative speed, memory or latency result.

## Mix, master and split stems

These effects are built in. Use them on any track or on Main, automate them, or ask your agent to set them up. The build column shows when each tool became available.

| Effect | Use it to | Build |
| --- | --- | --- |
| [EQ](docs/spec/eq.md) | Shape up to 24 bands. Dynamic bands follow level, and Spectral bands turn down only the frequencies that stick out. Place bands on left, right, mid or side | Beta 2 |
| [Compressor](docs/spec/compressor.md) | Control peaks, or key it from a kick to make room in the bass | Beta 2 |
| [Multiband](docs/spec/multiband.md) | Hold peaks and lift quiet parts separately in the lows, mids and highs | Beta 2 |
| [Saturator](docs/spec/saturator.md) | Add color with eight drive curves | Beta 2 |
| [Limiter](devices/limiter/src/lib.rs) | Hold sample peaks under a ceiling | Beta 2 |
| [True Peak Maximizer](docs/spec/mastering-dsp.md) | Set a final ceiling that also checks between samples | Beta 3 |
| [Stereo Imager](docs/spec/mastering-dsp.md) | Set width in three bands and fold the lows to mono | Beta 3 |
| [Bass Control, De-Esser, Stereo Gate and Transient Shaper](devices/master-tools/README.md) | Steady the lows, soften S sounds, quiet the gaps and sharpen drums | Beta 3 |
| [Six-Band Dynamics](devices/six-band/README.md) | Choose a separate trigger range for each band and set up to 20 ms lookahead | Beta 3 |
| [Match EQ, Clarity and Spectral Balance](devices/spectral-master/README.md) | Follow a reference, reduce low-mid buildup or move towards a target slope | Beta 3 |
| [Exciter and Unlimiter](devices/harmonics/README.md) | Add saturation by band or bring out surviving attacks in a limited recording | Beta 3 |
| [Vintage Compressor, EQ, Tape and Limiter](devices/vintage-master/README.md) | Shape release, overlapping boosts and cuts, tape colour and the final ceiling | Beta 3 |
| [Stem EQ and Master Rebalance](devices/stem-eq/README.md) | Set the level and three EQ gains on each track during a local split | Beta 3 |

**Work on the centre or the sides.** Stereo Gate, De-Esser, Bass Control and Transient Shaper have a Channels selector. Try De-Esser in Mid to soften a centred vocal while preserving the side signal, or Bass Control in Side to steady wide lows. Stereo remains the default. [How the detector works](devices/master-tools/README.md)

**Build a chain with the native Rust effects.** For a vocal that gets sharp only on loud words, put De-Esser on the vocal track. On Main, use Stereo Imager to narrow the low band, then place True Peak Maximizer last. Start with Character at zero and lower Threshold while listening to the kick. If it loses its attack, back off and compare at matched loudness. [See the signal path, tests and limits](docs/spec/mastering-dsp.md#building-a-native-master).

**Try reference matching.** On a separate track, route a reference to Match EQ as a pre-fader sidechain and turn down the reference fader. Play both tracks together. Use Amount and Range to limit how much the five bands move. [Mastering workflow and limitations](docs/spec/mastering-dsp.md#working-with-the-new-inserts)

**Try a master.** In Mastering, stage the built-in chain or ask Codex or Claude Code for a proposal. The agent sees measurements and settings, not your audio. Compare both versions at matched loudness, use the blind test, then apply the change as one undo step. [How the review works](docs/spec/pressure.md#review-a-mastering-proposal).

### Split a recording into stems

Right-click an audio clip on the arrangement and choose **Separate stems…**. The split runs on your computer and your audio is not uploaded.

- **Drums, bass, vocals and other.** This uses HTDemucs 4. It is not part of Pressure One. The app downloads it (166 MB) from Hugging Face when you ask for it and accept its author's terms. The download <!-- wording:stems_choice -->is preselected in the setup guide<!-- /wording -->, and nothing is fetched until you press the button.
- **Low, Mid and High.** This frequency split is built in and works offline without a model. A vocal can appear in all three.

**Check the model's terms first.** The author provides the [weights](https://github.com/facebookresearch/demucs/issues/327) for scientific purposes only. If you make music to release, check whether you may use them. Without the model you still have the frequency split, stems from your own Suno songs and any stems of your own.

Keep about 2 GB of memory free while it works. The app warns you when less is free. Time depends on your computer: a short clip can take a minute or more, and a whole song much longer. Clips can be up to 30 minutes long. Expect some bleed between parts. **Undo** takes the split back in one step.

You can also add another compatible ONNX model under **Options → Separation models…** if you have permission to use it.

### Mixing and mastering controls in Pressure One, Ozone and FabFilter

[All 20 Ozone 12 modules and 14 FabFilter products](docs/spec/mastering-dsp.md#coverage-and-next-tests) are mapped to native workflows and missing controls. For example, you can use a kick to duck only the sides of the bass band. [Set up the route](docs/spec/multiband.md#duck-bass-from-a-kick).

The table maps documented controls in the desktop app to related tasks in other products. It makes no claim of equivalent processing or sound quality.

| Job | Pressure One | iZotope Ozone 12 | FabFilter |
| --- | --- | --- | --- |
| Tame a harsh resonance | Dynamic and Spectral EQ. Match EQ follows a routed reference across five broad bands in source | [Dynamic EQ](https://docs.izotope.com/ozone12/en/dynamic-eq.html), [Stabilizer](https://docs.izotope.com/ozone12/en/stabilizer.html) and [Match EQ](https://docs.izotope.com/ozone12/en/match-eq.html) | [Pro-Q 4](https://www.fabfilter.com/products/pro-q-4-equalizer-plug-in) with dynamic and spectral bands, plus EQ Match |
| Compress by frequency | [Three bands with Mid/Side gain](docs/spec/multiband.md#duck-bass-from-a-kick) or [six with free detector ranges and lookahead](devices/six-band/README.md) in source. No linear phase | [Dynamics](https://docs.izotope.com/ozone12/en/dynamics.html), up to four bands | [Pro-MB](https://www.fabfilter.com/products/pro-mb-multiband-compressor-plug-in), up to six bands with sidechain and linear phase |
| Adjust width | Three bands and Bass Mono. No live meter | [Imager](https://docs.izotope.com/ozone12/en/imager.html), up to four bands | No dedicated imager listed. Pro-Q 4 can EQ the sides |
| Limit the final level | One true peak method with soft clipping | [Maximizer](https://docs.izotope.com/ozone12/en/maximizer.html) with several IRC modes and a LUFS target | [Pro-L 2](https://www.fabfilter.com/products/pro-l-2-limiter-plug-in) with eight algorithms, loudness metering and dithering |
| Get a starting point | Built-in chain, or a Codex or Claude Code proposal | [Master Assistant](https://docs.izotope.com/ozone12/en/master-assistant.html) with genre and custom targets | Presets in each plug-in |
| Work on parts of a stereo file | Editable tracks with optional Stem EQ and level controls, using a [separately downloaded model](#split-a-recording-into-stems) | [Stem EQ](https://docs.izotope.com/ozone12/en/stem-eq.html) inside the stereo mix, [Advanced edition only](https://izotope.com/products/ozone-advanced) | No stem separation listed |
| Use it in another DAW | No | Yes | Yes |

You can also load compatible Ozone or FabFilter plug-ins beside the built-in effects if you own them. We have not certified individual plug-ins. [See the full comparison](https://www.pressureone.app/#tools), including de-essing and reference checks. Checked 27 December 2026 against the linked pages. Pressure One is not affiliated with iZotope or FabFilter.

### More to play with

- **[Sample map](docs/spec/sample-map.md).** See your library arranged by sound. Point to listen, then find 16 more like it. *Beta 2*
- **[Take lanes](docs/spec/recording.md).** Loop a part, keep every pass and build one take from the best phrases. *Beta 2*
- **[Drum kits](docs/spec/drum-kit.md) and [Sampler](docs/spec/sampler.md).** Use 128 pads with their own effects and choke groups, slice a loop or play it as grains. *Beta 2*
- **[Guitar amps and cabs](docs/spec/nam-amp-and-cab.md).** Start with the included NAM models or load your own captures. *Beta 2*
- **[FM Synth](docs/spec/fm-synth.md).** Load DX7 `.syx` voices and shape them with six operators. *Beta 2*
- **[Violin, viola, cello and double bass](docs/spec/violin.md).** Play with vibrato, mutes, harmonics and pizzicato. *Beta 3*
- **[LFO](docs/spec/lfo.md).** Move up to eight controls on a track, including those of a hosted plug-in. *Beta 3*

## Why Pressure One
**Keep the session editable.** Ask an agent to cut a vocal or automate a filter. Inspect the resulting clips and envelopes, adjust them by hand or undo the change. You control the scope of each task.

**Work locally.** Record audio, load stems or import a project. The Rust engine handles playback and offline export. CLAP, VST3 and VST2 plug-ins run in a separate host process. You can save and export without a Pressure One login.

**Compare what changed.** Switch between loudness-matched renders in Mastering. The preview level adjustment leaves the exported master at its original level.

**Measured on Windows x64:** the 94.23-second built-in demo rendered offline in **2.20 s** at the median, **42.91× real-time** (range 2.00–4.00 s, N=5, all 5 WAVs byte-identical). A fresh `suhina-cli --help` took **102.32 ms** at the median (range 77.87–186.37 ms, N=5). The measured beta 2 build includes **20 built-in Rust devices** and a Device SDK for data-only `.sd` files.

*Scope: Windows 11 Pro, Intel Core i9-10900K, beta 2 `suhina-cli.exe`, 48-bar demo at 48 kHz stereo float32, 26 December 2026. One warm-up run excluded per test, background load not controlled. Offline throughput only, with no audio hardware or driver latency claim.*

### What you can try in desktop beta 5

- **Setup guide.** Three short steps: music, stem splitting and connections. Each connection shows whether it is ready and has one button. Skip any of them.
- **[Lion](docs/spec/lion.md).** Choose from 20 presets for multi-stage saturation, filtering and feedback.
- **[Drum Synth](docs/spec/drum-synth.md).** Six synthesized voices: kick, snare, hi-hat, clap, tom and cymbal.
- **Slice a clip.** Right-click an audio clip and slice it where its hits start.
- **Report a problem.** Press **Report a bug or idea** at the top right. <!-- wording:cloud_report -->Reports cannot be sent from the app yet. Write yours and press **Send report**. The app says that it was not sent and offers **Copy report** and **Open on GitHub**. GitHub issues are public, so leave out anything private.<!-- /wording -->
- **Focus and floating prompt (`Ctrl+F10`).** Right-click a track, device, arrangement clip or automation lane, or use **Focus on selection** in the prompt. Press `Ctrl+F10` in Arrangement to open the floating agent prompt with the same draft, focus, model, effort and approval state as the `F10` side panel. Clips and time ranges support enabling and disabling clips. Third-party plug-ins support on/off. Choose text or icons under **Settings → Appearance → View switch**. [Focus limits](docs/spec/pressure.md).
- **[Cloud Studio](https://mobile.pressureone.app/) (live beta).** Use a phone for quick drafts and listening, or a tablet and desktop browser for arrangement and mixing. Fit eight tracks into 10 MiB and six minutes combined. Google sign-in is limited to designated testers. [Follow a project across devices](#start-on-a-phone-and-finish-on-desktop).
- **Timing and key.** Inspect transients before cutting, check the detected key and Camelot code with `clip.beatGrid`, and use warp markers to follow tempo changes.
- **[Browser views](docs/spec/browser.md#views).** Press `Ctrl+Alt+B` to cycle through List, Detail, Wave and Image. Scan sample shapes and MIDI notes, compare tempo and key, or browse by local cover art. Choose a default under **Settings → Browser → Results view**.
- **Appearance.** New desktop profiles start in Wave view with **Follow system** selected. Pressure One switches between light and dark with your computer. To keep one look, open Settings with `Ctrl+,` or the Windows title bar cog, then choose **Light** or **Dark** under **Appearance → Color mode**. Existing profiles keep their saved theme until you choose a color mode. Your theme files stay on disk.
- **Agent sessions.** Choose a provider, model and reasoning effort in Agents. Keep a separate thread for each idea, review the requested scope, then approve that task. The External MCP view provides a configuration you can copy into your client. Voice input focuses the prompt for system dictation.
- **[AirLift FX](devices/airlift/README.md).** Use Reverse for swells, Halo for room tails, Throw for dotted-eighth repeats or Flutter for movement. [BreakLab](devices/breaklab/README.md) remains experimental and hidden from the release browser.
- **Playback review.** After stopping, review sustained renderer load, missed plug-in deadlines and peaks. The assistant suggests next steps without changing tracks. For a recorded set, choose a marker and preview a phrase before splitting it or preparing a scoped request.
- **Connected clients.** Open the MCP count to disconnect one client by connection ID, even when several share the same name. The T3 Code handoff sends reviewed text to a chosen thread.
- **Mastering and delivery.** Compare a mix and master at matched loudness. Check the exported WAV against streaming, Apple or club targets. New effects since beta 2 include a resonant [Vintage Filter](devices/vintage-filter/src/lib.rs) and the [mastering tools above](#mix-master-and-split-stems).
- **Main and clip waveforms.** Toggle the Main lane to see the rendered mix change with mute, solo and Main processing. Turn on **Settings → Arrangement → RGB waveforms** to color clips by the sound of each track after effects and see the instrument waveform under MIDI notes. Audio clips retain their original waveform shape for editing. Markers and regions support names, lengths and colors.
- **Four-stem separation.** [Download the model](#split-a-recording-into-stems) from the app after reading its terms.
- **SoundCloud private tracks (experimental).** In Mastering, **Prepare SoundCloud draft** renders a snapshot locally. Sign in and check the destination account before confirming an upload. This creates a private track. [Setup and limitations](pressure-runtime/soundcloud.md) cover credentials and what leaves the computer.
- **Installer tooling.** [Package scripts](pressure-runtime/unix-package.md) stage Linux Debian packages and macOS installer packages. macOS and Linux builds are for testing. Signed installers are still pending.

### Cloud Studio screenshots

*The 4K workspace shows an five-track excerpt from Sunshine Motel. The feature examples below use test data.*

<p>
  <a href="assets/pressure-one/cloud-timeline.png"><img src="assets/pressure-one/cloud-timeline.png" width="49%" alt="Cloud Studio timeline with bar/beat ruler, Main summed waveform, three tracks and mixer"></a>
  <a href="assets/pressure-one/cloud-midi.png"><img src="assets/pressure-one/cloud-midi.png" width="49%" alt="Cloud Studio Pattern editor with piano roll, MIDI import and Keys synth"></a>
</p>
<p>
  <a href="assets/pressure-one/cloud-returns.png"><img src="assets/pressure-one/cloud-returns.png" width="49%" alt="Cloud Studio Mixer with shared Reverb and Delay returns and per-track sends"></a>
  <a href="assets/pressure-one/cloud-suno.png"><img src="assets/pressure-one/cloud-suno.png" width="49%" alt="Cloud Studio Suno library browser and floating Pressure Agent prompt"></a>
</p>

### Connecting other music tools

You can open, edit and export local projects without a Pressure One account. Export remains free offline. An optional email account adds cloud projects. Its hosted service is developed separately and is not part of this repository. Connected services still use their own sign-in.

- [Splice](pressure-runtime/splice.md) — Open **Browser → Splice** to search, preview and drag downloaded samples into a project. It looks in the usual places on Windows, macOS and Linux, or you choose the folder, and it lists what to install. Catalogue search, downloads and licensing stay in Splice.
- [Ableton Live](pressure-runtime/ableton/README.md) — Import rendered audio or MIDI and scan compatible third-party plug-ins installed on this computer. Live devices stay in Live. The Windows bridge check reports whether a local Live MCP listener is available. It cannot control Live or stream audio.

### Next on the roadmap

1. **Mastering devices.** Qualify the new inserts against independent meters, check delay compensation on real sessions and measure CPU use across buffer sizes.
2. **Release checks.** Visually check RGB clips across zoom and display scales, and verify SoundCloud sign-in and a private upload with approved audio.
3. **Cloud access.** Verify signup, sign-in and project recovery on physical phones and tablets, and check saved master playback on each device. Desktop export stays free offline.
4. **Signed installers.** Build and test on clean Linux and macOS systems, verify signatures and complete macOS notarization. Current downloads are unsigned on Windows and Linux, and ad hoc signed on macOS.

## Writing and Suno capabilities

In **Create**, switch between Simple and Advanced to edit lyrics, styles and influence. **Visuals** uses the provider catalog for image and video settings. Review the draft and approve the price separately. Live generation still needs verification.

Use the [Pressure writing skill](skills/pressure-writing/SKILL.md) for original lyric and style drafts. The worker supports Codex, Claude Code and OpenRouter, including custom OpenRouter model IDs. Review the brief before sending it. Text generation uses the selected writing provider and does not create a Suno song.

The [Suno capability matrix](pressure-runtime/suno-capabilities.md) distinguishes supported worker operations from controls available in the editor. An existing song can supply analysis and answers to specific questions. Sounds can generate short loops with tempo and key guidance on eligible plans. This does not reproduce Studio’s timeline-aware single-stem generation.

## From Suno to an editable arrangement

Open **Create** and choose **Suno** in the browser to find an existing take. Use **Load more** to reach older songs. In [Cloud Studio](https://mobile.pressureone.app/), use **Load more songs** or **Search more Suno songs** while searching. **Use in Create** copies song details into a draft. **Add to Arrange** needs an authorized audio file. If Suno asks for a download credit, you can import a copy you already have instead. You can also start with a folder of local WAVs. Each stem gets its own track, so you can move a bass pickup, mute a drum fill or keep the original vocal.

![Create with a song draft, style controls and the clip launcher](assets/pressure-one/night-create.png)

**Working with local samples?** Press `Ctrl+Alt+B` to switch views. Wave shows audio shapes and MIDI notes. Image uses embedded or folder artwork when available.

<p>
  <a href="assets/pressure-one/night-wave.png"><img src="assets/pressure-one/night-wave.png" width="31%" alt="Wave view with drum transients and a MIDI note preview"></a>
  <a href="assets/pressure-one/night-artwork.png"><img src="assets/pressure-one/night-artwork.png" width="53%" alt="Image view with local cover art and fallback previews"></a>
</p>

For *Sunshine Motel*, we used an existing Suno export and verified all 12 WAVs against Take 1 in the original ZIP. The agent removed the stereo guide before loading the stems. The video uses no new generation or paid split. Online generation, stem access and downloads depend on your provider account and may use credits.

### Keep the kick intact

Tempo and downbeat position are separate decisions. Select the drum stem, open **Beat grid**, choose the bar and press **Check attacks**. Check the bass too. A pickup can start before the kick.

In this session, the kick landed about **67 ms late** at bar nine. Codex moved all twelve stems together, checked the attack again, then cut the drums and bass at different points. The four green clips below are copies of one vocal slice. Drag any one of them to change the rhythm.

![Four green vocal chops in the live arrangement and the ten volume points sent by Codex](assets/pressure-one/codex.png)

## MCP first, in the same project

Pressure exposes the open session through the **Model Context Protocol (MCP)**. An approved agent can read clip IDs, change real tracks and check the result. You can follow along in the editor, take over by hand or undo an edit. No mouse coordinates or screen scraping are needed to control the DAW.

| What you ask for | What the agent uses |
| --- | --- |
| “Find my song and load the stems.” | `studio.browser.open` searches Suno. `clip.addFiles` puts prepared files on separate tracks. |
| “Check the drop before cutting.” | `clip.beatGrid` reports attacks and candidate split points. `studio.ruler` previews grid placement. |
| “Chop that vocal and fade the repeats.” | `clip.split`, `clip.duplicate` and `automation.addPoint` create editable clips and a volume envelope. |
| “Let me hear the master at the same level.” | `device.add` and `device.setParam` build the chain. `project_render` exports WAVs. `studio.masterLoad` and `studio.masterControl` compare them. |

### Connect an agent

**Let setup do it.** The [setup guide](docs/guide/setup.md#connect-an-agent-yourself) connects Claude Code and Codex with one command, shows its plan first and can undo it. Your own entries stay as they are.

**Inside Pressure**, turn on **AI agents edit projects** under **Options → Settings → Agents and updates** and open **Agents**. Choose Codex, Claude Code or OpenRouter. Read what the task will share, approve the scope and review the result. Codex and Claude Code need their own installed, signed-in clients. OpenRouter needs a key. Make one only for Pressure One, with a [small spending limit and an expiry](docs/guide/setup.md#openrouter). Local analysis and sharing audio are separate choices.

![Agents with a bass-level request, approval controls, track levels and mix review](assets/pressure-one/night-agents.png)

*Native UI preview with simulated provider status. In your own session, right-click a track or clip to focus a request before granting access.*

**In another MCP client**, register the bundled CLI as a stdio server. Use its full path. For clients that accept JSON, an example is below.

```json
{
  "mcpServers": {
    "pressure_live": {
      "command": "C:\\Pressure\\suhina-cli.exe",
      "args": ["mcp", "--attach"]
    }
  }
}
```

Open the editor and review the connection prompt. Start with a read-only request.

> List my open projects. Confirm the active project ID and file path. Find the drum and bass clips and report the earliest attack near bar nine. Make no changes.

The client can use `command_list` to discover supported commands and `command_run` to call them. Check `project.list` and `project.info` first, then use the verified project ID and the clip IDs from `project.clips`. In 4/4, bar nine begins at beat 32. Recheck the target after changing tabs or restarting the editor.

[Runtime and provider setup](pressure-runtime/README.md) · [Command reference](docs/commands.md) · [Mixer review and undo](docs/spec/pressure.md)

## Judge the master by ear

The *Sunshine Motel* chain uses the built-in **EQ → Utility → Multiband → Limiter**. It keeps the low end mono below 115 Hz and widens the rest. You can also load compatible plug-ins such as Ozone if you own and install them separately.

![Mastering with the signal chain, multiband controls and meter validation](assets/pressure-one/night-master.png)

The screenshot shows a sample project. The measurements below come from the original *Sunshine Motel* renders.

| Full render | Integrated loudness | True peak |
| --- | ---: | ---: |
| A · Edited mix | −19.99 LUFS | −6.82 dBTP |
| B · Built-in master | −13.65 LUFS | −1.45 dBTP |

The master was **6.33 dB louder**. Pressure turned it down for playback and compensated for 489 frames of delay (10.2 ms at 48 kHz). Listen to the snare and the width of the vocal at the switch. The exported master keeps its original level.

*Measurement provenance: ITU-R BS.1770-4 / EBU R128 integrated loudness and true peak measured over the full 48 kHz rendered WAVs from the Windows x64 beta 1 build; the 6.33 dB delta uses unrounded LUFS values (`−13.65 − (−19.99) = 6.34` when rounded to two decimals).*

## Build the fork

Build from the [pressure branch](https://github.com/InTheta/pressure-one-studio/tree/pressure) for the latest merged features. Install the [platform dependencies](#building) listed below. The Windows companion setup is in the [runtime guide](pressure-runtime/README.md).

```sh
cargo build --locked -p suhina -p suhina-cli -p suhina-plugin-host -p suhina-lua-runner
cargo build --locked --manifest-path pressure-runtime/Cargo.toml
```

Pressure One builds on Suhina’s clip launcher, arrangement, audio engine and MCP support. The fork adds the Studio workspaces, provider integrations, scoped agent tasks and mastering comparisons shown here. Upstream installers do not include the fork’s features.

Software licensed under GPL-3.0-or-later · [License](LICENSE) · [Notices](NOTICE) · [Credits](ATTRIBUTION.md)

---

<details>
<summary><strong>Upstream Suhina README</strong> · Features, platform dependencies and contributor guides</summary>

The theme gallery and custom theme imports described below are available in upstream Suhina only. Pressure One offers **Follow system**, **Light** and **Dark** under **Settings → Appearance → Color mode**.

## Upstream Suhina

<h1 align="center">
  <a href="https://suhina.org"><img width="520" alt="Suhina" src="https://github.com/user-attachments/assets/7efa72b4-fba5-42f3-9503-0ea9f4e864f6"></a>
</h1>

<p align="center">
  <b>A free, open-source, clip-launching DAW in pure Rust, comparable in workflow to Ableton Live.</b><br>
  For Windows, macOS and Linux.
</p>

<p align="center">
  Launch clips, arrange the song, edit notes, automation and audio, and find samples by how they sound.<br>
  Built-in instruments and effects, sandboxed CLAP, VST3 and VST2 plug-ins, CSS themes and an AI agent over MCP.
</p>

<p align="center">
  <b>Opens your Ableton Live (<code>.als</code>) and FL Studio (<code>.flp</code>) projects.</b>
</p>

<p align="center">
  <a href="https://github.com/suhina-daw/suhina-daw/actions/workflows/ci.yml?query=branch%3Anext"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/suhina-daw/suhina-daw/ci.yml?branch=next&event=push&label=CI"></a>
  <a href="https://suhina.org/#download"><img alt="Download the nightly" src="https://img.shields.io/badge/download-nightly-orange"></a>
  <a href="LICENSE"><img alt="License GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-blue"></a>
  <img alt="Rust 1.95 or newer" src="https://img.shields.io/badge/rust-1.95%2B-orange?logo=rust">
  <img alt="Pre-alpha" src="https://img.shields.io/badge/status-pre--alpha-red">
</p>

<p align="center">
  <a href="https://suhina.org"><img alt="Website" src="https://img.shields.io/badge/website-suhina.org-2ea44f"></a>
  <a href="https://discord.gg/rgwp4DDNsU"><img alt="Discord" src="https://img.shields.io/discord/1558859596783689758?label=Discord&logo=discord&logoColor=white&color=5865F2"></a>
  <a href="https://www.reddit.com/r/suhina/"><img alt="r/suhina on Reddit" src="https://img.shields.io/badge/reddit-r%2Fsuhina-FF4500?logo=reddit&logoColor=white"></a>
</p>

<p align="center">
  <a href="https://www.opensourcealternatives.to"><img src="https://www.opensourcealternatives.to/badge-osa.svg" alt="As seen on Open Source Alternatives"></a>
</p>

<p align="center">
  <a href="https://suhina.org">Website</a> •
  <a href="https://suhina.org/guide/">Guide</a> •
  <a href="#downloads">Download</a> •
  <a href="#features">Features</a> •
  <a href="#building">Build from source</a> •
  <a href="docs/architecture.md">Architecture</a> •
  <a href="ROADMAP.md">Roadmap</a> •
  <a href="#contributing">Contributing</a>
</p>

![Suhina's Arrangement: a song of seventeen tracks in colored groups, with its MIDI and audio clips along the timeline](docs/screenshots/arrangement.webp)

<table>
  <tr>
    <td><img src="https://suhina.org/assets/product/suhina-launcher.webp" alt="Suhina Launcher: columns of MIDI and audio clips above a mixer whose tracks hold a plug-in synth, a compressor, EQs and multiband effects"></td>
    <td><img src="https://suhina.org/assets/product/suhina-arrangement.webp" alt="Suhina Arrangement: lead, bass and drum clips along a timeline, with grouped tracks of plug-in synths in the track headers"></td>
  </tr>
  <tr>
    <td align="center">Launch clips and scenes in the Launcher</td>
    <td align="center">Lay out the song in the Arrangement</td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/launcher-light.webp" alt="Suhina's Launcher in a light theme: MIDI and audio tracks with their clip slots above the mixer, and return tracks on the right"></td>
    <td><img src="docs/screenshots/settings-themes.webp" alt="Suhina's Settings at Themes: the current theme with its color variants, and the built-in themes to choose from"></td>
  </tr>
  <tr>
    <td align="center">The Launcher in a light theme</td>
    <td align="center">Choose a theme and its variant in Settings</td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/plugin-manager.webp" alt="Suhina's Plug-in manager: scanned plug-ins filtered by type, format and vendor, each with its version and status"></td>
    <td><img src="docs/screenshots/missing-files.webp" alt="Suhina's Missing files window: the samples a project could not find, with a folder to search and a button to locate each one"></td>
  </tr>
  <tr>
    <td align="center">Scan, filter and enable plug-ins in the Plug-in manager</td>
    <td align="center">Find and relink a project's missing samples</td>
  </tr>
</table>

## Status

<p align="center">
  <a href="https://github.com/suhina-daw/suhina-status">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/suhina-daw/suhina-status/main/status-dark.svg">
      <img width="680" alt="Suhina by area: how many features are done, in progress and planned, with the open bugs" src="https://raw.githubusercontent.com/suhina-daw/suhina-status/main/status.svg">
    </picture>
  </a>
</p>

How much of each area of Suhina works today. A box's size is its number of features, its fill the
share done; the red number is the area's open bugs. The maintainers count it from their feature
list and a bot redraws it every day ([suhina-status](https://github.com/suhina-daw/suhina-status)).
What comes next, and in what order: [`ROADMAP.md`](ROADMAP.md) and
[ADR 0016](docs/decisions/0016-scope.md).

> **Note:** Suhina is pre-alpha. Expect unfinished workflows, changing behavior and bugs, and
> work on copies of your projects: the nightly builds are development builds, not a stable release.

## Features

- **Launcher and Arrangement.** Launch clips and scenes with quantization and follow actions, and
  lay out the song on a timeline; both are views of the same project. Several projects open in
  tabs at once.
- **Editing.** A piano roll with scales, chords and quantize; automation lanes under each track;
  take lanes and comping for recorded audio; real-time time-stretching that follows warp markers and
  the song's tempo.
- **Instruments and effects.** FM Synth (six operators, reads DX7 voices), Subtractive (two
  oscillators, sub oscillator, 24 dB low-pass, two LFOs, envelopes, modulation matrix and MPE), Drum Synth (one-shot Kick, Snare, Hi-hat, Clap, Tom and Cymbal voices), Violin, Viola, Cello and Double Bass (bowed-string instruments powered by the vendored Spectral FFT engine, with always-on simple four-voice polyphony, sounding point, bow noise, vibrato, articulation, harmonics, mute, expression and room/finish), Sampler (sample, slice
  and grain playback), EQ, Compressor, Bus Compressor, Drum Enhancer, Multiband, Limiter, Delay,
  Reverb, Saturator, Overdrive, Vinyl Distortion, Lion (three shaper-and-filter stages in seven
  routings, tilt tone with color compensation, feedback, modulation matrix and compressor), DJ EQ,
  Auto Pan, Utility, LFO with up to eight parameter mappings, NAM Amp Modeler, NAM Cab Loader and
  the Pitch MIDI effect. Every change to a control is one undo step, and automation can take it
  over.
- **Plug-ins.** CLAP, VST3 and VST2 instruments and effects run in a plug-in host process of their
  own: a plug-in that crashes or hangs never takes the project down. Experimental ARA support.
- **Sample map.** Your sample library laid out by sound, as a cloud or a grid: similar sounds
  become neighbors, and one good find leads to the next.
- **Themes in CSS.** The whole look is a theme in CSS with SVG and PNG artwork. Change a built-in
  theme's settings, rearrange the toolbar, or write your own and share it as one
  `.theme.suhina` file.
- **Agents and the command line.** Every action is a command with an id; the app, `suhina-cli` and
  an AI agent over MCP run the same ones, with one undo history. Agent access is off until you
  enable it.
- **Real-time engine.** The audio thread never allocates, locks or touches the disk; offline
  rendering runs the same engine code. Drawn with egui and played through cpal.
- **Your projects, not locked in.** Open Ableton Live (`.als`), FL Studio (`.flp`) and DAWproject
  (`.dawproject`) projects, bring in audio and MIDI, and save in Suhina's own format or as a
  DAWproject copy. FL Studio import brings patterns, samplers, audio clips, plug-ins with their
  state, mixer routing and automation; both importers name what they could not bring in.
- **Your own devices.** Build audio effects, MIDI effects and instruments with the Rust device SDK
  and share each as a single `.sd` file ([Device SDK](#device-sdk)).

Suhina is an independent clean-room project. It is not affiliated with, sponsored by or
endorsed by Ableton AG, Image-Line or any other company named here. Ableton and Live are trademarks of Ableton AG. FL Studio is a trademark of Image-Line Software. VST is a registered trademark and ASIO a
trademark of Steinberg Media Technologies GmbH. DX7 is a trademark of Yamaha Corporation. Stems
and NKS are trademarks of Native Instruments. Other product names are trademarks of their
owners. They are named only to describe file compatibility and comparable workflows. Suhina contains no code or content from Ableton
or Image-Line products; see [`CONTRIBUTING.md`](CONTRIBUTING.md) › Clean-room.

## Goals

- A real-time audio engine that never glitches, with offline rendering on the same code path.
- Session-style clip launching with quantisation, plus a linear arrangement.
- Reading `.als` and `.flp` projects you made yourself, and reading and writing DAWproject, so
  projects are not locked to one program.
- CLAP and VST3 plug-in hosting, sandboxed outside Suhina's process: a crashing plug-in never takes the project down.
- Every action available headlessly: CLI and MCP for automation and agents.

## Downloads

Download the latest build for Windows, macOS or Linux from [suhina.org](https://suhina.org/#download).
It is the **nightly**: a build of `main` made every night, not a
release, so expect unfinished parts and bugs
([nightly downloads](https://github.com/suhina-daw/suhina-daw/releases/tag/nightly)).
It and tagged versions hold the desktop app `suhina`, the command-line tool `suhina-cli` and the
plug-in host `suhina-plugin-host`, for Linux (x86_64), Windows (x64) and macOS (universal). The
host is the process plug-ins run in: keep the three in one folder. On macOS the package holds
`Suhina.app`, which you can drag to Applications; the other two are inside it. Tell us what works and what breaks
on [Discord](https://discord.gg/rgwp4DDNsU) or in the
[issues](https://github.com/suhina-daw/suhina-daw/issues). The binaries are not signed yet,
so macOS and Windows warn before running them. On Linux they need the ALSA library (`libasound2`).
Each platform also has installers beside the packages: `suhina-…-windows-x86_64-setup.exe`
(for you alone with no administrator rights, or for all users in Program Files), `Suhina-…-macos-universal.dmg` (drag Suhina to
Applications), and for Linux `suhina_…_amd64.deb` (`sudo apt install ./suhina_…_amd64.deb`),
`Suhina-…-x86_64.AppImage` (make it executable and run it) and `Suhina-…-x86_64.flatpak`
(`flatpak install ./Suhina-…-x86_64.flatpak`). Installed from the setup, the disk image, the deb
or the Flatpak, Suhina opens `.suhina` projects, which show its icon
([ADR 0042](docs/decisions/0042-installers.md)); the AppImage registers nothing on the computer.
The setup, the disk image and the AppImage are updated by Suhina itself; a newer deb or Flatpak is
downloaded and installed the same way as the first.
You download a nightly from GitHub only once: after that Suhina checks at each start whether a
newer nightly is out and says so, *New nightly available*, in a line on the start panel or a bar
over the open project (not a pop-up). Nothing is installed until you press **Download update
now**, which puts the new build in place of the running one and offers to restart Suhina
([`docs/spec/updates.md`](docs/spec/updates.md)).
How a release is made: [`docs/releasing.md`](docs/releasing.md).

## Try it

```sh
# Open a Live Set in the desktop app and launch its clips and scenes with the mouse; the
# helpers it starts are built first: the plug-in host (scan in Settings › Plug-ins) and the
# Lua runner a surface program's script runs in, such as a MIDI controller's
cargo build --release -p suhina-plugin-host -p suhina-lua-runner
cargo run --release -p suhina -- path/to/set.als

# Play a Live Set on the default audio device (release builds play heavy sets smoothly)
cargo run --release -p suhina-cli -- play path/to/set.als

# Play one launcher scene instead of the arrangement
cargo run --release -p suhina-cli -- play path/to/set.als --scene 2

# Launch clips and scenes by typing commands (see below)
cargo run --release -p suhina-cli -- play path/to/set.als --launcher

# Render to a 32-bit float WAV
cargo run --release -p suhina-cli -- render path/to/set.als -o out.wav

# Play every MIDI track on the built-in FM synth, with voice 3 of a DX7 bank (.syx)
cargo run --release -p suhina-cli -- play --demo --fm --voices path/to/bank.syx --voice 3

# List the voices in a DX7 voice or bank file
cargo run --release -p suhina-cli -- fm-synth voices path/to/bank.syx

# Serve the Model Context Protocol for agents (see docs/mcp.md)
cargo run --release -p suhina-cli -- mcp --read-root path/to/projects --write-root path/to/renders
```

`--demo` instead of a file uses a small built-in project. `--fm` works with `play` and `render`,
for the demo or any set; without `--voices` the synth plays its initial voice, a plain sine.

With `--launcher` the set starts stopped and Suhina reads one command per line:

| Type | Does |
|---|---|
| `scene 2` | launch scene 2 |
| `clip Bass 1` | launch the clip of track *Bass* in scene 1 |
| `stop Bass`, `stopall` | stop one track, or every track |
| `play`, `stop` | start or stop the transport |
| `stop here` | stop the transport and stay where it stopped |
| `pos 16` | move the song position to beat 16 |
| `quant 1/4` | launch quantisation: `none`, `8 bars` … `1 bar`, or a note value from `1/2` to `1/32`, `T` for triplets (`1/8T`) |
| `back` | return every track to the arrangement |
| `state` (or `s`), `grid` | what is playing and queued; the scenes and clips |
| `metronome on`, `metronome on -12`, `metronome off` (or `click …`) | a click on every beat, higher on the bar; level in dB (−6 by default) |
| `tempo 100`, `vol Bass -6`, `mute Bass`, `unmute Bass` | edits, heard while playing |
| `undo`, `redo` | undo or redo the last edit |
| `track.setMute {"tracks": [1], "mute": true}` | any command by id, with JSON parameters |
| `help` (or `?`), `quit` (or `exit`) | |

## Building

Linux builds talk to the sound card through ALSA, so its development files and `pkg-config`
must be installed before building (a running PulseAudio or PipeWire server is reached over its own
protocol, which needs nothing more):

| Distribution family | Packages |
|---|---|
| Debian, Ubuntu, Mint | `libasound2-dev pkg-config` |
| Fedora, RHEL | `alsa-lib-devel pkgconf-pkg-config` |
| Arch, Manjaro, EndeavourOS | `alsa-lib pkgconf` |

Building the whole workspace also builds `suhina-plugin-host`, the program the desktop app
runs plug-ins in, and `suhina-lua-runner`, the program a surface program's Lua script runs in;
both have to sit next to `suhina`:

```sh
cargo build --release
cargo test --workspace
```

### When a build cannot write files (Windows)

Every build is a new, unsigned program, and security software that judges programs by reputation
may stop it from writing: Suhina then says "writing was denied" when it saves its settings, and
tests fail with "Access is denied" (os error 5) in `%APPDATA%` or `%TEMP%`. Exclude the `target`
folder (or Cargo's `target-dir`) from scanning in the security software, or allow the programs in
it. In Windows Security that is *Virus & threat protection › Manage settings › Exclusions*, and
*Ransomware protection › Allow an app through Controlled folder access* when that is on.

When only programs started from one folder are denied, look at that folder's integrity label:
`icacls <folder>` lists `Mandatory Label\Low Mandatory Level` when another tool's sandbox left
one, and every program built inside it then runs at low integrity and cannot write to the user's
folders. Build into a folder without the label (Cargo's `build.target-dir` outside it).

### ASIO on Windows

Windows release, nightly and test packages include ASIO: in Settings › Audio, choose **ASIO**
under **Driver**, then an installed driver under **Device**. WASAPI remains available.
ASIO drivers are installed separately; the package does not install a driver.

A default local Windows build plays through WASAPI (shared, or exclusive when chosen in Settings ›
Audio). ASIO, which talks to an audio interface's own driver, is a Cargo feature, because
building it compiles the Steinberg ASIO SDK with the C++ compiler and generates its bindings with
bindgen, which needs libclang:

1. Install LLVM (for libclang), for example `winget install LLVM.LLVM`, and set
   `LIBCLANG_PATH` to its `bin` folder (`C:\Program Files\LLVM\bin`) if the build does not
   find it.
2. Build with the feature:

```sh
cargo build --release -p suhina -p suhina-cli -p suhina-plugin-host -p suhina-lua-runner --features suhina/asio,suhina-cli/asio
```

The SDK's host files are in [`third_party/asiosdk`](third_party/asiosdk/VENDORED.md), used under
the GPL-3.0 that Steinberg offers it under since October 2025, and `.cargo/config.toml` points the
build at them (`CPAL_ASIO_DIR`); nothing is downloaded. The SDK is GPL-3.0 only, so a build with
`asio` is distributed under the GPL-3.0; Suhina's own code stays GPL-3.0-or-later. "ASIO" is a
trademark of Steinberg Media Technologies GmbH.

## Contributing

Everything that is planned or being worked on is on the board,
[**Suhina** (GitHub project)](https://github.com/orgs/suhina-daw/projects/1), and every item there
is an [issue](https://github.com/suhina-daw/suhina-daw/issues) in this repository. To start:

1. **Read the rules once:** [`CONTRIBUTING.md`](CONTRIBUTING.md) (clean-room, licences, sign-off)
   and [`AGENTS.md`](AGENTS.md) (golden rules, what to run before you finish, where to read more). They
   apply to people and to AI agents alike.
2. **Pick an issue** on the board in *Backlog* or *Ready* with no open pull request for it; the
   [`good first issue`](https://github.com/suhina-daw/suhina-daw/labels/good%20first%20issue) and
   [`help wanted`](https://github.com/suhina-daw/suhina-daw/labels/help%20wanted) labels mark good
   places to begin. Say in the issue that you take it, with a short plan.
3. **Find the documents for it** with `python scripts/docs.py find WORDS` (by what you are about
   to do) or `python scripts/docs.py covers PATH` (by the code you change), and read [`docs/architecture.md`](docs/architecture.md) to see where
   the code goes.
4. **Build and test** as [Building](#building) shows; before the pull request run `cargo fmt --all`,
   `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and
   `python scripts/docs.py check`.
5. **Open a pull request** that says `Closes #<issue>` and fills in the template.

Something missing or a bug? Open an issue with one of the forms, or ask on
[Discord](https://discord.gg/rgwp4DDNsU).

## Device SDK

Community audio effects, MIDI effects and monophonic instruments can be authored with the Rust
device SDK and shared as one `.sd` file, then added to a track. Version 3 can preserve node positions,
port anchors and wire routes for a future visual editor. See the [authoring guide](docs/device-sdk.md) and
[node reference](docs/spec/sdk-nodes.md), including node discovery for AI agents.

Rust authors can use checked graph handles and standard panel-control constructors to reduce
manual wiring and repeated UI setup ([SDK authoring guide](docs/device-sdk.md#checked-rust-authoring)).

SDK effect panels can include custom vector controls, XY pads, gradients and embedded PNG/JPEG
icons, photos and repeating backgrounds. Artwork and bindings travel inside the single `.sd`;
see the [custom panel guide](docs/device-sdk.md#custom-panels-images-and-controls).

The Rust SDK also offers prepared sample resources, private polyphonic voice/grain graphs,
slicing, native stretch and editable sampler/granular templates. Run the
[`sampler_composition` example](crates/device-sdk/examples/sampler_composition.rs) to save and
render loop, reverse, slice, granular and tempo graphs using one shared resident sample.

## Documentation

| | |
|---|---|
| [`docs/INDEX.md`](docs/INDEX.md) | Every document, what it is for, and the code it describes |
| [`docs/commands.md`](docs/commands.md) | Every command the CLI, MCP server and UI run, with its parameters |
| [`ROADMAP.md`](ROADMAP.md) | Milestones, what works now, what is next |
| [`AGENTS.md`](AGENTS.md) | Rules for contributors and agents, and where to read more |
| [`docs/architecture.md`](docs/architecture.md) | How the parts fit: layers, data flow, threads, commands, where new code goes |
| [`CONTRIBUTING.md`](CONTRIBUTING.md) | Clean-room rules, licences, sign-off (DCO), AI-assisted contributions |
| [`IP.md`](IP.md) | Reporting a rights or clean-room problem, and how material is removed |
| [`docs/decisions/`](docs/decisions/) | Architecture decisions: the model, commands, time-stretching, devices, plug-in hosting, project files and more |
| [`docs/spec/`](docs/spec/) | Clean-room specs: file formats (Live Sets, stems, NKS, DX7 voices, `.suhina`) and behaviour (clip launching, editing, the browser, the views) |
| [`docs/mcp.md`](docs/mcp.md) | The MCP server: tools, file roots, errors |
| [`docs/shortcuts.md`](docs/shortcuts.md) | Keyboard shortcuts in the desktop app, and how to change them |
| [`docs/releasing.md`](docs/releasing.md) | How a release is built and published |

## License

Suhina is free software, licensed under the [GNU General Public License v3.0 or later](LICENSE).
Contributions are licensed the same way.

</details>
