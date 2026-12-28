// SPDX-License-Identifier: GPL-3.0-or-later
import { createHash, randomBytes } from "node:crypto";

const secret = () => randomBytes(32).toString("base64url");
const hash = s => createHash("sha256").update(s).digest("base64url");
const scopes = ["project:read", "project:edit"];
const minute = 60000;
const escape = s => String(s).replaceAll("&", "&amp;").replaceAll("<", "&lt;")
  .replaceAll(">", "&gt;").replaceAll('"', "&quot;");
const hidden = (name, value) => `<input type="hidden" name="${name}" value="${escape(value)}">`;

function callback(uri, resource) {
  if (typeof uri !== "string") return false;
  if (["https://claude.ai/api/mcp/auth_callback", "https://claude.com/api/mcp/auth_callback"].includes(uri)) return true;
  // Codex can bind its callback path to the first nine bytes of SHA-256(resource).
  const suffix = "/" + hash(resource).slice(0, 12);
  if (uri.endsWith(suffix)) uri = uri.slice(0, -suffix.length);
  const loop = /^http:\/\/(?:127\.0\.0\.1|localhost|\[::1\]):([1-9]\d{0,4})\/callback$/.exec(uri);
  return !!loop && Number(loop[1]) >= 1024 && Number(loop[1]) <= 65535;
}

function parameters(raw) {
  const result = Object.create(null);
  for (const [key, value] of new URLSearchParams(raw)) {
    if (key in result) throw Error();
    result[key] = value;
  }
  return result;
}

async function body(req, json) {
  const type = req.headers["content-type"]?.split(";")[0].trim().toLowerCase();
  if (type !== (json ? "application/json" : "application/x-www-form-urlencoded")) throw Error();
  let raw = "";
  req.setEncoding("utf8");
  for await (const chunk of req) {
    raw += chunk;
    if (raw.length > 8192) throw Error();
  }
  return json ? JSON.parse(raw) : parameters(raw);
}

function mobileToken(req) {
  const cookies = req.headers.cookie?.split(/;\s*/) ?? [];
  const prefix = "__Host-pressure-mobile=";
  const matches = cookies.filter(c => c.startsWith(prefix));
  if (matches.length === 1 && !cookies.includes("__Host-pressure-logout=1")) return matches[0].slice(prefix.length);
}

