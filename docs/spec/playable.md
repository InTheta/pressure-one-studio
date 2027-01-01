---
description: Optional placement recordings for portable playback of Smooth and High Quality clips
read_when: rendering a warped placement, reading playable.v1.json, serving direct stereo pages to the engine
type: spec
status: current
last_verified: 2027-01-01
covers:
  - crates/engine/src/playable.rs
  - crates/session/src/playable.rs
---

# Placement recordings, version 1

A recording is optional playback data for an immutable .p1copy. The archive and the project
inside it are unchanged. Save the archive first. Older readers ignore the sibling data. New
readers must accept an archive without it. An invalid or unknown manifest cannot replace an
original audio source.

## Layout

A directory contains playable.v1.json and individually decodable pages numbered 0.flac,
1.flac and so on in manifest traversal order, starting at zero across all placements. This
is an illustrative two-frame manifest with placeholder digests.

~~~json
{
  "version": 1,
  "archiveSha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
  "rate": 48000,
  "placements": [{
    "clip": 42,
    "lane": 0,
    "start": 96000,
    "frames": 2,
    "pages": [{
      "frames": 2,
      "bytes": 64,
      "scale": 1.0,
      "sha256": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
    }]
  }]
}
~~~

The manifest is UTF-8 JSON. Reject duplicate or unknown fields. SHA-256 strings are lowercase
hex of the complete archive or encoded page. Limit each file here to 4 MiB and the total
number of page references to 16384. Validate against the unedited archive before binding
to a revision. Clip is the stable arrangement placement ID. Lane is a zero-based index into
that clip's content lanes. This pair must be unique and refer to an eligible audio lane.
The archive hash binds the source, placement and tempo map together.

Start and frames are unsigned integer stereo frames, computed by rounding each endpoint
independently on the project's 48000 Hz clock. Each page is stereo FLAC, signed 24 bits,
48000 Hz. Pages cover the placement consecutively from local frame zero. All but the last
have 384000 frames. The last has 1 to 384000. Their sum must equal frames. Verify the encoded
length, SHA-256 and STREAMINFO before decoding. Bound decoded frames and check actual channel
count, sample rate and length. Multiply normalized samples by the page's finite scale (1 to
65536). The encoder divides by max(1, peak absolute sample) for that page without dither.

## Playback and edits

Capture the continuous desktop stretch voice or its native direct fallback, before clip
gain, envelope, fades, device chain and mixer. Include pitch, source loops and warp markers.
Do not reset the voice at page boundaries. Do not record ARA placements. This format contains
no device state. Playback reads integer frames at the render rate, then applies the current
clip envelope and fades once. Resample the mixed output if the device uses another rate.

Keep the source placement and the number of beats removed from its left edge in edit history.
Duplicate and move carry those values. A split's right child adds the cut distance. Trimming
changes the offset within the recorded interval. Infer no loop pass from a wrapped offset.
On every revision including undo, rebuild the playback bindings before swapping the graph.
Keep only intervals with unchanged audio source, stretch mode and parameters, pitch, loop,
markers and local tempo curve. A move across a tempo change may invalidate a recording.
Never silently restart the spectral processor or play an expired recording. Report
“Needs an update on your desktop” for that clip. Other valid clips remain playable.

The page provider prepares verified frames off the audio thread and implements FrameSource.
A recorded cut slices the existing sound. A new desktop stretch started at the cut may
produce a different phase history. Compare the whole unedited render with the saving
desktop, and edited cuts with the same desktop cutting its pre-gain audio. Require equal
length, zero shift, per-channel peak error at most 0.0001 and RMS error at most 0.00001.
