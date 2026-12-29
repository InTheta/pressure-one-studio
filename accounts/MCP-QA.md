# Pressure One Remote MCP — Security, Design Findings & QA Rollout Checklist

Scope: `https://mobile.pressureone.app/mcp` (stateless Streamable HTTP) with OAuth 2.1 Authorization Code + PKCE (`S256`), consent-only cookie auth, and short-lived revocable Bearer tokens bound to `owner + slot + revision` (`project:read`, optional `project:edit` for limited reversible mix edits; no raw audio, provider access, or spending).

Reviewed codebase: `accounts/server.mjs`, `accounts/auth.mjs`, `accounts/mobile.mjs`, `accounts/desktop.mjs`, `accounts/render.mjs`, `accounts/suno.mjs`, `accounts/paired.mjs`, `accounts/MOBILE.md`, `accounts/README.md`, `site/mobile/wav.mjs`, `site/mobile/effects.mjs`.

---

## Implementation decisions for the single-process beta

The assessment below records design options. Use the current deployment instructions in [README](README.md) for this build.

- The approved project must still have the same revision or contain it in the bounded list of prior MCP revisions. One conditional MongoDB update advances the revision and that list. Saving a replacement from the app ends the grant. Undo uses the returned arguments with `project_set_mix`.
- The service keeps clients, pending forms and grants in one process. It indexes codes and bearer tokens by digest, checks the original account session for each call and drops all grants on restart. No new MongoDB grant collections are used. Revisit shared revocation before scaling beyond a single instance.
- The edge caps MCP JSON at 64 KiB and OAuth requests at 8 KiB. The application rate limits registration separately. Remote project grants cannot invoke Suno. Cloud Studio connects to Suno independently.
- Run the integration suite and the Chromium consent test. Confirm a real client completes authorization in an isolated workspace. Check disabled routes and denial before enabling access.

## 1. Priority Design & Security Findings

### P0 — Token `revision` Binding vs. `project:edit` CAS (`mobileProjects`)
- **Finding:** `accounts/mobile.mjs` (`mobile`, `action === "save"`, lines 185–192) uses optimistic concurrency via `revision = randomUUID()` and `projects.replaceOne({ _id: id(slot), owner, revision }, row)`. Every save mutates `revision`.
- **Risk:** If an MCP token is statically bound to a single `revision` string, the first `project:edit` call either breaks subsequent edits/undo (because `row.revision` changed) or forces dropping the `revision` check (allowing silent overwrites of concurrent web/desktop saves).
- **Required Design:**
  - Store each issued MCP grant in a dedicated MongoDB collection (e.g. `mcpGrants`) keyed by `sha256(token)` with `{ owner, slot, boundRevision, headRevision, scopes, clientId, expiresAt, revokedAt }`.
  - For `project:read`: require `row.revision === grant.headRevision` (or `boundRevision`), failing closed (`409` / JSON-RPC conflict) if the slot was modified externally or deleted/recreated.
  - For `project:edit`: atomically advance both `mobileProjects.revision` and `mcpGrants.headRevision` only when `row.revision === grant.headRevision`. If a browser/desktop save changed `row.revision` externally, reject with conflict (`409`) rather than overwriting user edits.

### P0 — Making `project:edit` Genuinely Reversible
- **Finding:** `mobileProjects` stores only the current document per `owner/slot` (`accounts/mobile.mjs:144-192`). Browser undo/redo is in-memory only (`accounts/MOBILE.md:57`).
- **Risk:** Editing `mobileProjects` in place without server-side prior state makes MCP mix edits irreversible if the user is not in an active browser session or reloads.
- **Required Design:**
  - Restrict `project:edit` strictly to non-destructive mix parameters: `tracks[i].gain` (`0..1.5`), `tracks[i].mute` (`boolean`), `tracks[i].solo` (`boolean`), and optionally `master` validated through `validateMaster(master, tracks.length)` (`accounts/render.mjs:14-53`).
  - Forbid modifying `tracks[].audio`, track count/order, track/project names, `clips`, or `delete`.
  - Store a bounded mix-only snapshot (`tracks: [{ gain, mute, solo }]`, `master`, `revision` — **never** `tracks[].audio`) on the grant or a companion undo entry before the first edit (and/or per step), and expose an explicit `project_undo` / `project_revert` tool.
  - Apply edits via targeted `$set` (`updateOne` / `findOneAndUpdate` on `tracks.<i>.gain`, `master`, `revision`) rather than `replaceOne` with re-encoded `Binary` audio, preventing audio corruption and avoiding 10 MiB BSON rewrites per fader change.

