# Suno in the Pressure One worker

This is a worker contract, independent of which controls a particular editor build exposes. The matrix covers all 62 Suno MCP declarations inspected on 27 December 2026. Names use the connector's underscore spelling. The worker looks up the server's hyphenated names at runtime. This was an offline schema review with fixture tests. No live plan or generation was tested.

## Write lyrics in the desktop editor

In Suno Create, describe your song in Simple mode. Leave Instrumental off and choose **Write lyrics…**. Advanced opens with your description in the writing brief. You can change the brief before sending it. Returning to Simple keeps the description.

Choose Codex or Claude Code to use your local subscription client. If they are missing, choose **Find Codex and Claude**. For OpenRouter, choose **Set OpenRouter key…** and follow the link to create a key. Leave the model field empty for the worker default or enter a model ID such as `vendor/model`. OpenRouter bills separately.

Choose **Draft lyrics** with the writer you selected. Review the suggestion, then replace the lyrics or discard it. Generating a song in Suno is a separate action. Suno MCP provides lyric alignment for existing audio.

## From a track to a draft

1. Select a finished Suno library song. Read its analysis or ask one specific question about the groove, vocal rhythm or arrangement. Keep the returned listen ID for follow-up reads. A local track can inform a brief through manually supplied observations. The worker never attaches a local recording to a question.
2. Review the text to share. The native worker's `studio_writing` takes `brief` (1–2000 characters), `field` (lyrics, style or description), `provider` (Codex, Claude Code or OpenRouter) and explicit `accept_cost: true`. Each request can use the selected account's allowance or credits. Only the brief and writing instructions go to that provider. No automatic handoff of answers, aligned lyrics, project data or audio. CLI drafting uses an isolated temporary directory, no Pressure MCP session and the default CLI model. OpenRouter defaults to `qwen/qwen3.7-flash` and accepts a specific model ID up to 96 ASCII characters, including accessible fine-tunes. Availability and price depend on the provider. No automatic fallback.
3. Review the returned text. Use `generation_validate` or save a local draft. Neither submits. The sources MCP does not expose generation submission. A native job needs separate review, confirmation and one submission. Never retry an uncertain submission without checking history.

## Generation and editing

Simple uses `description`. For a sung change or arrangement edit, describe the desired change and supply the existing song ID in `reference_audio_ids`. Up to ten song IDs can guide Simple generation. This creates new songs and can spend credits. It does not overwrite the recording. There is no dedicated endpoint here for creating a synchronized instrument stem from a DAW timeline or Studio context. Separation extracts parts from existing audio.

Custom uses lyrics and optionally genre and production style. Instrumental creation can omit lyrics. Use `negative_style` to exclude styles. The worker accepts `controls.weirdness`, `controls.style_influence` and `controls.audio_influence` from 0 to 1, plus integer `controls.variety` from 0 to 4. Song duration is 15–360 seconds. Timing flags require a duration. Use one of `model` or `custom_model_id`. Suno custom models are separate from writing models. Existing voice, workspace and MIDI IDs are inputs only where supported. The worker supplies idempotency keys for generation and joins.

## Image and video requests

Use `suno_video_models` with `media_type` set to `image` or `video` (default).
Display the returned label and send the model ID. Use the task defaults and model-specific
choices from the catalog. Rates are informational. The worker never computes a price from them.

Both operations accept `suno.prompt`, optional `model` and `aspect`. Video can add
`duration_s`, `resolution`, `speed` (Turbo or, where offered, slower Standard),
and one of the following input modes.

- Supply `first_frame_asset_id` and optionally `last_frame_asset_id`.
- Supply an ordered array of `reference_asset_ids` within the model limit.
- Supply a ready clip's `continues_asset_id`.
- Omit all three for text to video.

Where the model accepts a song, `song_id` enables `song_start_s` and `lip_sync`.
Lip sync is a request, not a guarantee. Only existing provider IDs are accepted.
Neither create schema accepts a take count, local file or image output size.

