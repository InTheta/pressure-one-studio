# Optional Pressure One accounts

Local projects, editing, saving and export work without a login. The [mobile beta](https://mobile.pressureone.app/) requires sign-in. Desktop email sign-in is optional. Older builds may hide the account menu. In enabled desktop builds, choose **Options → Pressure One account**. Enter an email address and verify the eight-digit code within five minutes. Verification creates the account on first use and signs returning users in. The worker keeps the session in the OS credential store. Sign out removes the local credential even offline and reports if remote revocation could not be confirmed. Sessions expire after 30 days.

The service receives an email address, verification code and connection metadata. Resend delivers the code. Project contents, file paths, audio and provider keys stay out of this request. Existing provider accounts remain separate.

## Deployment

Use Node 22 or newer. Run `npm ci --ignore-scripts` and `node --test test.mjs` in this directory. Tests use ephemeral identity storage, a capture mailer and loopback HTTP. They require no production credentials.

1. Create a dedicated Mongo user with readWrite only on `pressure_one`. Use a private TLS connection. Supply its URI as `/run/secrets/mongo-uri`. Keep this database isolated from other products.
2. Supply a randomly generated auth secret of at least 32 bytes in `/run/secrets/auth-secret` and a sending-only Resend key for pressureone.app in `/run/secrets/resend-key`. Mount secrets read-only for the service user.
3. Set `VAULT_ADDR` to the HTTPS Vault service or a loopback Vault Agent. Use a dedicated auto-auth role and renewed file sink at `/run/secrets/vault-token`. Grant update only on `transit/hmac/pressure-one/sha2-256` with a dedicated Transit key. HMACs bucket requests by IP and email. The service fails closed on dependency errors.
4. Run `node server.mjs` as a restricted user. For desktop testing, route POST /v1/account and the authenticated /v1/desktop routes on mobile.pressureone.app through the trusted tunnel. Preserve the Authorization header only on desktop routes and reject browser requests. The origin listens on loopback port 8789. The tunnel must overwrite CF-Connecting-IP. Enforce edge limits and disable request body, authorization header and response logging.
5. Validate TLS, database indexes, code delivery to a consented test inbox, expiry, rate limits and revocation. Bundle the matching pressure-runtime. Set `PRESSURE_ACCOUNTS=0` to hide the account menu in an offline build. No account check runs on startup or export.

## Optional native desktop cloud copies

The storage routes are disabled by default. Enable them with `PRESSURE_DESKTOP_CLOUD_ENABLED=1` only after checking the trusted tunnel, body limits, timeouts, backups and storage budget. On the chosen desktop account host allow the desktop and mobile archive routes below in addition to POST /v1/account. Overwrite CF-Connecting-IP at the edge. Disable caching and logging of request bodies, names, digest headers, credentials and responses. Limit request rates and concurrent transfers at the edge.

The desktop routes require the signed Bearer token used for account status. They reject browser origins and cookies. The browser routes use the signed-in mobile session cookie and X-Pressure-Owner. They reject Bearer tokens, mismatched owners and cross-origin requests. Browser writes require the exact studio Origin. The server obtains the owner from the verified session on each request. It stores opaque project bytes in MongoDB GridFS under desktopArchives and private metadata in desktopCatalog. The service does not open the archive or encrypt it end to end. A cloud save sends the archive including any embedded audio and project metadata. Local saves and login never require archive transfer.

- POST /v1/desktop/uploads reserves an immutable copy. Send application/json containing name, bytes and sha256. The server returns HTTP 201 with a 24-character hexadecimal id. Keep each name within 255 UTF-8 bytes, without path separators or control characters.
- PUT /v1/desktop/uploads/{id}/{index} accepts application/octet-stream with Content-Length. Send consecutive 16 MiB parts starting at zero and finish within 55 minutes of reserving the copy. Only the last part can be shorter. Each reply includes the total bytes received. Only the final reply includes the project, after the service reads back the file and verifies its SHA-256. An exact repeat of the most recent part returns the receipt without publishing another copy. An out-of-order or changed repeat returns 409.
- The signed-in browser uses the same uploads and projects routes under /v1/mobile/ instead of /v1/desktop/. Allow these specific methods and paths through the edge. Serve /native-copies.mjs from the studio origin. Keep client bodies capped at 16 MiB for part uploads and forward the exact request length.
- POST /v1/desktop/save accepts application/octet-stream, explicit Content-Length, X-Project-Name (standard padded base64 of a display name of 1–255 UTF-8 bytes without path separators, control or format characters) and X-Project-Sha256 (lowercase hex). A verified upload returns HTTP 201 with a project object containing id, name, bytes, sha256 and createdAt (UTC ISO string).
- GET /v1/desktop/projects returns projects in newest-first order. Each save creates a separate immutable copy, even for identical names. If confirmation is lost, check the list before retrying.
- GET /v1/desktop/projects/{id} returns binary bytes with Content-Length and X-Project-Sha256. Verify both against the list before opening a fresh local copy. Other owners receive the same 404 as a missing id.

Each private native project save creates an immutable copy. Standard accounts can store eight copies up to 192 MiB each, with 1 GiB total and two concurrent uploads. Expanded accounts can store 100 copies up to 256 MiB each, with 10 GiB total and four concurrent uploads. These are operating limits, not a billing integration. Only the server-side desktopCatalog.storageTier value "expanded" raises the limits. Missing or unknown values use standard limits. No client field can grant a tier. The same atomic admission check covers browser, desktop and legacy uploads. A pending transfer reserves its declared bytes, and an older unmeasured reservation counts as 256 MiB until released. The list response includes quota usage. Existing copies remain readable after a downgrade. Web mixes have their own fixed limits.

See [Cloud deployment and handoff](CLOUD.md) for the container and storage plan.

The absolute archive ceiling is 256 MiB. Edge limits and the 60-second server request timeout may reduce effective upload size. A full account receives 409. This version has no user delete route. Startup and a ten-minute cleanup cycle reclaim abandoned reservations older than an hour. Configure a retention and deletion process before public rollout.

Set MONGOD to a local mongod executable and run `node --test desktop.test.mjs archive.test.mjs test.mjs` here. Set PRESSURE_LARGE_ARCHIVE_TEST=1 to exercise a full 256 MiB transfer against the disposable database. The integration test starts a temporary loopback database with synthetic data and a capture mailer.

### Web mixes on desktop

In File → Export, choose MP3 at 44.1 or 48 kHz. A 192 kbps export fits comfortably under 10 MiB for most songs. The six-minute limit includes MP3 frame padding. In Options → Pressure One account → Web mixes, choose the last MP3 export or paste the absolute path, enter a title and review the file, account and destination. Only **Upload as new web mix** sends audio. The worker strips ID3 tags locally and checks the reviewed audio digest again before sending. This creates a single track in the web studio. The web studio can edit and delete it. No project file, plug-in state or local path is included. Storage is private to the account without end-to-end encryption.

Choose **Refresh web mixes**, then **Bring mix into Arrange** to download one saved revision into a new local project. The worker checks each file's length and SHA-256. Review omitted effects and routing before choosing **Open mix in new tab**. If the revision changes, refresh the list and choose it again.

Select **Refresh web mixes**, check the slot number and choose **Show originals** then **Download original** to save individual source tracks to new local files. Web gain, mute, solo and clip edits are excluded. A changed revision requires a refresh.

These routes use the same desktop feature flag, bearer authentication, edge protections and no-store responses as native copies. Allow these routes separately for web mix transfers.

- POST /v1/desktop/mixes accepts audio/mpeg with Content-Length and the same name and digest headers as native copies. Titles have an additional 80 UTF-16 unit limit. The service validates MP3 frames and inserts into a free web slot. HTTP 201 returns slot, revision and sha256. HTTP 409 means all eight slots are occupied. Refresh before retrying an uncertain upload.
- GET /v1/desktop/mixes lists the account's mix names, track names, slots and revisions without audio.
- GET /v1/desktop/mixes/{slot}/{revision} returns arrangement metadata and unsupported settings without audio. The proxy must accept this path as well as the individual track path. A request without credentials to either path should return HTTP 401. Keep the slot and optional track in the range 0–7 and require a 36-character revision.
- GET /v1/desktop/mixes/{slot}/{revision}/{track} returns source WAV, FLAC or MP3 bytes, Content-Length and X-Project-Sha256. Slot and track indices start at zero. Missing, changed and other owners' tracks return HTTP 404.

Run `node --test desktop-mixes.test.mjs` in accounts for isolated HTTP tests with synthetic identities and an in-memory collection using BSON serialization. With Node, the accounts dependencies and FFmpeg installed, run `cargo test --offline --locked desktop_to_web_to_desktop -- --ignored --nocapture` in pressure-runtime for a synthetic loopback transfer and decode.

## Connect an external agent to a saved cloud mix

Use **Manage account → Connect an MCP client or revoke access**. Add `https://mobile.pressureone.app/mcp` as a remote Streamable HTTP server in the client. Use automatic registration and the browser sign-in prompt. With the Codex CLI, run these commands on the agent host.

```sh
codex mcp add pressure-cloud --url https://mobile.pressureone.app/mcp
codex mcp login pressure-cloud --scopes project:read
```

For Claude's remote connector choose automatic registration. Only approved Claude callback addresses and supported loopback callbacks are accepted. If the first page asks you to continue, sign in to Pressure One in that browser and return to the consent page. Check the callback address, select one saved project and approve. Deny unexpected requests.

Ask the agent to list tracks or summarize the arrangement. It can read track names, clip positions, mix levels and the Main effects chain. For edits request both `project:read` and `project:edit` and tick the additional permission. This permits immediate saved changes to gain, mute or solo on up to eight tracks. Ask for the returned undo arguments and use them before the next edit. Reload the saved project to see changes. Reloading can lose unsaved work.

Grants end on disconnect, sign-out, session expiry, service restart or after one hour at most. Saving a new project revision in the app or replacing the project also ends access. Return to [project connections](https://mobile.pressureone.app/oauth/grants) to disconnect. Agents receive no raw audio, provider credentials, spending tools or general file access. Suno uses a separate connection in the cloud library. Desktop pairing is only needed to run an in-app prompt through a desktop subscription.

### Operator notes

Enable only on a single trusted account service with `PRESSURE_MCP_ENABLED=1`. The default is disabled. Review [the ingress example](mcp-ingress.conf), substitute the loopback port, and route only the listed paths. Require a trusted tunnel that replaces the client IP header. Keep access logs disabled and exclude request bodies, cookies, query strings, response headers and authorization headers from diagnostics. The MCP transport accepts bearer tokens only. Its issuer is fixed to the cloud app origin. Browser consent requires the normal authenticated session. The server keeps temporary grants in memory and does not issue refresh tokens.

Run `node --test mcp*.test.mjs` in accounts with PLAYWRIGHT_MODULE set to the local Playwright module URI. Check the OAuth metadata and a 401 challenge without transmitting credentials. To roll back, remove these proxy paths, disable the flag and restart the service to invalidate its in-memory grants.