// Single-process by design. Restart invalidates all registrations and grants.
// Only the internal session checker receives the mobile credential.
export function createMcpOAuth({ origin, projects, handle }) {
  const resource = origin + "/mcp";
  const clients = new Map(), forms = new Map(), grants = new Map();
  const codes = new Map(), tokens = new Map();
  function drop(g) {
    grants.delete(g.id);
    codes.delete(g.codeHash);
    tokens.delete(g.tokenHash);
  }
  function prune() {
    const now = Date.now();
    for (const cache of [clients, forms])
      for (const [key, value] of cache) if (value.until <= now) cache.delete(key);
    for (const g of grants.values()) if (g.until <= now) drop(g);
  }
  async function session(token, ip) {
    if (!token) return;
    const user = await handle({ action: "status", token }, ip, true);
    if (user?.owner && user.expires > Date.now()) return user;
  }
  async function matches({ owner, slot, revision }, lineage) {
    const row = await projects.findOne({ owner, _id: owner + "/" + slot },
      { projection: { revision: 1, mcpLineage: 1 } });
    return row?.revision === revision ||
      (lineage && Array.isArray(row?.mcpLineage) && row.mcpLineage.includes(revision));
  }
  async function valid(g, ip) {
    if (!g || grants.get(g.id) !== g || g.until <= Date.now()) return false;
    const user = await session(g.token, ip);
    return user?.owner === g.owner && await matches(g, true) &&
      grants.get(g.id) === g && g.until > Date.now();
  }
  async function authorize(req) {
    const bearer = /^Bearer ([\w-]{43})$/i.exec(req.headers.authorization ?? "");
    if (!bearer) return null;
    const key = hash(bearer[1]), g = tokens.get(key);
    const active = async () => {
      try { return !!g && await valid(g, req.headers["cf-connecting-ip"]) && tokens.get(key) === g; }
      catch { return false; }
    };
    if (!await active()) return null;
    return { owner: g.owner, slot: g.slot, revision: g.revision, scopes: [...g.scopes], active };
  }

  async function route(req, res, ip) {
    const path = req.url.split("?")[0];
    const metadata = ["/.well-known/oauth-authorization-server", "/.well-known/oauth-authorization-server/mcp"].includes(path);
    const protectedResource = ["/.well-known/oauth-protected-resource", "/.well-known/oauth-protected-resource/mcp"].includes(path);
    if (!metadata && !protectedResource && !path.startsWith("/oauth/")) return false;
    res.setHeader("Cache-Control", "no-store");
    res.setHeader("Referrer-Policy", "no-referrer");
    res.setHeader("X-Content-Type-Options", "nosniff");
    const json = (status, value) => {
      res.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify(value));
      return true;
    };
    const error = (code = "invalid_request", status = 400) => json(status, { error: code });
    const page = (content, destination = "") => {
      // Preserve Origin on the same-site form POST while withholding cross-site referrers.
      res.setHeader("Referrer-Policy", "same-origin");
      res.setHeader("Content-Security-Policy", "default-src 'none'; style-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'" + destination);
      res.writeHead(200, { "content-type": "text/html; charset=utf-8" }).end(
        '<!doctype html><html lang="en"><meta name="viewport" content="width=device-width, initial-scale=1">' +
        '<link rel="stylesheet" href="/oauth/connect.css"><title>Pressure One connections</title><main><h1>Pressure One</h1>' + content + '</main></html>');
      return true;
    };
    const redirect = location => {
      res.writeHead(303, { location }).end();
      return true;
    };
    const get = req.method === "GET";
    if (metadata || protectedResource) {
      if (!get) return error("invalid_request", 405);
      res.setHeader("Access-Control-Allow-Origin", "*");
      return json(200, protectedResource ? {
        resource, authorization_servers: [origin], scopes_supported: scopes, bearer_methods_supported: ["header"],
      } : {
        issuer: origin, authorization_response_iss_parameter_supported: true,
        authorization_endpoint: origin + "/oauth/authorize",
        token_endpoint: origin + "/oauth/token", registration_endpoint: origin + "/oauth/register",
        revocation_endpoint: origin + "/oauth/revoke", response_types_supported: ["code"],
        grant_types_supported: ["authorization_code"], scopes_supported: scopes,
        code_challenge_methods_supported: ["S256"], token_endpoint_auth_methods_supported: ["none"],
        revocation_endpoint_auth_methods_supported: ["none"],
      });
    }
    prune();
    if (req.url.length > 8192 || req.headers.authorization) return error();
    const browser = ["/oauth/authorize", "/oauth/grants"].includes(path);
    const form = ["/oauth/consent", "/oauth/disconnect"].includes(path);
    if (!browser && !form && !["/oauth/register", "/oauth/token", "/oauth/revoke"].includes(path))
      return error("invalid_request", 404);
    if (browser ? !get : req.method !== "POST") return error("invalid_request", 405);
    if (!get && req.url !== path) return error();
    if (form && req.headers.origin !== origin) return error("access_denied", 403);
    let p;
    try {
      p = get ? parameters(req.url.slice(path.length + 1)) : await body(req, path === "/oauth/register");
      if (!p || typeof p !== "object" || Array.isArray(p)) return error();
    } catch { return error(); }

    if (get && ["access_token", "token", "client_secret", "code", "code_verifier"].some(k => k in p)) return error();
    if (path === "/oauth/register") {
      const uris = p.redirect_uris;
      if (!Array.isArray(uris) || !uris.length || uris.length > 5 || !uris.every(uri => callback(uri, resource)))
        return error("invalid_redirect_uri");
      if (p.token_endpoint_auth_method !== undefined && p.token_endpoint_auth_method !== "none")
        return error("invalid_client_metadata");
      if (clients.size >= 4096) return error("temporarily_unavailable", 429);
      const id = secret();
      clients.set(id, { uris, until: Date.now() + 86400000 });
      return json(201, { client_id: id, redirect_uris: uris, token_endpoint_auth_method: "none",
        grant_types: ["authorization_code"], response_types: ["code"] });
    }
    if (path === "/oauth/revoke") {
      if (!p.token) return error();
      const g = tokens.get(hash(p.token));
      if (g && (!p.client_id || p.client_id === g.client)) drop(g);
      return json(200, {});
    }
    if (p.resource !== undefined && p.resource !== resource) return error("invalid_target");
    if (path === "/oauth/token") {
      if (p.grant_type !== "authorization_code") return error("unsupported_grant_type");
      const key = hash(p.code ?? ""), g = codes.get(key);
      if (!g || p.client_id !== g.client || p.redirect_uri !== g.uri ||
          !/^[A-Za-z0-9._~-]{43,128}$/.test(p.code_verifier ?? "") ||
          hash(p.code_verifier) !== g.challenge) return error("invalid_grant");
      // Keep the code digest until grant expiry. A verified replay after redemption
      // invalidates its bearer. Never let two concurrent requests mint tokens.
      if (g.tokenHash) { drop(g); return error("invalid_grant"); }
      if (g.redeeming) return error("invalid_grant");
      g.redeeming = true;
      if (!await valid(g, ip)) { drop(g); return error("invalid_grant"); }
      const access = secret();
      g.until = Math.min(g.expires, Date.now() + 60 * minute);
      g.tokenHash = hash(access);
      tokens.set(g.tokenHash, g);
      return json(200, { access_token: access, token_type: "Bearer",
        expires_in: Math.floor((g.until - Date.now()) / 1000), scope: g.scopes.join(" ") });
    }

    let requested;
    if (path === "/oauth/authorize") {
      if (!clients.get(p.client_id)?.uris.includes(p.redirect_uri) || p.response_type !== "code" ||
          p.code_challenge_method !== "S256" || !/^[\w-]{43}$/.test(p.code_challenge ?? "") ||
          (p.state?.length ?? 0) > 1024 || (p.response_mode && p.response_mode !== "query")) return error();
      requested = (p.scope ?? scopes[0]).split(" ");
      if (!requested.includes(scopes[0]) || !requested.every(s => scopes.includes(s))) return error("invalid_scope");
    }
    const token = mobileToken(req);
    const user = await session(token, ip);
    if (!user) {
      if (!get) return error("access_denied", 403);
      return page(`<p><a href="${escape(req.url)}">Continue with your Pressure One session</a></p>
        <p>If needed, <a href="/" target="_blank" rel="noopener">open Pressure One to sign in</a>, then return and continue.</p>`);
    }
    const { owner, expires } = user;
    if (get) {
      if (forms.size >= 2048) return error("temporarily_unavailable", 429);
      const csrf = secret();
      const ticket = { owner, sessionHash: hash(token), until: Date.now() + 5 * minute, path };
      const field = hidden("csrf", csrf);
      if (path === "/oauth/grants") {
        const items = [...grants.values()].filter(g => g.owner === owner).map(g =>
          `<li>${escape(g.name)} (slot ${g.slot + 1}) · ${escape(g.uri)} · ${g.scopes.join(", ")}
            <form method="post" action="/oauth/disconnect">${field}${hidden("grant", g.id)}
            <button>Disconnect</button></form></li>`);
        forms.set(csrf, ticket);
        return page(`<h2>Project connections</h2>
          <p>Copy this connector URL into your MCP client, then choose one project and review permissions.</p>
          <p><code>${escape(resource)}</code></p>` + (items.length ? "<ul>" + items.join("") + "</ul>" : "<p>No connections.</p>"));
      }
      const ids = Array.from({ length: 8 }, (_, i) => owner + "/" + i);
      const rows = await projects.find({ owner, _id: { $in: ids } },
        { projection: { name: 1, slot: 1, revision: 1 } }).sort({ slot: 1 }).toArray();
      const choices = rows.filter(r => Number.isInteger(r.slot) && r.slot >= 0 && r.slot < 8 && ids[r.slot] === r._id &&
        typeof r.revision === "string" && r.revision).map(({ name, slot, revision }) => ({ name, slot, revision }));
      if (!choices.length) return page('<p>Save a project in <a href="/">Pressure One</a> first.</p>');
      forms.set(csrf, { ...ticket, choices, client: p.client_id, uri: p.redirect_uri,
        challenge: p.code_challenge, state: p.state, canEdit: requested.includes(scopes[1]) });
      return page(`<h2>Connect one saved project</h2>
        <p>Only continue if you started this request. The callback is <strong>${escape(p.redirect_uri)}</strong>.</p>
        <p>Allow this client to read the selected project for up to one hour. Signing out or saving a new version in the browser ends access.</p>
        <form method="post" action="/oauth/consent">${field}
        <fieldset><legend>Select a project</legend>${choices.map(r =>
          `<p><label><input type="radio" name="slot" value="${r.slot}" required> ${r.slot + 1}. ${escape(r.name)}</label></p>`).join("")}</fieldset>
        ${requested.includes(scopes[1]) ? '<p><label><input type="checkbox" name="edit" value="1"> Also allow non-destructive mix edits</label></p>' : ""}
        <button name="decision" value="allow">Allow access</button>
        <button name="decision" value="deny" formnovalidate>Deny</button></form>
        <p><a href="/oauth/grants">Manage connections</a></p>`, " " + new URL(p.redirect_uri).origin);
    }

    const ticket = forms.get(p.csrf);
    if (!ticket || ticket.owner !== owner || ticket.sessionHash !== hash(token) || ticket.until <= Date.now() ||
        ticket.path !== (path === "/oauth/disconnect" ? "/oauth/grants" : "/oauth/authorize"))
      return error("access_denied", 403);
    forms.delete(p.csrf);
    if (path === "/oauth/disconnect") {
      const g = grants.get(p.grant);
      if (g?.owner === owner) drop(g);
      return redirect("/oauth/grants");
    }
    const { client, uri, state, challenge, canEdit, choices } = ticket;
    const target = new URL(uri);
    target.searchParams.set("iss", origin);
    if (state !== undefined) target.searchParams.set("state", state);
    if (p.decision === "deny") {
      target.searchParams.set("error", "access_denied");
      return redirect(target.href);
    }
    const choice = choices.find(r => String(r.slot) === p.slot);
    if (p.decision !== "allow" || !choice || (p.edit !== undefined && (!canEdit || p.edit !== "1"))) return error();
    const { slot, revision, name } = choice;
    if (!await matches({ owner, slot, revision }, false)) return error("invalid_grant", 409);
    if (grants.size >= 4096 || [...grants.values()].filter(g => g.owner === owner).length >= 32)
      return error("temporarily_unavailable", 429);
    const code = secret();
    const grant = { id: secret(), owner, slot, revision, name, token, client, uri, challenge,
      scopes: p.edit ? [...scopes] : [scopes[0]], expires, until: Math.min(expires, Date.now() + minute),
      codeHash: hash(code) };
    grants.set(grant.id, grant);
    codes.set(grant.codeHash, grant);
    target.searchParams.set("code", code);
    return redirect(target.href);
  }
  return { route, authorize };
}
