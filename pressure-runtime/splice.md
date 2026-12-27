# Splice in Pressure One

Pressure One works with the files, apps and plug-ins Splice has put on this computer. We found no public API or URL scheme for other DAWs in Splice's documentation, so catalog search, downloads, licensing and sign-in stay in Splice. Nothing here reads your account, Splice's logs or its sample database.

## Browse downloaded samples

In the native browser open **Collections** and choose **Splice…**. The panel shows the samples folder it found.

- **Add samples to Browser** lists that folder in the Browser and opens it. From then on the button says **Browse samples**.
- The folder behaves like any other in the Browser. Search by name, preview, see the waveform, and drag a sample into the project.
- New downloads appear as Splice saves them. Search, preview and drag work offline.
- **Choose folder…** adds another folder of samples, such as one on an external drive. The Browser remembers it.

On Windows, discovery reads the `splice_folder` preference of the desktop app when there is one identifiable profile. This is an observed settings layout, not a supported API. Ambiguous profiles, malformed or oversized settings and network paths are skipped. It looks for **Samples** or **sounds** below that folder, then below **Documents/Splice** and **Splice** in the home folder.

If the preference names a folder that cannot be read, the panel says so and names it. Reconnect the drive, or see [Splice folder preferences](https://support.splice.com/en/articles/8652662-where-is-my-splice-folder).

## Open the apps

**Open Splice** and **Open Splice Create** start the installed Windows apps. Each button appears only when its app is found: the packaged desktop app through its own launcher, and Create in its default per-user folder. Other install locations are not detected.

## Bring in a Create export

[Create exports audio](https://support.splice.com/en/articles/17907699-how-do-i-export-music-from-create) as WAV or MP3 to **Splice Create Exports** in your Music folder unless you choose another. **Create exports** appears once that folder exists, and lists it in the Browser. A Music folder moved elsewhere is not followed: use **Choose folder…**. **Load tracks…** and **Load stems…** in Collections also take exports. Create is a standalone app, not a plug-in, and its projects do not open here.

## Play INSTRUMENT and use Bridge

Scanned plug-ins from Splice have an **Add** button, which puts the plug-in on a new track. When the INSTRUMENT VST3 is on disk but not in the plug-in list, **Scan for INSTRUMENT** reads new plug-ins. If it stays away, check Settings › Plug-ins. Finding the file does not prove that it scans, plays or is licensed. See the [INSTRUMENT FAQ](https://support.splice.com/en/articles/12277768-splice-instrument-faq).

[Splice Bridge](https://support.splice.com/en/articles/8652855-what-is-splice-bridge) is a separate VST3 that plays previews from the Splice desktop app through the DAW. It is offered once installed and scanned. Splice does not list Pressure One among the DAWs it tests.
