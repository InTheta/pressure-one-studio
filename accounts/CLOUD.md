# Cloud deployment and handoff

## What a musician should be able to do

Start locally without an account. Sign in to save a private project. On a second
machine, choose the saved version, confirm the download and resume in a fresh
folder. The source stays intact. Agents and sample providers are optional.
A Pressure One login does not grant permission to send a project to a provider.

Qualify a release with a real session on each supported OS. Check media hashes,
timeline, MIDI, automation, routing and device state before comparing audio.
Measure the variation between two renders of the original first. Missing plug-ins
or unavailable licences must be reported before claiming playback parity.
The current browser can inspect a native archive. Only web mixes can run through
the hosted Rust mix renderer. A verified download proves file integrity, not
audio equivalence.

## One deployment on Linux

Build from the repo root. The two images have separate entry points. Use a
reviewed Node image digest when promoting. Keep the current service running on
its own port until the candidate passes a signed-in round trip.

```sh
export VAULT_ADDR=https://vault.internal.example
export PRESSURE_SECRETS_DIR=/run/pressure-one/credentials
export PRESSURE_ACCOUNT_PORT=8797
docker compose -p studio-green -f accounts/compose.yaml config -q
docker compose -p studio-green -f accounts/compose.yaml build
docker compose -p studio-green -f accounts/compose.yaml up -d --wait
```

The API uses Linux host networking to reach the existing private dependencies.
It binds only to loopback. Run on a dedicated application host behind the trusted
tunnel that replaces the client IP header. Never expose the service directly or
share the host with untrusted tenants. Limit ingress concurrency and bytes.
Provide only the scoped files in [the account setup](README.md), readable by
UID 1000. Rotate credentials via atomic replacement of files in that directory.
Do not put a Vault root token, raw secrets or audio in images, environment
variables or logs. The health check proves the shell responds. Separately verify
session revocation, the database, upload, download and provider callbacks.

For rendering, build the matching Linux binary with `cargo build --locked
--release -p pressure-render` on a compatible builder. Set PRESSURE_RENDER_BIN
to the absolute binary path and PRESSURE_NATIVE_RENDER=1. Add `--profile render`
before both build and up. Confirm the worker container can execute the binary
and render a synthetic fixture. Grant renderAccess only to eligible test users.
The worker has no network, no credentials and no user directories. One private
Unix socket connects each pair. Each worker accepts one render at a time.
Scale by assigning a unique Compose project and unused port per pair.
Keep sessions sticky for in-memory provider grants and outstanding OAuth flows.
Do not scale a worker against an already-owned socket. Drain before replacing
either process. Switch the trusted tunnel back to the previous port on failure.
Watch storage admission during rollback since older writers can ignore new limits.

### Container smoke test

In a disposable Compose project use an empty secrets directory and a test
VAULT_ADDR. Set PRESSURE_RENDER_BIN to the matching binary. The test starts
only the worker and a temporary client. It checks a trimmed synthetic waveform
through the Rust engine without starting an account listener.

```sh
docker compose -p studio-smoke -f accounts/compose.yaml --profile render build
docker compose -p studio-smoke -f accounts/compose.yaml --profile render up -d --wait render
docker compose -p studio-smoke -f accounts/compose.yaml --profile render run --rm --no-deps studio node accounts/check-container.mjs
docker compose -p studio-smoke -f accounts/compose.yaml --profile render down
```

## Storage and scale decisions

- Keep MongoDB as the owner and revision authority. GridFS holds native archives.
  Use TLS, tenant checks, encrypted volumes and encrypted backups. Verify a
  restore into an isolated database before enabling public retention promises.
  Vault Transit currently protects rate-limit identifiers. It does not by
  itself encrypt project audio.
- Before general release, provide confirmed version deletion, an export path,
  retention notices and a daily upload rate budget. Count object bytes and
  outstanding reservations together. Preserve access to existing copies.
- If storage throughput or backup times justify it, move immutable media to
  private S3-compatible object storage. Use opaque per-owner keys, scoped worker
  credentials, short-lived grants, checksum verification and an orphan sweep.
  Verify a new object before committing a Mongo revision. Keep the old copy
  until a restore drill passes. Do not deduplicate across owners.
- Use Redis only when multiple API replicas need shared short-lived state or
  job leases. Add a durable queue for long render jobs when capacity tests show
  a need. Kafka is unnecessary for the initial request volume. ClickHouse can
  hold aggregated operational metrics later. Keep user files, lyrics, tokens,
  project names and raw prompts out of analytics.

## Next milestones

1. Add sandboxed native-session rendering for built-in devices. Validate every
   path, reject external plug-ins and scripts, cap CPU, memory and output, and
   show a compatibility report. Offer locally rendered frozen tracks where
   third-party effects are required.
2. Exchange edits as versioned changes with conflict checks. Preserve unknown
   device data, provide undo and fork on conflict. Never replace a full project
   with a reduced web mix.
3. Add a video lane with trim, split, frame seek, playhead sync, beat and marker
   snapping, and private preview exports. Test drift at tempo changes and after
   reopening on another machine.
4. Measure first save, verified second-device open and time to first edit with
   opt-in aggregate events. Use a successful cross-device session as the demo
   milestone. Separate generation consent and paid provider actions from setup.