### P0 — Consent Cookie `SameSite=Strict`, `__Host-pressure-logout=1`, and CSP `form-action 'none'`
- **Finding:**
  - `__Host-pressure-mobile` is `SameSite=Strict; HttpOnly; Secure; Path=/` (`accounts/mobile.mjs:31-35`).
  - `accounts/mobile.mjs:66` honors `__Host-pressure-logout=1` (set client-side in `site/mobile/app.mjs:468` when a logout fails offline).
  - `accounts/server.mjs:133-134` sets `Content-Security-Policy: ... form-action 'none'` on all responses.
- **Risk:**
  1. Cross-site top-level navigation from an MCP client to `/oauth/authorize` will **not** include a `SameSite=Strict` cookie on the initial `GET`.
  2. If a server-side consent handler ignores `__Host-pressure-logout=1`, a stale cookie after an offline logout could authorize an MCP client.
  3. `form-action 'none'` blocks `<form method="POST">` consent submissions and browser form redirects.
- **Required Design:**
  - Serve `/oauth/authorize` as a same-origin HTML shell (matching the `suno-callback.mjs` / `connect-callback.mjs` pattern in `accounts/server.mjs:142-153`) that performs same-origin `fetch()` to `/v1/mobile` (or `/oauth/consent`) with `Origin: https://mobile.pressureone.app` and `Sec-Fetch-Site: same-origin`, or completes sign-in first if unauthenticated.
  - Honor `__Host-pressure-logout=1` identically to `accounts/mobile.mjs:66` on all consent/authorize checks.
  - Keep `SameSite=Strict` on `__Host-pressure-mobile`; do **not** weaken it to `SameSite=None`. Redirect back to the client's `redirect_uri` via `window.location` or `303` after same-origin `fetch()` consent approval, keeping `Referrer-Policy: no-referrer` and `Cache-Control: no-store`.
  - Strictly isolate cookie auth from `/mcp` and `/oauth/token`: both endpoints must ignore/reject `Cookie` headers (mirroring `accounts/desktop.mjs:162-163`), and `/mcp` must never accept Better Auth's 30-day session token (`accounts/auth.mjs:41`).

### P1 — OAuth 2.1 PKCE, Client Identity, and `redirect_uri` Validation
- **Finding:** `accounts/suno.mjs:18-26` already uses OAuth 2.1 metadata (`client_id` URL, `token_endpoint_auth_method: "none"`, PKCE). `accounts/test.mjs:57-68` enforces single-use code consumption under concurrency.
- **Required Design:**
  - Require `code_challenge_method=S256` (`43..128` base64url chars) on `/oauth/authorize`; reject `plain` or missing PKCE.
  - Require `code_verifier` (`43..128` unreserved chars per RFC 7636) on `/oauth/token`; verify `S256` in constant time.
  - Store authorization codes hashed (`sha256`) with short TTL (`<= 120s`) and consume atomically (`findOneAndDelete`) so concurrent `/oauth/token` replays cannot mint two bearer tokens.
  - Bind authorization code to `(client_id, redirect_uri, code_challenge, owner, slot, boundRevision, grantedScopes)` and verify exact `client_id` + `redirect_uri` match at `/oauth/token`.
  - Restrict `redirect_uri` to RFC 8252 loopback (`http://127.0.0.1:<port>/...`, `http://[::1]:<port>/...`) or explicitly allowlisted `https://` client callbacks; reject non-loopback `http://`, `javascript:`, `data:`, fragments, and wildcards.
  - If supporting Dynamic Client Registration (RFC 7591) or Client ID Metadata Documents, rate-limit registration, cap metadata size, and display the `client_id` / `redirect_uri` origin prominently on the consent UI. Never silently auto-approve `project:edit` or cross-slot access.

