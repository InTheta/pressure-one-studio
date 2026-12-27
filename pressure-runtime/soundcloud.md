# Prepare a private SoundCloud track

This experimental workflow needs a matching editor and pressure-runtime. It is
absent from the Windows beta 2 download. The local tests exercise the callback
and upload body. Provider authentication and private track creation still need
an approved end-to-end test.

1. Register your own app using the [SoundCloud API guide](https://developers.soundcloud.com/docs/api/guide).
   Set the exact redirect URI to `http://127.0.0.1:49763/soundcloud`. If the
   provider rejects that loopback URI, stop here. Never put a shared client
   secret in a package.
2. Run `pressure-runtime soundcloud-setup` in a terminal and enter the client ID
   and secret at the hidden prompts. They are stored in the OS credential store
   under Pressure One / soundcloud-app. Remove that entry to forget the app.
3. Stop playback and recording. In Mastering, choose **Prepare SoundCloud draft**.
   This renders the arrangement locally at 48 kHz, measures it and retains the
   snapshot in memory. Warnings, render misses or a WAV over 400 MB block the
   flow. After changes, prepare a new snapshot. Clear discards the measurement.
4. Choose **Sign in to SoundCloud**. The worker opens a browser through the
   editor and listens on IPv4 loopback for up to three minutes. It uses OAuth
   with PKCE and checks the returned state. The access token stays in the
   worker for this request only.
5. Check the account handle and that you have rights to the recording.
   **Cancel upload** sends no audio. **Upload private track** sends the
   prepared samples as a float WAV with a generic filename and the title
   *Pressure One draft*. This creates a private track on SoundCloud, which
   is separate from a local draft. There is no public sharing option.

Once confirmed, closing the panel cannot recall an upload. If confirmation
fails, check the account before trying again. The worker never retries an
upload automatically. Revoke the grant in SoundCloud when you no longer need it.
