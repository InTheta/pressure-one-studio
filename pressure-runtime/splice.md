# Splice in Pressure One

Open the **Browser** and choose **Splice** in the sidebar, under Studio. It works on Windows, macOS and Linux with the files, apps and plug-ins on this computer. We found no public API or URL scheme for other DAWs in Splice's documentation, so catalog search, downloads, licensing and sign-in stay in Splice. Nothing here reads your account, Splice's logs or its sample database.

## What to install

| Part | Needed? | Where |
| --- | --- | --- |
| Splice desktop app | Yes, to search, license and download samples | [splice.com/download](https://splice.com/download) |
| Splice INSTRUMENT | Optional plug-in. Close Pressure One, install the VST3, then scan | [splice.com/instrument](https://splice.com/instrument) |
| Splice Bridge | Optional plug-in for catalog previews in the project's tempo and key | [In the desktop app, under Apps & Plug-ins](https://support.splice.com/en/articles/8652856-how-do-i-install-splice-bridge) |
| Splice Create | Optional separate app. Its exports can be browsed here | [splice.com/create](https://splice.com/create) |

**What to install** in the Splice panel shows the same list with what was found, and so does **Setup guide → Connections → Splice**. Pressure One needs no Splice key or helper. Splice lists Windows and macOS for its apps. On Linux, download sounds from the website or copy a Splice folder over, then choose that folder.

## Browse downloaded samples

The first time, choose **Add samples to Browser**. After that, **Splice** opens straight on your samples. Search by name, preview, see the waveform, and drag a sample into the project, as with any folder. New downloads appear as Splice saves them. All of it works offline.

A folder with no samples in it yet says so. Download one in Splice and it appears.

**Choose folder…** uses any other folder instead, and is remembered.

## Where it looks

1. The `splice_folder` preference of the desktop app, when there is one identifiable profile. This is an observed layout, not a supported API, and on macOS its place is a guess. Ambiguous, malformed or oversized settings and network paths are skipped.
2. A **Splice** folder with **Samples** or **sounds** in it, in Documents, the home folder, their OneDrive copies on Windows, and Music.
3. Ableton Live's own Splice downloads, in its User Library.
4. A **Splice** folder at the top of another drive, or one folder down. Drives are C to Z on Windows, `/Volumes` on macOS, and `/mnt`, `/media` and `/run/media` on Linux.

The first of these with a sample in it is used, so an empty default does not hide a library on another drive. When the preference names a folder that cannot be read, the panel names it. Reconnect the drive, or see [Splice folder preferences](https://support.splice.com/en/articles/8652662-where-is-my-splice-folder).

## Apps, exports and plug-ins

- **Open Splice** and **Open Splice Create** appear when the app is in its usual place: the packaged desktop app and Create's own folder on Windows, Applications on macOS.
- **Create exports** appears once **Splice Create Exports** is in your Music folder, where [Create saves WAV and MP3 exports](https://support.splice.com/en/articles/17907699-how-do-i-export-music-from-create) by default. Create is not a plug-in, and its projects do not open here.
- **Scan for Splice plug-ins** appears when INSTRUMENT or Bridge is on the disk but not in the plug-in list. It reads every new plug-in. Scanned ones get an **Add** button, which uses a new track. If one stays away, check Settings › Plug-ins. Finding or scanning a plug-in does not prove that it is licensed. Splice does not list Pressure One among the DAWs it tests Bridge with.
