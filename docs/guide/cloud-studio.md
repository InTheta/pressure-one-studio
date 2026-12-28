---
description: Pressure One Cloud Studio (mobile.pressureone.app) guide covering the integrated timeline, Main waveform, Pattern MIDI editor, Returns, Pressure Agent, Suno access, and live versus pending status
read_when: Cloud Studio, mobile.pressureone.app, cloud timeline, Main waveform, cloud MIDI, pattern editor, cloud returns, Pressure Agent, cloud Suno
type: howto
status: current
last_verified: 2026-12-28
covers:
  - site/mobile/app.mjs
  - accounts/mobile.mjs
---

# Cloud Studio (`mobile.pressureone.app`)

Cloud Studio is Pressure One's browser-based audio workspace for phones, tablets, and wide screens. It is a **live beta**: email-code sign-in, the integrated timeline, **Main** mix waveform, **Pattern** editor, mixer **Returns**, floating **Pressure Agent**, and local 48 kHz WAV export are live. Google sign-in is limited to designated testers, physical phone and tablet checks are pending, and **Cloud Mastering** / **Cloud WAV** native rendering (`PRESSURE_NATIVE_RENDER=1`) are available to eligible accounts.

The native desktop DAW remains independent and offline-capable (including desktop-only VST3/CLAP/VST2 plug-ins, instruments, automation, and **AirLift** / **BreakLab**).

*All screenshots below were captured from offline synthetic fixture harnesses with no real user accounts, private audio, or provider tokens.*

## Integrated timeline and Main waveform

![Cloud Studio timeline with bar/beat ruler, Main summed waveform, three tracks and mixer](../../assets/pressure-one/cloud-timeline.png)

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

## Pressure Agent and Suno access

![Cloud Studio Suno library browser and floating Pressure Agent prompt](../../assets/pressure-one/cloud-suno.png)

- **Floating Pressure Agent (`Preview locally`):** Run quick mix edits such as `"mute 2"`, `"track 1 80%"`, or `"split 4s"` free in the browser without a network model call.
- **Model-assisted drafts and edits:** Connect OpenRouter (session key or pasted API key), or use **Pair desktop** to route reviewed briefs to an existing desktop **Codex** or **Claude Code** CLI subscription.
- **Optional Suno connection:** Starts read-only (`Use in Create`). Explicit opt-in checkboxes are required for **Add to Arrange** (authorized audio only, stops without spending credits if locked) or **Get stems** / generation review.

Choose MP3 or WAV on the song or stem before importing. **Download file** saves a separate copy when the audio exceeds the mix limits. **Use in Create** fills the draft without adding audio to the timeline.

## Live vs pending

| Capability | Status | Notes |
| --- | --- | --- |
| Email-code sign-in, timeline, Main waveform, Pattern/MIDI, Returns, local 48 kHz WAV export | **Live beta** | Checked in Chromium with synthetic fixtures |
| Floating Pressure Agent (`Preview locally`), OpenRouter, desktop Codex/Claude Code pairing | **Live beta** | Local previews are free; OpenRouter/desktop CLI use your own credentials |
| Suno library browse, `Use in Create`, opt-in `Add to Arrange` / `Get stems` | **Live beta** | Requires explicit per-session opt-in; credit spending requires confirmation |
| Google sign-in | **Restricted** | Limited to designated testers |
| Physical iOS and Android phone/tablet QA | **Pending** | Desktop Chromium mobile emulation verified |
| Cloud Mastering (`FX` on Main, up to 12 native effects) & Cloud WAV native render | **Restricted beta** | Save the mix to preview Main effects, including AirLift FX. Local playback and local WAV include returns and omit Main effects. |
