// Session-scoped text relay. No account credentials, project files or tool calls.
import { randomBytes, createHash } from "node:crypto";
const sessions = new Map();
const hash = s => createHash("sha256").update(s).digest("hex");
const nonce = () => randomBytes(16).toString("hex");
const denied = {ok:false};
function sweep(now) {
  for (const [key, s] of sessions) {
    if (now >= s.until) sessions.delete(key);
    else if (s.job && now >= s.deadline) delete s.job;
  }
}
setInterval(()=>sweep(Date.now()),30000).unref();

export function browserAgent(token, expires, b, now=Date.now()) {
  if (!token) return denied;
  sweep(now);
  const key=hash(token), s=sessions.get(key);
  if (b.action==="agentDisconnect") { sessions.delete(key); return {ok:true}; }
  if (!(expires>now)) return denied;
  if (b.action==="agentStart") {
    if (!s && sessions.size>=500) return denied;
    const code=nonce();
    sessions.set(key,{code:hash(code),expires,until:Math.min(expires,now+300000)});
    return {ok:true,code};
  }
  if (!s?.ticket) return denied;
  if (b.action==="agentState") return {ok:true,models:s.models};
  if (b.action==="agentSubmit") {
    const {provider,model,effort,instruction,input}=b;
    if (s.job || !Object.hasOwn(s.models,provider) || typeof provider!=="string" ||
        !(model==="" || s.models[provider].includes(model)) || !["low","medium","high"].includes(effort) ||
        ![input,instruction].every(v=>typeof v==="string" && v.trim()) ||
        Buffer.byteLength(JSON.stringify([input,instruction]))>24000) return denied;
    s.job={id:nonce(),provider,cli_options:{model,effort},instruction,input};
    s.phase="waiting";
    s.deadline=now+120000;
    return {ok:true,id:s.job.id};
  }
  if (!s.job || s.job.id!==b.id) return denied;
  if (b.action==="agentCancel") { delete s.job; return {ok:true}; }
  if (b.action!=="agentResult") return denied;
  const response={ok:true,phase:s.phase};
  if (s.phase==="done") {
    response.result=s.job.result;
    delete s.job;
  }
  return response;
}

export function desktopAgent(b,now=Date.now()) {
  sweep(now);
  const pair=b.action==="agentPair", secret=pair?b.code:b.ticket;
  if (typeof secret!=="string" || !/^[0-9a-f]{32}$/.test(secret)) return denied;
  const digest=hash(secret);
  for (const [key,s] of sessions) {
    if (pair && s.code===digest) {
      const models={};
      for (const name of ["Codex","Claude Code"]) {
        const list=b.models?.[name];
        if (Array.isArray(list)) models[name]=list.filter(m=>typeof m==="string" && /^[a-zA-Z0-9][a-zA-Z0-9._-]{0,95}$/.test(m)).slice(0,100);
      }
      if (!Object.keys(models).length) return denied;
      const ticket=nonce();
      delete s.code;
      Object.assign(s,{ticket:hash(ticket),models,until:Math.min(s.expires,now+3600000)});
      return {ok:true,ticket};
    }
    if (pair || s.ticket!==digest) continue;
    if (b.action==="agentLeave") { sessions.delete(key); return {ok:true,left:true}; }
    if (b.action==="agentPoll") return s.phase==="waiting" && s.job ? {ok:true,job:s.job} : {ok:true};
    if (!s.job || b.id!==s.job.id) return denied;
    if (s.phase==="waiting" && b.action==="agentClaim") {
      s.phase="running";
      s.deadline=now+250000;
      return {ok:true,job:s.job};
    }
    if ((s.phase==="waiting" && b.action==="agentDecline") || (s.phase==="running" && b.action==="agentComplete")) {
      s.phase="done";
      s.job={id:b.id,result:b.action==="agentComplete" && b.result && typeof b.result==="object" && !Array.isArray(b.result) ? b.result : null};
      s.deadline=now+60000;
      return {ok:true};
    }
    return denied;
  }
  return denied;
}