### P1 — Raw Audio, Provider, and Spending Isolation
- **Finding:** `accounts/mobile.mjs:153-159` (`load`) returns full `tracks[].audio` (up to 10 MiB BSON `Binary` / base64), and `accounts/mobile.mjs:121-177` exposes `browserAgent`, `splice`, `suno`, and `render`.
- **Required Design:**
  - Every MongoDB query on `mobileProjects` from `/mcp` **must** use projection `{ "tracks.audio": 0 }` so raw audio bytes are never loaded into Node memory or serialized.
  - `/mcp` must have zero wiring to `suno`, `splice`, `paired` (`browserAgent`/`desktopAgent`), `desktopStorage`, `OpenRouter`, or `nativeRenderer` (`render.run`).
  - `project:read` tools return only mix metadata: `name`, `slot`, `revision`, `tracks` (`index`, `name`, `gain`, `mute`, `solo`, `clips: [{ start, offset, length }]`), and `master`.

### P1 — Bearer Token Lifetime, Storage, and Revocation
- **Required Design:**
  - Issue short-lived opaque tokens (`randomBytes(32).toString("base64url")`), TTL `15–60` minutes, **no refresh tokens**.
  - Hash tokens (`sha256`) in `mcpGrants` with a MongoDB TTL index on `expiresAt` (`expireAfterSeconds: 0`, matching `accounts/server.mjs:55`).
  - Expose RFC 7009 `/oauth/revoke` and an in-app revoke action on `/v1/mobile` (list active grants per owner, revoke one or all).
  - Automatically revoke all `mcpGrants` for `owner` on password reset and email change (`replaceAddress` in `accounts/auth.mjs:100-102`). Document explicitly whether browser sign-out revokes active MCP grants or lets them expire/be revoked in Account settings.
  - Return RFC 9728 `WWW-Authenticate: Bearer resource_metadata="https://mobile.pressureone.app/.well-known/oauth-protected-resource/mcp"` on `401`, and `WWW-Authenticate: Bearer error="insufficient_scope", scope="project:edit"` on `403`.

### P2 — Stateless Streamable HTTP (`/mcp`) & Ingress Hardening
- **Required Design:**
  - `POST /mcp` only (`application/json`, body cap `<= 32 KiB`); reject `GET /mcp` and `DELETE /mcp` with `405` (no server-side SSE sessions).
  - Require `isIP(req.headers["cf-connecting-ip"])` (`accounts/server.mjs:162`), `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`.
  - Apply Vault Transit HMAC `rateLimiter` (`accounts/server.mjs:27-44`) to `/oauth/authorize`, `/oauth/token`, `/oauth/revoke`, and `/mcp` so raw IPs/owners are never stored in Mongo `limits`.
  - Sanitize JSON-RPC errors: never expose stack traces, Mongo errors, or whether a different owner has a mix in another slot.

---

## 2. Actionable Security & QA Rollout Checklist

### A. Automated Tests (Pre-Merge Gate)
Run with synthetic identities, loopback `MONGOD`, and no real credentials/inboxes/spending (matching `accounts/test.mjs` and `accounts/mobile.test.mjs`):
- [ ] **Discovery & Metadata:** `GET /.well-known/oauth-protected-resource/mcp` and `GET /.well-known/oauth-authorization-server` return `200`, `no-store`, and exact `https://mobile.pressureone.app` issuer/resource/scopes (`project:read`, `project:edit`).
- [ ] **Consent Cookie Boundary:**
  - Unauthenticated or `__Host-pressure-logout=1` browser cannot approve consent (`401`).
  - `POST /mcp` and `POST /oauth/token` with a valid `__Host-pressure-mobile` cookie and no `Authorization: Bearer` fail closed (`401`/`400`), even with `Origin` / `Sec-Fetch-Site`.
  - Better Auth 30-day session bearer token is rejected on `POST /mcp` (`401`).
- [ ] **PKCE & Auth Code Security:**
  - Reject missing `code_challenge`, `code_challenge_method=plain`, invalid `redirect_uri` (non-loopback `http://`, `javascript:`, mismatch).
  - Reject wrong `code_verifier`, wrong `client_id`, or expired code.
  - Concurrent `Promise.all` `/oauth/token` with the same `code` mints at most **1** token (replay rejected).
