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

The storage routes are disabled by default. Enable them with `PRESSURE_DESKTOP_CLOUD_ENABLED=1` only after checking the trusted tunnel, body limits, timeouts, backups and storage budget. On the chosen desktop account host allow the three routes below in addition to POST /v1/account. Overwrite CF-Connecting-IP at the edge. Disable caching and logging of request bodies, names, digest headers, credentials and responses. Limit request rates and concurrent transfers at the edge.

Use the same signed Bearer token as desktop account status. Browser origins and cookies are rejected. The server obtains the owner from the verified session on each request. It stores opaque project bytes in MongoDB GridFS under desktopArchives and private metadata in desktopCatalog. The service does not open the archive or encrypt it end to end. A cloud save sends the archive including any embedded audio and project metadata. Local saves and login never require archive transfer.

- POST /v1/desktop/save accepts application/octet-stream, explicit Content-Length, X-Project-Name (standard padded base64 of a display name of 1–255 UTF-8 bytes without path separators, control or format characters) and X-Project-Sha256 (lowercase hex). A verified upload returns HTTP 201 with a project object containing id, name, bytes, sha256 and createdAt (UTC ISO string).
- GET /v1/desktop/projects returns projects in newest-first order. Each save creates a separate immutable copy, even for identical names. If confirmation is lost, check the list before retrying.
- GET /v1/desktop/projects/{id} returns binary bytes with Content-Length and X-Project-Sha256. Verify both against the list before opening a fresh local copy. Other owners receive the same 404 as a missing id.

The service caps archives at 256 MiB and reserves up to 100 copies per account including uploads in progress. Edge limits and the 60-second server request timeout may reduce effective upload size. A full account receives 409. This version has no user delete route. Startup reclaims abandoned reservations older than an hour. Configure a retention and deletion process before public rollout.

Set MONGOD to a local mongod executable and run `node --test desktop.test.mjs test.mjs` here. The integration test starts a temporary loopback database with synthetic data and a capture mailer.
