# Optional Pressure One accounts

Local projects, editing, saving and export work without a login. The [mobile beta](https://mobile.pressureone.app/) requires sign-in. Desktop account activation is pending. In enabled desktop builds, choose **Options → Pressure One account**. Enter an email address and verify the eight-digit code within five minutes. Verification creates the account on first use and signs returning users in. The worker keeps the session in the OS credential store. Sign out removes the local credential even offline and reports if remote revocation could not be confirmed. Sessions expire after 30 days.

The service receives an email address, verification code and connection metadata. Resend delivers the code. Project contents, file paths, audio and provider keys stay out of this request. Existing provider accounts remain separate.

## Deployment

Use Node 22 or newer. Run `npm ci --ignore-scripts` and `node --test test.mjs` in this directory. Tests use ephemeral identity storage, a capture mailer and loopback HTTP. They require no production credentials.

1. Create a dedicated Mongo user with readWrite only on `pressure_one`. Use a private TLS connection. Supply its URI as `/run/secrets/mongo-uri`. Keep this database isolated from other products.
2. Supply a randomly generated auth secret of at least 32 bytes in `/run/secrets/auth-secret` and a sending-only Resend key for pressureone.app in `/run/secrets/resend-key`. Mount secrets read-only for the service user.
3. Set `VAULT_ADDR` to the HTTPS Vault service or a loopback Vault Agent. Use a dedicated auto-auth role and renewed file sink at `/run/secrets/vault-token`. Grant update only on `transit/hmac/pressure-one/sha2-256` with a dedicated Transit key. HMACs bucket requests by IP and email. The service fails closed on dependency errors.
4. Run `node server.mjs` as a restricted user. Expose only POST /v1/account through the trusted Cloudflare tunnel on accounts.pressureone.app. The origin listens on loopback port 8789. The tunnel must overwrite CF-Connecting-IP. Enforce edge limits and disable request body, authorization header and response logging.
5. Validate TLS, database indexes, code delivery to a consented test inbox, expiry, rate limits and revocation. Build the desktop with `PRESSURE_ACCOUNTS=1` only after verification. Bundle the matching pressure-runtime. An unset flag hides the entry. No account check runs on startup or export.