- [ ] **Owner + Slot + Revision Binding:**
  - Token bound to `(ownerA, slot 0, rev1)` cannot read or edit `slot 1` or `ownerB`'s slot.
  - External save on `(ownerA, slot 0)` advancing `rev1 -> rev2` causes `project:read` (if snapshot-strict) and `project:edit` to fail closed with conflict (`409`).
  - Deleting `slot 0` invalidates further MCP reads/edits cleanly.
- [ ] **Scope & Edit Constraints:**
  - `project:read`-only token returns `403` with `insufficient_scope` on any edit tool.
  - `project:edit` rejects out-of-range `gain` (`< 0`, `> 1.5`, `NaN`), non-boolean `mute`/`solo`, invalid `master` params, `tracks[].audio` fields, clip mutations, track add/remove, or project delete.
  - `project:edit` + `project_undo` restores exact prior mix state while leaving `tracks[].audio` byte-for-byte identical in MongoDB.
- [ ] **Exclusions (No Raw Audio / Provider / Spending):**
  - Assert no `tracks[].audio` or base64 audio appears in any `/mcp` `tools/list` or `tools/call` response.
  - Assert zero Suno, Splice, OpenRouter, paired desktop agent, or `nativeRenderer` tools exist in `tools/list`.
- [ ] **Revocation & Expiry:**
  - Expired token rejected (`401`).
  - Token revoked via `/oauth/revoke`, in-app revoke, password reset, or `replaceAddress` is immediately rejected (`401`).
- [ ] **Rate Limiting & Payload Caps:**
  - Oversized `POST /mcp` (`> 32 KiB`) and `POST /oauth/token` (`> 4 KiB`) return `413`.
  - Rate limiter triggers `429` on `/oauth/token` and `/mcp` bursts without storing raw IPs in `limits`.

### B. Ingress, Database & Secrets Verification (Pre-Deploy)
- [ ] **Edge / Tunnel (`mobile.pressureone.app`):**
  - Allow `GET /.well-known/oauth-protected-resource*`, `GET /.well-known/oauth-authorization-server`, `GET /oauth/authorize`, `POST /oauth/token`, `POST /oauth/revoke`, `POST /mcp` (and `POST /oauth/register` only if DCR is enabled and rate-limited).
  - Overwrite `CF-Connecting-IP` at trusted ingress.
  - Disable edge caching, content rewriting, and logging of `Authorization` headers, `Cookie`, query strings (`code`, `state`), and request/response bodies.
  - Enforce edge body limits (`<= 32 KiB` on `/mcp`, `<= 4 KiB` on `/oauth/token`) and concurrency/rate limits.
- [ ] **MongoDB (`pressure_one`):**
  - Dedicated `mcpCodes` (TTL on `expiresAt`, unique hash index) and `mcpGrants` (TTL on `expiresAt`, unique token hash index, index on `{ owner, revokedAt }`).
  - Confirm `accounts/server.mjs` creates these indexes on startup.
- [ ] **Vault Transit:**
  - Confirm existing `transit/hmac/pressure-one/sha2-256` role covers new rate-limit bucket prefixes without storing raw IP/owner/token values.

### C. Staging & Live Canary Rollout (No Real Spending / Private Audio)
- [ ] Run staging instance on alternate loopback port (`PRESSURE_ACCOUNT_PORT=8790`) against isolated staging MongoDB.
- [ ] Verify OAuth 2.1 discovery + PKCE consent flow end-to-end with a consented test account and synthetic 1-track WAV mix.
- [ ] Confirm `project:read` returns mix/clip metadata without audio bytes, `project:edit` updates gain/mute/solo, `project_undo` restores prior state, and browser reload reflects the edit.
- [ ] Confirm concurrent browser save triggers `409` conflict on the stale MCP grant rather than overwriting.
- [ ] Confirm `/oauth/revoke` and in-app revoke immediately return `401` on `POST /mcp`.
- [ ] Verify logs contain zero bearer tokens, authorization codes, cookies, or emails before promoting to `8789`.