Review `generation_quote` for the exact request. Pass its total as `video_credits`
for either operation. Submit checks account access, current model constraints and a
new dry run. A changed price or known shortfall blocks creation. The dry run cannot
guarantee that Suno accepts the inputs. The journal uses the existing `video_id` field
for either generation. Explicit refresh returns ready `assets` with IDs and safe Suno
page links, plus the first result at top level. It never downloads media.

## Plan and spend

The worker reads connected tools and account usage before generation, joins and upload. It checks mapped feature flags, advanced controls and requested song models. A missing or nonpositive song balance blocks paid audio. This is not a guarantee of sufficient funds. Song creation can produce two charged results. Current rates are only exposed for specific operations. Images and videos use separate Visuals credits and a price recheck. Download credits, song credits and writing-provider usage are separate. Provider permissions, quotas, model eligibility and source rights still apply. A listed tool alone does not establish entitlement.

## Manage a library

In the side browser, choose Suno and open **Manage Suno library**. Select one browser song and choose **Use selected**, or load Songs or Liked and choose **Use this song**. Select a rating, open **Edit song details**, or load Playlists or Workspaces to choose a destination. For new folders use **New playlist or workspace**. Use the catalog buttons to find voices, models and visual asset IDs. Only names and IDs are needed for discovery. No previews or media transfers run in this panel.

Each native change requires its own review. Check the exact song, folder and replacement text before choosing Confirm. An empty caption clears it. A workspace move replaces the previous filing. A public song keeps its existing audience. The worker records only a digest in the local review file. Approval expires after ten minutes and is consumed before the write. Cancelled or expired reviews can leave unused digest files. An interrupted request needs a library refresh before another review. Playlist membership requires an explicit private flag in the owner's list, checked over at most twenty pages just before sending. The provider offers no atomic visibility condition. If the flag is missing the worker refuses the change. No publication, remix settings, audio generation or credit acceptance are available through this workflow.

The sources MCP exposes `suno_catalog` for metadata reads. Review and apply are restricted to the native worker and never advertised by the sources MCP.

## Tool matrix

