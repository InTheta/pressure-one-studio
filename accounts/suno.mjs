// SPDX-License-Identifier: GPL-3.0-or-later
// Pinned from https://api.suno.com/.well-known/oauth-protected-resource/mcp
// and the issuer's RFC 8414 authorization server metadata.
import { createHash, randomBytes } from "node:crypto";

const issuer = "https://studio-api-prod.suno.com/api/v2/external/oauth";
const resource = "https://api.suno.com/mcp";
const apiScope = "api:v0 library:read profile:read";
const allowedGrants = new Set([
  "api:v0 library:read profile:read",
  "api:v0 library:read profile:read visuals",
]);
const hash = value => createHash("sha256").update(value).digest("base64url");
const nonce = () => randomBytes(32).toString("base64url");

export function clientMetadata(origin) {
  return { client_id: origin + "/suno-client.json", client_name: "Pressure One",
    client_uri: origin + "/", redirect_uris: [origin + "/api/auth/callback/suno"],
    grant_types: ["authorization_code"], response_types: ["code"],
    token_endpoint_auth_method: "none", scope: apiScope };
}

export async function boundedJson(response, limit, eventId) {
  if (!response.ok) throw Error();
  const stream = response.headers.get("content-type")?.startsWith("text/event-stream");
  const reader = response.body.getReader();
  const decoder = new TextDecoder();
  let data = "";
  try {
    while (true) {
      const { value, done } = await reader.read();
      if (done) break;
      limit -= value.length;
      if (limit < 0) throw Error();
      data += decoder.decode(value, { stream: true });
      if (stream) {
        const events = data.split(/\r?\n\r?\n/);
        data = events.pop();
        for (const event of events) {
          const payload = event.split(/\r?\n/).filter(line => line.startsWith("data:"))
            .map(line => line.slice(5)).join("\n");
          if (payload && eventId) {
            const message = JSON.parse(payload);
            if (message.id === eventId) return message;
          }
        }
      }
    }
    if (!stream) return JSON.parse(data + decoder.decode());
    throw Error();
  } finally { await reader.cancel(); }
}

async function library(request, token) {
  const signal = AbortSignal.timeout(5500);
  const headers = { authorization: "Bearer " + token, accept: "application/json, text/event-stream",
    "content-type": "application/json" };
  async function rpc(id, method, params) {
    const response = await request(resource, { method: "POST", headers: { ...headers },
      body: JSON.stringify({ jsonrpc: "2.0", id, method, params }), redirect: "error", signal });
    if (!response.ok) {
      await response.body?.cancel();
      // Only fixed stage names and status codes may leave the provider boundary.
      const stage = id === 1 ? "initialize" : id === 2 ? "list" : "ready";
      throw Object.assign(Error("Suno unavailable"), { stage, status: response.status });
    }
    if (!id) {
      await response.body?.cancel();
      if (!response.ok) throw Error();
      return;
    }
    const message = await boundedJson(response, 1024 * 1024, id);
    if (message.id !== id || !message.result || message.result.isError) throw Error();
    if (id === 1 && response.headers.has("mcp-session-id"))
      headers["mcp-session-id"] = response.headers.get("mcp-session-id");
    return message.result;
  }
  const init = await rpc(1, "initialize", { protocolVersion: "2025-06-18", capabilities: {},
    clientInfo: { name: "Pressure One", version: "1" } });
  if (!["2025-06-18", "2025-03-26"].includes(init.protocolVersion)) throw Error();
  headers["mcp-protocol-version"] = init.protocolVersion;
  await rpc(undefined, "notifications/initialized");
  const result = await rpc(2, "tools/call", { name: "library-list", arguments: { limit: 10 } });
  const page = result.structuredContent ?? JSON.parse(result.content.find(x => x.type === "text").text);
  if (!Array.isArray(page.items)) throw Error();
  return page.items.slice(0, 10).map(row => ({
    title: typeof row.title === "string" && row.title.trim() ? row.title.slice(0, 160) : "Untitled",
    style: typeof row.metadata?.style === "string" ? row.metadata.style.trim().slice(0, 512) || null : null,
    duration: [row.duration_seconds, row.duration_s, row.duration, row.metadata?.duration_s, row.metadata?.duration]
      .find(seconds => Number.isFinite(seconds) && seconds > 0 && seconds <= 86400) ?? null,
    url: typeof row.song_url === "string" && /^https:\/\/suno\.com\/song\/[\w-]{1,128}$/.test(row.song_url)
      ? row.song_url : null,
  }));
}

