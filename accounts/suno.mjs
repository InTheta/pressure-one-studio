// SPDX-License-Identifier: GPL-3.0-or-later
// Pinned from https://api.suno.com/.well-known/oauth-protected-resource/mcp
// and the issuer's RFC 8414 authorization server metadata.
import { inspectAudio, budget } from "../site/mobile/wav.mjs";
import { createHash, randomBytes, randomUUID } from "node:crypto";

const issuer = "https://studio-api-prod.suno.com/api/v2/external/oauth";
const resource = "https://api.suno.com/mcp";
const apiScope = "api:v0 library:read profile:read";
const creditScope = "api:v0 credits:spend library:read profile:read";
const allowedGrants = new Set([
  "api:v0 library:read profile:read",
  "api:v0 library:read profile:read visuals",
]);
const hash = value => createHash("sha256").update(value).digest("base64url");
const nonce = () => randomBytes(32).toString("base64url");

export function clientMetadata(origin, creditAccess = false, downloadAccess = false) {
  const scope = [creditAccess ? creditScope : apiScope, ...(downloadAccess ? ["download"] : [])].join(" ").split(" ").sort().join(" ");
  const route = downloadAccess ? (creditAccess ? "/suno-studio-client.json" : "/suno-import-client.json") :
    creditAccess ? "/suno-actions-client.json" : "/suno-client.json";
  return { client_id: origin + route, client_name: "Pressure One",
    client_uri: origin + "/", redirect_uris: [origin + "/api/auth/callback/suno"],
    grant_types: ["authorization_code"], response_types: ["code"],
    token_endpoint_auth_method: "none", scope };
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

async function connect(request, token, timeout = 5500) {
  const signal = AbortSignal.timeout(timeout);
  const headers = { authorization: "Bearer " + token, accept: "application/json, text/event-stream",
    "content-type": "application/json" };
  async function rpc(id, method, params, refusal = false) {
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
    // Fifty songs with lyrics, sent as both structured data and text, can pass 1 MiB.
    const message = await boundedJson(response, 4 * 1024 * 1024, id);
    if (message.id !== id || !message.result || (message.result.isError && !refusal)) throw Error();
    if (id === 1 && response.headers.has("mcp-session-id"))
      headers["mcp-session-id"] = response.headers.get("mcp-session-id");
    return message.result;
  }
  const init = await rpc(1, "initialize", { protocolVersion: "2025-06-18", capabilities: {},
    clientInfo: { name: "Pressure One", version: "1" } });
  if (!["2025-06-18", "2025-03-26"].includes(init.protocolVersion)) throw Error();
  headers["mcp-protocol-version"] = init.protocolVersion;
  await rpc(undefined, "notifications/initialized");
  let sequence = 1;
  return {
    async call(name, args) {
      const result = await rpc(++sequence, "tools/call", { name, arguments: args });
      return result.structuredContent ?? JSON.parse(result.content.find(x => x.type === "text").text);
    },
    // A download refusal can be a tool error that carries the reason. Its data never counts as a file.
    async download(args) {
      const result = await rpc(++sequence, "tools/call", { name: "audio-download", arguments: args }, true);
      let data = result.structuredContent;
      try { data ??= JSON.parse(result.content.find(x => x.type === "text").text); }
      catch { if (!result.isError) throw Error(); }
      return { data: data ?? {}, refused: !!result.isError };
    },
    async discover() {
      const tools = new Map();
      let cursor;
      for (let page = 0; page < 6; page++) {
        const result = await rpc(++sequence, "tools/list", cursor ? { cursor } : {});
        for (const tool of result.tools) tools.set(tool.name, tool.inputSchema);
        cursor = result.nextCursor;
        if (!cursor) return tools;
      }
      throw Error();
    },
  };
}

// Suno accepts at most 50 songs a page. The page count only stops a runaway list.
const pageSize = 50, pageLimit = 200;
// One provider page. The cursor stays here; the browser gets a random token for it.
// Keep provider analysis separate from style prose and user project settings.
function musicalTags(row) {
  const fields = [row, row.metadata].filter(Boolean);
  const bpm = fields.flatMap(item => [item.bpm, item.tempo])
    .filter(value => typeof value === "number" || (typeof value === "string" && /^\d{1,3}(\.\d+)?$/.test(value.trim())))
    .map(Number).find(value => value >= 20 && value <= 400);
  const key = fields.flatMap(item => [item.musical_key, item.key_signature, item.key])
    .find(value => typeof value === "string" && /^[a-g][#b♯♭]?(?:\x20?(?:m|maj|min|major|minor))?$/i.test(value.trim()));
  return { ...(bpm ? { bpm } : {}), ...(key ? { musicalKey: key.trim() } : {}) };
}

async function library(request, token, { cursor, seen = [] } = {}) {
  const page = await (await connect(request, token, 12000)).call("library-list", { limit: pageSize, ...(cursor ? { cursor } : {}) });
  if (!Array.isArray(page.items)) throw Error();
  const next = page.next_cursor;
  const more = next !== undefined && next !== null && next !== "";
  const visited = cursor ? [...seen, cursor] : [];
  // A repeated or malformed cursor, or a very long list, ends here instead of looping.
  const valid = typeof next === "string" && next.length <= 8192 && !visited.includes(next) && visited.length + 1 < pageLimit;
  const songs = page.items.slice(0, pageSize).map(row => ({
    ...musicalTags(row),
    ...(uuid(row.id) ? { id: row.id, groups: groupIds(row) } : {}),
    title: typeof row.title === "string" && row.title.trim() ? row.title.slice(0, 160) : "Untitled",
    style: typeof row.metadata?.style === "string" ? row.metadata.style.trim().slice(0, 512) || null : null,
    duration: [row.duration_seconds, row.duration_s, row.duration, row.metadata?.duration_s, row.metadata?.duration]
      .find(seconds => Number.isFinite(seconds) && seconds > 0 && seconds <= 86400) ?? null,
    url: typeof row.song_url === "string" && /^https:\/\/suno\.com\/song\/[\w-]{1,128}$/.test(row.song_url)
      ? row.song_url : null,
  }));
  return { songs, ...(more && valid ? { following: { cursor: next, seen: visited } } : {}), ...(more && !valid ? { limited: true } : {}) };
}

// Bound to one authenticated session. No database, refresh tokens or cross-device grants.
export function sunoSessions(origin, request = fetch) {
  const records = new Map();
  function sweep() {
    for (const [id, value] of records) if (value.until <= Date.now()) records.delete(id);
  }
  const timer = setInterval(sweep, 60000);
  timer.unref();
  async function revoke(token, client) {
    try {
      const response = await request(issuer + "/revoke_token/", { method: "POST", redirect: "error",
        signal: AbortSignal.timeout(3000), body: new URLSearchParams({ client_id: client.client_id, token }) });
      await response.body?.cancel();
      return response.ok;
    } catch { return false; }
  }
  return async (session, owner, expires, body, authorized = async () => false) => {
    const { action, state, code, apiAccess } = body;
    if (!session) return { error: "session" };
    const id = hash(session);
    const entry = records.get(id);
    if (entry && entry.owner !== owner && action !== "logout") return { error: "session" };
    if (entry && entry.until <= Date.now()) records.delete(id);
    const current = records.get(id);
    const elevated = action === "sunoStart" ? body.creditAccess === true : !!current?.creditAccess;
    const download = action === "sunoStart" ? body.downloadAccess === true : !!current?.downloadAccess;
    const client = clientMetadata(origin, elevated, download);
    const grant = {...(elevated ? {creditAccess:true} : {}), ...(download ? {downloadAccess:true} : {})};
    if (action === "sunoStatus") return { available: true, connected: !!current?.token, ...grant };
    if (action === "sunoDisconnect" || action === "logout") {
      records.delete(id);
      return { connected: false, revoked: !current?.token || await revoke(current.token, client) };
    }
    if (action === "sunoStart" && apiAccess === true && !current?.token && records.size < 4096) {
      const verifier = nonce();
      const pending = { owner, verifier, scope: client.scope, ...grant, state: nonce(), until: Math.min(expires, Date.now() + 300000) };
      records.set(id, pending);
      const params = new URLSearchParams({ client_id: client.client_id, response_type: "code",
        redirect_uri: client.redirect_uris[0], resource, scope: pending.scope, state: pending.state,
        code_challenge_method: "S256", code_challenge: hash(verifier) });
      return { url: issuer + "/authorize/?" + params, ...grant };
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
            (elevated || download ? ![client.scope, client.scope + " visuals"].includes(granted)
              : granted !== undefined && !allowedGrants.has(granted)) ||
            !Number.isFinite(data.expires_in) || data.expires_in <= 0 || records.get(id) !== current ||
            current.until <= Date.now()) throw Error();
        records.set(id, { owner, token: data.access_token, ...grant, songs: new Map(), pages: new Map(), kept: [],
          until: Math.min(expires, Date.now() + Math.min(data.expires_in, 3600) * 1000) });
        return { connected: true, ...grant };
      } catch {
        if (records.get(id) === current) records.delete(id);
      }
    }
    if (action === "sunoLibrary" && current?.token) {
      const page = body.page === undefined ? undefined : current.pages.get(body.page);
      if (body.page !== undefined && !page) return { connected: true, issue: "stale" };
      const load = async from => {
        const { following, ...result } = await library(request, current.token, from);
        if (following) {
          result.next = nonce();
          current.pages.set(result.next, following);
          if (current.pages.size > 2 * pageLimit) current.pages.delete(current.pages.keys().next().value);
        }
        return result;
      };
      let read;
      if (page) {
        // Repeated clicks, lost responses and a second tab share one read of each page.
        if (!page.read) {
          if (!admit(current, "pageReads", 30)) return { connected: true, issue: "limit" };
          page.read = load(page);
          // Older results are read again when asked for, not held in memory.
          current.kept.push(page);
          if (current.kept.length > 8) delete current.kept.shift().read;
        }
        read = page.read;
      } else {
        // The original studio and OAuth return tab can open together. Share the
        // same bounded read during cooldown, scoped to this exact grant.
        if (!current.libraryRead || current.next <= Date.now()) {
          current.next = Date.now() + 6000;
          current.libraryRead = load();
        }
        read = current.libraryRead;
      }
      try {
        const result = await read;
        if (records.get(id) === current && current.until > Date.now()) {
          for (const song of result.songs) if (song.id) remember(current, song);
          return { ...result, ...grant };
        }
      } catch (error) {
        // Only a failed page can be asked for again.
        if (page?.read === read) delete page.read;
        if (records.get(id) !== current) return { error: "suno" };
        if (error.status === 401) {
          records.delete(id);
          return { connected: false, issue: "reconnect", stage: error.stage };
        }
        if (error.stage) return { connected: true, issue: "provider", stage: error.stage, status: error.status };
        return { connected: true, issue: "response" };
      }
    }
    if (current?.token && ["sunoImport", "sunoCapabilities", "sunoInfo", "sunoStems", "sunoReview", "sunoCommit"].includes(action)) {
      const valid = () => records.get(id) === current && current.until > Date.now();
      try {
        const result = await operation(request, current, body, async () => await authorized() && valid());
        if (valid()) return result;
      } catch { /* never expose provider errors */ }
    }
    return { error: "suno" };
  };
}

const uuid = id => typeof id === "string" && /^[\da-f]{8}-[\da-f]{4}-[\da-f]{4}-[\da-f]{4}-[\da-f]{12}$/i.test(id);
const clean = value => typeof value === "string" ? value.trim().slice(0, 160) : "";
const stemGroupId = id => uuid(id) || (typeof id === "string" && id.startsWith("stemgrp_") && uuid(id.slice(8)));
function groupIds(row) {
  const values = [row.stem_group_id];
  for (const key of ["stem_group_ids", "stem_groups"]) {
    if (Array.isArray(row[key])) for (const group of row[key].slice(0, 12))
      values.push(group?.group_id ?? group?.id ?? group);
  }
  return [...new Set(values.filter(stemGroupId))].slice(0, 12);
}
function admit(current, key, limit) {
  current[key] = (current[key] ?? []).filter(t => t > Date.now() - 60000);
  return current[key].length < limit && !!current[key].push(Date.now());
}
// Room for every page a list can show, plus stems and new takes.
function remember(current, song) {
  const prior = current.songs.get(song.id);
  const groups = [...new Set([...(song.groups || []), ...(prior?.groups || [])])].slice(0, 12);
  current.songs.delete(song.id);
  current.songs.set(song.id, { title: song.title || prior?.title || "Untitled", groups });
  if (current.songs.size > pageSize * pageLimit + 2000) current.songs.delete(current.songs.keys().next().value);
  song.groups = groups;
}

// Require the advertised argument names and reject tools needing additional inputs.
// No provider URL, tool name, credit amount or idempotency key comes from the browser.
function supports(tools, name, keys) {
  const schema = tools.get(name);
  return schema?.type === "object" && keys.every(key => Object.hasOwn(schema.properties ?? {}, key)) &&
    (schema.required ?? []).every(key => keys.includes(key));
}
// Only models Suno reports for this account, and only while audio-create takes a model.
// Omitting the argument leaves the choice to Suno, which does not name its default here.
function songModels(tools, allowed) {
  const schema = tools.get("audio-create")?.properties?.model;
  const field = [schema, ...(Array.isArray(schema?.anyOf) ? schema.anyOf : [])]
    .find(s => [s?.type].flat().includes("string"));
  if (!field || !Array.isArray(allowed)) return [];
  return [...new Set(allowed)].filter(id => typeof id === "string" && /^[\w.-]{1,64}$/.test(id) &&
    (!Array.isArray(field.enum) || field.enum.includes(id))).slice(0, 30);
}
async function capabilities(client, tools, creditAccess) {
  const info = supports(tools, "audio-retrieve", ["id"]);
  const stems = supports(tools, "audio-stems-retrieve", ["id", "group_id"]);
  const result = { info, stems, modes: [], models: [], generate: false, credits: null };
  if (!creditAccess || !supports(tools, "account-usage", [])) return result;
  const usage = await client.call("account-usage", {});
  const balance = usage.suno_account?.credits_remaining;
  if (!Number.isSafeInteger(balance) || balance < 0 || !Array.isArray(usage.features)) return result;
  result.credits = balance;
  result.models = songModels(tools, usage.allowed_models);
  result.generate = balance > 0 && usage.features.includes("generate.simple") &&
    supports(tools, "audio-create", ["description", "idempotency_key"]);
  const has = name => usage.features.includes(name);
  const canCreate = (name, key) => balance > 0 && info && supports(tools,name,[key,"idempotency_key"]);
  result.custom = has("generate.custom") && canCreate("audio-create","lyrics");
  result.advanced = has("controls.advanced");
  result.speech = canCreate("speech-create","script") || canCreate("speech-create","prompt");
  result.voices = has("voices") && supports(tools,"voices-list",["collection","limit"]);
  // A price outage disables sounds and splits but leaves explicit unquoted generation available.
  const costs = supports(tools,"audio-costs",[]) ? await client.call("audio-costs",{}).catch(()=>({})) : {};
  const sound = costs.sound;
  if (canCreate("sounds-create","description") && Number.isSafeInteger(sound?.default_cost) &&
      sound.default_cost > 0 && sound.default_cost * 2 <= balance &&
      Array.isArray(sound.model_specific_costs) && !sound.model_specific_costs.length)
    result.soundCost = sound.default_cost * 2;
  if (!info || !stems || !usage.features.includes("generate.stems") ||
      !supports(tools, "audio-stems-create", ["id", "mode", "idempotency_key"]) ||
      !supports(tools, "audio-costs", [])) return result;
  const options = tools.get("audio-stems-create").properties.mode.enum;
  for (const mode of ["two", "twelve"]) {
    const rate = costs[mode + "_stem_split"];
    if (Array.isArray(options) && options.includes(mode) && Number.isSafeInteger(rate?.default_cost) &&
        rate.default_cost > 0 && Array.isArray(rate.model_specific_costs) && !rate.model_specific_costs.length)
      result.modes.push({ mode, cost: rate.default_cost });
  }
  return result;
}

// Creation is a whitelist of typed fields. Both review and commit must match the
// current tool schema. Never pass unreviewed browser keys on to a provider.
function creation(draft, tools, caps) {
  const {operation, suno:fields} = draft;
  if (!fields || typeof fields !== "object" || Array.isArray(fields)) throw Error();
  const args = {};
  function text(key,max) {
    if (!Object.hasOwn(fields,key)) return;
    const value=fields[key];
    if (typeof value !== "string" || !value.trim() || [...value].length > max) throw Error();
    args[key]=value.trim();
  }
  function flag(key) {
    if (!Object.hasOwn(fields,key)) return;
    if (typeof fields[key] !== "boolean") throw Error();
    args[key]=fields[key];
  }
  function number(key,min,max) {
    if (!Object.hasOwn(fields,key)) return;
    if (!Number.isInteger(fields[key]) || fields[key]<min || fields[key]>max) throw Error();
    args[key]=fields[key];
  }
  let name, cost=null;
  text("title",256);
  if (operation === "custom" && caps.custom) {
    name="audio-create";
    text("lyrics",5000);
    text("style",1000);
    text("negative_style",1000);
    flag("instrumental");
    if ((!args.lyrics && !(args.instrumental && args.style)) || (args.lyrics && args.instrumental)) throw Error();
    if (Object.hasOwn(fields,"model")) {
      if (!caps.models.includes(fields.model)) throw Error();
      args.model=fields.model;
    }
    if (args.negative_style && !caps.advanced) throw Error();
    if (Object.hasOwn(fields,"controls")) {
      const values=fields.controls;
      if (!caps.advanced || !values || typeof values!=="object" || Array.isArray(values)) throw Error();
      args.controls={};
      for (const [k,v] of Object.entries(values)) {
        if (!["weirdness","style_influence"].includes(k) || !Number.isFinite(v) || v<0 || v>1) throw Error();
        args.controls[k]=v;
      }
      if (!Object.keys(args.controls).length) throw Error();
    }
  } else if (operation === "sounds" && caps.soundCost) {
    name="sounds-create";
    cost=caps.soundCost;
    text("description",500);
    text("key",3);
    number("tempo",1,300);
    flag("loop");
    if (!args.description || (args.key && !/^[A-G]#?m?$/.test(args.key))) throw Error();
    if (args.key && /^[BE]#/.test(args.key)) throw Error();
  } else if (operation === "speech" && caps.speech) {
    name="speech-create";
    flag("backing_music");
    text("script",5000);
    text("prompt",args.backing_music?2887:2947);
    text("style",1000);
    number("duration",15,360);
    if (!!args.script===!!args.prompt || (args.style && args.prompt)) throw Error();
  } else throw Error();
  if (name!=="sounds-create") text("voice_id",128);
  if (args.voice_id && (!caps.voices || args.instrumental)) throw Error();
  if (Object.keys(fields).length!==Object.keys(args).length ||
      !supports(tools,name,[...Object.keys(args),"idempotency_key"])) throw Error();
  return { name, args, cost };
}

async function ownVoices(client) {
  const page=await client.call("voices-list",{collection:"own",limit:20});
  const voices=page.voices ?? page.items;
  if (!Array.isArray(voices)) throw Error();
  return voices.slice(0,20).filter(v=>typeof v?.id==="string" && /^[a-zA-Z0-9_-]{1,128}$/.test(v.id) &&
    (!v.status || v.status==="ready")).map(v=>({id:v.id,name:clean(v.name ?? v.title) || "Voice "+v.id.slice(0,8)}));
}

async function details(client, current, id) {
  const song = current.songs.get(id);
  if (!song) throw Error();
  const row = await client.call("audio-retrieve", { id });
  if (row.id !== id) throw Error();
  const result = { ...musicalTags(row), id, title: clean(row.title) || song.title, status: clean(row.status),
    model: clean(row.metadata?.model), style: clean(row.metadata?.style), groups: groupIds(row) };
  const seconds = [row.duration_seconds,row.duration_s,row.duration,row.metadata?.duration_s,row.metadata?.duration]
    .find(s => Number.isFinite(s) && s > 0 && s <= 86400);
  result.canSplit = row.status === "complete" && row.can_use !== false && seconds <= 960 &&
    !row.stem_type && !row.metadata?.stem_type && !row.stem_group_id;
  if (typeof row.song_url === "string" && /^https:\/\/suno\.com\/song\/[\w-]{1,128}$/.test(row.song_url))
    result.url = row.song_url;
  remember(current, result);
  return result;
}

// Reason codes also handled by the desktop library. Anything else stays "unavailable".
function refusalIssue(data) {
  const reason = data.reason ?? data.code;
  if (["plan_required","format_unsupported"].includes(reason)) return "plan";
  if (["no_permission","forbidden","permission_denied"].includes(reason)) return "denied";
  if (["quota_exhausted","daily_limit_exceeded","rate_limited"].includes(reason)) return "quota";
  if (["unauthorized","unauthenticated","invalid_token"].includes(reason)) return "permission";
}
// The browser supplies only an ID already returned for this grant and a format. Neither
// the provider token nor the temporary download URL leaves the account service.
async function locate(client, id, format, authorized) {
  // Never sends confirm. Without it Suno answers requires_credit instead of unlocking.
  const {data:result, refused} = await client.download({id, format});
  if (result.status === "requires_credit") return {issue:"locked"};
  if (result.status === "processing") return {issue:"processing"};
  const issue = refusalIssue(result);
  if (issue) return {issue};
  // Another format than the one asked for is a failure, never a substitute.
  if (refused || result.status !== "ok" || result.format !== format || !await authorized()) throw Error();
  const url = new URL(result.url);
  if (url.protocol !== "https:" || url.username || url.password || url.port ||
    !["suno-data-uploads.s3.amazonaws.com","cdn1.suno.ai","cdn1.suno.com"].includes(url.hostname)) throw Error();
  return {url:url.href};
}
const isWav = bytes => bytes.toString("latin1",0,4) === "RIFF" && bytes.toString("latin1",8,12) === "WAVE";
async function importOwnAudio(request, url, format) {
  const response = await request(url,{redirect:"error",signal:AbortSignal.timeout(12000)});
  const size = Number(response.headers.get("content-length"));
  if (response.status !== 200 || !Number.isSafeInteger(size) || size < 45 || size > budget) {
    await response.body?.cancel();
    return {issue:size>budget?"size":"download"};
  }
  const chunks = [];
  let total = 0;
  for await (const chunk of response.body) {
    total += chunk.length;
    if (total > size) throw Error();
    chunks.push(chunk);
  }
  if (total !== size) throw Error();
  const bytes = Buffer.concat(chunks);
  if (format === "wav") {
    if (!isWav(bytes)) throw Error();
    // A complete WAV that Arrange cannot read can still be saved as a file.
    try { inspectAudio(bytes); } catch { return {issue:"unsupported"}; }
    return {audio:bytes.toString("base64"), format};
  }
  const info = inspectAudio(bytes);
  if (!info.mp3) throw Error();
  return {audio:bytes.subarray(info.start,info.end).toString("base64"), format};
}

// A full WAV does not fit one JSON reply. The browser asks for one bounded piece at a
// time, so every piece passes the session checks again and little is held in memory.
const pieceSize = 4 * 1024 * 1024, fileLimit = 160 * 1024 * 1024;
async function readPiece(request, current, { file: ticket, offset }, authorized) {
  const file = current.file;
  if (!file || file.ticket !== ticket || file.until <= Date.now()) return { issue: "expired" };
  if (!Number.isSafeInteger(offset) || offset < 0 || offset % pieceSize || offset >= (file.size ?? 1)) return { issue: "unavailable" };
  if (file.busy || !admit(current, "pieces", 90)) return { issue: "busy" };
  file.busy = true;
  let response;
  try {
    if (!current.downloadAccess || !await authorized()) return { issue: "permission" };
    response = await request(file.url, { redirect: "error", signal: AbortSignal.timeout(25000),
      headers: { range: "bytes=" + offset + "-" + (offset + pieceSize - 1), "accept-encoding": "identity" } });
    if ([403, 404, 410].includes(response.status)) return { issue: "expired" };
    let from = 0, to, size;
    if (response.status === 206)
      [from, to, size] = /^bytes (\d+)-(\d+)\/(\d+)$/.exec(response.headers.get("content-range")).slice(1).map(Number);
    else if (response.status === 200) {
      // Without range support only a file that fits one piece can be read.
      size = Number(response.headers.get("content-length"));
      to = size - 1;
    }
    if (!Number.isSafeInteger(size) || size < 45) throw Error();
    if (size > fileLimit) return { issue: "large" };
    const length = Math.min(pieceSize, size - offset);
    if (from !== offset || to !== offset + length - 1) throw Error();
    const etag = response.headers.get("etag");
    // Never join pieces of two different files.
    if (file.size !== undefined && (file.size !== size || file.etag !== etag)) return { issue: "expired" };
    const chunks = [];
    let total = 0;
    for await (const chunk of response.body) {
      total += chunk.length;
      if (total > length) throw Error();
      chunks.push(chunk);
    }
    if (total !== length) throw Error();
    const bytes = Buffer.concat(chunks);
    if (!offset && !(file.format === "wav" ? isWav(bytes)
      : bytes.toString("latin1",0,3) === "ID3" || (bytes[0] === 255 && (bytes[1] & 0xe0) === 0xe0))) throw Error();
    Object.assign(file, { size, etag });
    return { data: bytes.toString("base64"), size };
  } catch {
    return { issue: "unavailable" };
  } finally {
    file.busy = false;
    await response?.body?.cancel().catch(() => {});
  }
}

async function operation(request, current, body, authorized) {
  const { action, id, group } = body;
  const write = action === "sunoCommit", importing = action === "sunoImport";
  if (write && current.last && current.last.ticket === body.ticket) return current.last.receipt;
  if (importing && typeof body.file === "string") return readPiece(request, current, body, authorized);
  if (importing && current.busy) return { issue: "busy" };
  if (current.busy) throw Error();
  if (action === "sunoStems" && !current.songs.get(id)?.groups.includes(group)) throw Error();
  if (!admit(current, "reads", 24)) {
    if (importing) return { issue: "busy" };
    throw Error();
  }
  if ((write || action === "sunoReview") && !current.creditAccess) throw Error();
  const review = current.review;
  if (write && (!review || body.ticket !== review.ticket || review.until <= Date.now() ||
      body.approveCredits !== true || body.rights !== true ||
      (review.cost === null && body.acceptUnquoted !== true))) throw Error();
  current.busy = true;
  let sent = false;
  try {
    if (write || action === "sunoReview") delete current.review;
    if (importing && (!current.downloadAccess || !await authorized())) return {issue:"permission"};
    if (importing && (!uuid(id) || !current.songs.has(id))) return {issue:"unlisted"};
    // Clients from before the format choice send none and expect an MP3.
    const format = body.format ?? "mp3";
    if (importing && !["mp3","wav"].includes(format)) return {issue:"unavailable"};
    const client = await connect(request, current.token, importing ? 52000 : write ? 30000 : 14000);
    const tools = await client.discover();
    if (importing) {
      if (!supports(tools,"audio-download",["id","format"])) return {issue:"download"};
      const found = await locate(client,id,format,authorized);
      if (found.issue) return found;
      if (body.file !== true) return await importOwnAudio(request,found.url,format);
      // One file at a time. A new request replaces the last one.
      current.file = { ticket: nonce(), url: found.url, format, until: Date.now() + 600000 };
      return { file: current.file.ticket };
    }
    if (action === "sunoInfo" && supports(tools, "audio-retrieve", ["id"])) return await details(client, current, id);
    if (action === "sunoStems" && supports(tools, "audio-stems-retrieve", ["id", "group_id"])) {
      const row = await client.call("audio-stems-retrieve", { id, group_id: group });
      if ((row.group_id ?? row.id ?? group) !== group || (row.source_audio_id && row.source_audio_id !== id)) throw Error();
      const stems = (row.stems ?? []).slice(0,24).filter(s => uuid(s.audio_id)).map(s => ({
        id:s.audio_id, part: clean(s.stem_type ?? s.part ?? s.type ?? s.name), take: ["1","2"].includes(String(s.take)) ? String(s.take) : "",
        status: clean(s.status), url: typeof s.song_url === "string" &&
          /^https:\/\/suno\.com\/song\/[\w-]{1,128}$/.test(s.song_url) ? s.song_url : null,
      }));
      for (const stem of stems) remember(current,{id:stem.id,title:stem.part});
      return { status: clean(row.status), stems };
    }
    if (action === "sunoStems" || action === "sunoInfo") throw Error();
    const caps = await capabilities(client, tools, current.creditAccess);
    if (action === "sunoCapabilities") {
      if (body.listVoices === true && caps.voices) caps.ownVoices = await ownVoices(client).catch(()=>[]);
      return caps;
    }
    if (!write && action !== "sunoReview") throw Error();
    const draft = write ? review.draft : body;
    // A model withdrawn since the review needs a fresh one, never a substitute.
    const reviewedModel = write ? draft.suno?.model ?? draft.model : undefined;
    if (reviewedModel !== undefined && !caps.models.includes(reviewedModel)) return { issue: "changed" };
    let name, args, cost, title, voice;
    if (draft.operation !== undefined) {
      ({name,args,cost} = creation(draft,tools,caps));
      if (args.voice_id) {
        voice = (await ownVoices(client)).find(v=>v.id===args.voice_id)?.name;
        if (!voice) throw Error();
      }
    } else if (draft.mode === undefined && typeof draft.description === "string" && caps.generate) {
      const description = draft.description.trim();
      if (!description || description.length > 400 || Buffer.byteLength(description) > 1400) throw Error();
      name = "audio-create";
      args = { description };
      if (draft.model !== undefined) {
        if (!caps.models.includes(draft.model) ||
            !supports(tools,name,["description","model","idempotency_key"])) throw Error();
        args.model = draft.model;
      }
      // audio-costs does not quote simple generation. Never substitute a sound or stem price.
      cost = null;
    } else {
      const offer = caps.modes.find(m => m.mode === draft.mode);
      if (!offer || offer.cost > caps.credits) return { issue: "unavailable" };
      const song = await details(client, current, draft.id);
      if (!song.canSplit) return { issue: "unavailable" };
      title = song.title;
      name = "audio-stems-create";
      args = { id: draft.id, mode: draft.mode };
      cost = offer.cost;
    }
    if (!write) {
      const ticket = nonce();
      const reviewed = draft.operation ? {operation:draft.operation, suno:args} : args;
      current.review = { ticket, draft:reviewed, title, voice, cost, key: randomUUID(), until: Date.now() + 120000 };
      if (draft.operation) return { ticket, ...reviewed, voice, cost, credits:caps.credits };
      return { ticket, ...args, title, cost, credits: caps.credits };
    }
    if (review.cost !== cost || review.title !== title || review.voice !== voice || !await authorized() || review.until <= Date.now())
      return { issue: "changed" };
    // Consume before submission. A lost response can only recover this receipt, never issue another paid call.
    current.last = { ticket: review.ticket, receipt: { issue: "uncertain" } };
    sent = true;
    const row = await client.call(name, { ...args, idempotency_key: review.key });
    if (name === "audio-stems-create") {
      const group = row.group_id ?? row.id;
      if (!stemGroupId(group) || (row.source_audio_id && row.source_audio_id !== args.id)) throw Error();
      remember(current, { id: args.id, title, groups: [group] });
      current.last.receipt = { id: args.id, group };
    } else {
      const source = [row.audio_ids, row.clip_ids, row.clips, row.songs, row.items].find(Array.isArray) ?? [row.id ?? row.audio_id ?? row.clip_id];
      const ids = [...new Set(source.map(item => item?.id ?? item?.audio_id ?? item?.clip_id ?? item).filter(uuid))].slice(0,2);
      if (!ids.length) throw Error();
      for (const id of ids) remember(current, { id });
      current.last.receipt = { ids, moderationWarning: !!row.moderation_warning, ...(args.model ? { model: args.model } : {}) };
    }
    return current.last.receipt;
  } catch (error) {
    if (importing && [401, 403].includes(error.status)) return { issue: "permission" };
    if (importing && error.status === 429) return { issue: "quota" };
    return { issue: sent ? "uncertain" : "unavailable" };
  } finally {
    current.busy = false;
  }
}