| Suno MCP tool | Worker coverage |
| --- | --- |
| `account_me` | Read public name and handle fields through Profile. No raw account response. |
| `account_usage` | Plan, remaining song and download credits, features, models and connected tools via `suno_status`. |
| `albums_list` | Browse and search albums. |
| `albums_list_clips` | Browse an album. |
| `audio_analysis` | `suno_analysis` returns status, BPM, key, meter, sections, length, terms and labels when available. |
| `audio_costs` | `suno_costs` returns current split, MIDI and Sounds rates. No universal song quote. |
| `audio_covers_create` | Cover one existing song. No instrumental flag. |
| `audio_create` | Simple, Custom, instrumental, reference-based edits, controls and model settings. |
| `audio_download` | Play checks local audio by song ID before requesting an already unlocked MP3. Under Song details, use a local WAV or MP3 export or open the song on Suno. Local audio lists cached takes offline. Only the separate Unlock action can confirm a download credit after a native prompt and a fresh no-cost check. One credit covers the song and its stems. Add to arrangement takes MP3 or WAV by choice, for songs and existing stems. Each format is cached separately and an explicit choice is never replaced by the other. WAV depends on plan. MCP does not return a stream address. |
| `audio_edit` | One reviewed title, caption, displayed lyrics or cover replacement. This can change public details. It never changes the sung audio or visibility. |
| `audio_extensions_create` | Continue at 0.4 seconds or later. Select an extension separately to join. |
| `audio_full_song` | `full_song` joins a complete extension chain once confirmed. Free, requires `generate.extend`, up to 20 segments under provider rules. |
| `audio_like` | Review one like or dislike. Either replaces the previous rating. |
| `audio_listen` | `suno_listen` sends a reviewed question and finished Suno song ID. Free, up to five unanswered and 200 per UTC day. |
| `audio_listen_wait` | `suno_listen_wait` reads by listen ID. Check the same ID again if processing. Answers expire after a day. |
| `audio_lyrics_alignment` | `suno_alignment` reads status and words. Instrumentals may return no words. Timings are estimates. |
| `audio_mashups_create` | Two distinct song IDs. No voice or instrumental flag. |
| `audio_midi` | Unavailable here. Metered transcription requires Studio access (Premier), `audio.midi` and spend permission. |
| `audio_retrieve` | Job refresh and preparation check the exact clip ID. |
| `audio_settings` | Unavailable here. Publishing and remix permissions remain untouched. |
| `audio_stems_create` | Paid split of a finished song with `generate.stems`. Two or twelve parts, two takes. No re-splitting stems. |
| `audio_stems_retrieve` | `suno_stems` reads an existing group using both song and group IDs. |
| `audio_unlike` | Review clearing one like or dislike. |
| `audio_upload_complete` | Completes the approved upload only. No automatic generation. |
| `audio_upload_create` | Native file picker only. One reviewed local audio file with digest verification. |
| `audio_wait` | Unused. Explicit refresh uses `audio_retrieve`. |
| `characters_list` | Discover saved images, preset characters and backgrounds by ID. |
| `characters_save` | Unavailable here. Save an image as a character. |
| `custom_models_list` | Browse own or shared models, including search. |
| `image_create` | Text to image with a reviewed Visuals quote. No Sequence edits. |
| `library_liked` | Browse liked songs. |
| `library_list` | Browse songs with filters and optional workspace. |
| `library_search` | Search own songs with filters and optional workspace. |
| `midi_upload_complete` | Unavailable here. Finish uploading a MIDI file. |
| `midi_upload_create` | Unavailable here. Create accepts an existing MIDI upload ID only. |
| `playlists_add_clips` | Add one song after verifying the playlist is private. Check failed rows. |
| `playlists_create` | Create one named playlist with explicit private visibility. |
| `playlists_list` | Browse and search playlists. |
| `playlists_list_clips` | Browse a playlist. |
| `playlists_remove_clips` | Remove one song from a verified private playlist. The song remains in the library. |
| `sequence_create` | Unavailable here. Start a music video Sequence. |
| `sequence_export` | Unavailable here. Export a Sequence. |
| `sequence_generate` | Unavailable here. Make keyframes or clips for several shots at once. |
| `sequence_get` | Unavailable here. Read a Sequence. |
| `sequence_list` | Browse sequence titles and IDs without retrieving projects. |
| `sequence_update` | Unavailable here. Update a Sequence. |
| `sounds_create` | Two paid one-shots or loops with optional key and tempo. Signed-in Pro or higher per declaration. |
| `speech_create` | Script or prompt, optional backing music, timing and voice. |
| `video_assemble` | Unavailable here. Assemble a music video. |
| `video_create` | Text, keyframes, references or continuation with optional song input where supported. No Sequence edits. |
| `visuals_download` | Unavailable here. Download an image or video. |
| `visuals_library` | Browse generated asset IDs and select ready images for a separate cover review. No media download. |
| `visuals_models` | Discover image and video models, tasks, rates, supported inputs and per-resolution limits. |
| `visuals_show` | Unavailable here. Show images. |
| `visuals_upload_complete` | Unavailable here. Finish uploading an image or video. |
| `visuals_upload_create` | Unavailable here. Start uploading an image or video. |
| `visuals_wait` | Explicit image or video job refresh. |
| `voices_list` | Browse own or loved voices, including search. |
| `voices_start` | Unavailable here. Select an existing eligible voice. |
| `workspaces_create` | Create one named workspace. |
| `workspaces_list` | Browse and search workspaces. |
| `workspaces_update_clips` | Move one song into a workspace or remove it. Check skipped rows. |

## Offline checks

From the runtime directory, run `cargo test --locked --offline` with cached dependencies. The fixtures cover request shapes, consent, capability checks, separate question and answer calls, and job claims. For the local protocol test, build the worker, set `PRESSURE_WORKER` to that binary and run `cargo test --locked --offline source_and_mix_protocol -- --ignored`. This checks local drafts, validation and scope isolation without provider calls.
