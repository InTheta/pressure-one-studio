// SPDX-License-Identifier: GPL-3.0-or-later
// Public OAuth client. Never store a refresh token or call a chargeable Splice tool.
import { createHash, randomBytes } from "node:crypto";
import { boundedJson } from "./suno.mjs";

const issuer = "https://mcp.splice.com";
const resource = issuer + "/mcp";
const client = "989b16f5-e5b7-4562-9f8a-7cd0fe092c02";
const digest = value => createHash("sha256").update(value).digest("base64url");
const random = () => randomBytes(32).toString("base64url");

async function discover(request, token) {
  const signal = AbortSignal.timeout(6000);
  const headers = { authorization: "Bearer " + token, accept: "application/json, text/event-stream",
    "content-type": "application/json" };
  async function rpc(id, method, params) {
    const res = await request(resource, { method:"POST", redirect:"error", signal, headers:{...headers},
      body:JSON.stringify({jsonrpc:"2.0",id,method,params}) });
    if (!res.ok) { await res.body?.cancel(); throw Error("MCP"); }
    if (!id) return res.body?.cancel();
    if (id === 1 && res.headers.has("mcp-session-id")) headers["mcp-session-id"] = res.headers.get("mcp-session-id");
    const data = await boundedJson(res, 1024*1024, id);
    if (data.id !== id || !data.result || data.error) throw Error("MCP");
    return data.result;
  }
  const hello = await rpc(1,"initialize",{protocolVersion:"2025-06-18",capabilities:{},
    clientInfo:{name:"Pressure One Studio",version:"1"}});
  if (!["2025-03-26","2025-06-18","2025-11-25"].includes(hello.protocolVersion)) throw Error("protocol");
  headers["mcp-protocol-version"] = hello.protocolVersion;
  await rpc(undefined,"notifications/initialized");
  const { tools } = await rpc(2,"tools/list",{});
  if (!Array.isArray(tools) || !tools.length) throw Error("tools");
  return tools.map(t=>t.name).filter(n=>typeof n==="string" && /^[a-zA-Z0-9_.-]{1,80}$/.test(n)).slice(0,64);
}

export function spliceSessions(origin, request=fetch) {
  const records = new Map();
  const redirect = origin + "/api/auth/callback/splice";
  const sweep = setInterval(()=>{
    for (const [key,entry] of records) if (entry.until <= Date.now()) records.delete(key);
  },60000);
  sweep.unref();
  return async (session,owner,expires,{action,state,code})=>{
    if (!session) return {error:"session"};
    const id = digest(session);
    if (action==="logout" || action==="spliceDisconnect") {
      records.delete(id);
      return {connected:false};
    }
    let current = records.get(id);
    if (current && current.owner !== owner) return {error:"session"};
    if (current && current.until <= Date.now()) { records.delete(id); current=undefined; }
    if (action==="spliceStatus") return {connected:!!current?.token,tools:current?.tools};
    if (action==="spliceStart" && !current?.token && records.size<4096) {
      const pending={owner,verifier:random(),state:random(),until:Math.min(expires,Date.now()+300000)};
      records.set(id,pending);
      const params=new URLSearchParams({client_id:client,response_type:"code",redirect_uri:redirect,
        resource,scope:"openid profile email",state:pending.state,code_challenge_method:"S256",code_challenge:digest(pending.verifier)});
      return {url:issuer+"/oauth/authorize?"+params};
    }
    if (action==="spliceFinish" && current?.verifier && state===current.state &&
        typeof code==="string" && code.length && code.length<=1500) {
      const body=new URLSearchParams({client_id:client,redirect_uri:redirect,grant_type:"authorization_code",
        code,code_verifier:current.verifier,resource});
      delete current.verifier;
      try {
        const data=await boundedJson(await request(issuer+"/oauth/token",{method:"POST",body,
          redirect:"error",signal:AbortSignal.timeout(6000)}),32768);
        if (typeof data.access_token!=="string" || !/^\S{1,16384}$/.test(data.access_token) ||
            data.token_type?.toLowerCase()!=="bearer" ||
            (data.scope!==undefined && data.scope.split(/ +/).some(v=>!["openid","email","profile"].includes(v))) ||
            !Number.isFinite(data.expires_in) || data.expires_in<=0 || records.get(id)!==current) throw Error();
        const until=Math.min(expires,Date.now()+Math.min(3600,data.expires_in)*1000);
        const tools=await discover(request,data.access_token);
        if (!tools.length || records.get(id)!==current || Date.now()>=Math.min(current.until,until)) throw Error();
        records.set(id,{owner,token:data.access_token,until,tools});
        return {connected:true,tools};
      } catch {
        if (records.get(id)===current) records.delete(id);
      }
    }
    return {error:"splice"};
  };
}