// Bound to one authenticated session. No database, refresh tokens or cross-device grants.
export function sunoSessions(origin, request = fetch) {
  const records = new Map();
  const client = clientMetadata(origin);
  function sweep() {
    for (const [id, value] of records) if (value.until <= Date.now()) records.delete(id);
  }
  const timer = setInterval(sweep, 60000);
  timer.unref();
  async function revoke(token) {
    try {
      const response = await request(issuer + "/revoke_token/", { method: "POST", redirect: "error",
        signal: AbortSignal.timeout(3000), body: new URLSearchParams({ client_id: client.client_id, token }) });
      await response.body?.cancel();
      return response.ok;
    } catch { return false; }
  }
  return async (session, owner, expires, { action, state, code, apiAccess }) => {
    if (!session) return { error: "session" };
    const id = hash(session);
    const entry = records.get(id);
    if (entry && entry.owner !== owner && action !== "logout") return { error: "session" };
    if (entry && entry.until <= Date.now()) records.delete(id);
    const current = records.get(id);
    if (action === "sunoStatus") return { available: true, connected: !!current?.token };
    if (action === "sunoDisconnect" || action === "logout") {
      records.delete(id);
      return { connected: false, revoked: !current?.token || await revoke(current.token) };
    }
    if (action === "sunoStart" && apiAccess === true && !current?.token && records.size < 4096) {
      const verifier = nonce();
      const pending = { owner, verifier, scope: apiScope, state: nonce(), until: Math.min(expires, Date.now() + 300000) };
      records.set(id, pending);
      const params = new URLSearchParams({ client_id: client.client_id, response_type: "code",
        redirect_uri: client.redirect_uris[0], resource, scope: pending.scope, state: pending.state,
        code_challenge_method: "S256", code_challenge: hash(verifier) });
      return { url: issuer + "/authorize/?" + params };
    }
    if (action === "sunoFinish" && current?.verifier && state === current.state &&
        typeof code === "string" && code.length && code.length <= 1500) {
      const verifier = current.verifier;
      delete current.verifier;
      try {
        const body = new URLSearchParams({ grant_type: "authorization_code", client_id: client.client_id,
          redirect_uri: client.redirect_uris[0], code, code_verifier: verifier, resource });
        const data = await boundedJson(await request(issuer + "/token/", { method: "POST", body,
          redirect: "error", signal: AbortSignal.timeout(5000) }), 32768);
        const granted = data.scope === undefined ? undefined :
          typeof data.scope === "string" ? [...new Set(data.scope.trim().split(/ +/).filter(Boolean))].sort().join(" ") : null;
        if (typeof data.access_token !== "string" || !/^\S{1,16384}$/.test(data.access_token) ||
            data.token_type?.toLowerCase() !== "bearer" ||
            (granted !== undefined && !allowedGrants.has(granted)) ||
            !Number.isFinite(data.expires_in) || data.expires_in <= 0 || records.get(id) !== current ||
            current.until <= Date.now()) throw Error();
        records.set(id, { owner, token: data.access_token,
          until: Math.min(expires, Date.now() + Math.min(data.expires_in, 3600) * 1000) });
        return { connected: true };
      } catch {
        if (records.get(id) === current) records.delete(id);
      }
    }
    if (action === "sunoLibrary" && current?.token && !(current.next > Date.now())) {
      current.next = Date.now() + 6000;
      try {
        const songs = await library(request, current.token);
        if (records.get(id) === current && current.until > Date.now()) return { songs };
      } catch (error) {
        if (records.get(id) !== current) return { error: "suno" };
        if (error.status === 401) {
          records.delete(id);
          return { connected: false, issue: "reconnect", stage: error.stage };
        }
        if (error.stage) return { connected: true, issue: "provider", stage: error.stage, status: error.status };
        return { connected: true, issue: "response" };
      }
    }
    return { error: "suno" };
  };
}
