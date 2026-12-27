# Local Splice audio in Pressure One

## Browse a synced WAV

Open the takes browser and choose **Splice folder**. Open a pack and select a WAV to hear it. **Review for library** keeps that selection even after the preview ends. Check the file and collection name, then choose **Save to library** to copy the audio into the local library as a take. Cancel leaves the source and project untouched. Use the normal take placement controls to add the saved take to the arrangement.

On Windows, discovery checks the desktop client's local `splice_folder` preference when there is one identifiable profile. This is an observed settings layout, not a supported API. Discovery skips ambiguous profiles, malformed or oversized settings and UNC preferences. It looks for **Samples** or **sounds** under the configured folder, then tries **Documents/Splice** and **Splice** under the home directory. The button appears only when a sample directory exists. An empty folder can still appear.

If a pack is missing, use [Splice folder preferences](https://support.splice.com/en/articles/8652662-where-is-my-splice-folder) to locate the downloaded files. Return to takes and refresh to rediscover folders. **Load tracks…** also lets you pick a local file directly. Browsing never requests a download, account login or purchase.

## Bring in a Create export

In Create, [export audio](https://support.splice.com/en/articles/17907699-how-do-i-export-music-from-create) as WAV. Use **Load tracks…** for a mix or **Load stems…** for a set of tracks exported over the same range. Check Music / Splice Create Exports unless you selected another destination. The export carries audio only. Create sessions and instruments remain separate.

## Play INSTRUMENT

The browser reports a Windows x64 VST3 binary in the standard Splice bundle when present. Use the plug-in browser to scan and load it. File presence does not establish successful scanning, playback, installed presets or entitlement. The sample browser ignores the standalone application and AAX bundle. See the [INSTRUMENT FAQ](https://support.splice.com/en/articles/12277768-splice-instrument-faq).
