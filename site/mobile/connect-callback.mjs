// SPDX-License-Identifier: GPL-3.0-or-later
const provider = location.pathname.split("/").at(-1);
const params = new URLSearchParams(location.search);
history.replaceState(null, "", location.pathname);
const status = document.querySelector("p");
async function post(action, owner="", fields={}) {
  const response = await fetch("/v1/mobile", {method:"POST", credentials:"same-origin",
    headers:{"Content-Type":"application/json","X-Pressure-Owner":owner},redirect:"error",
    cache:"no-store",signal:AbortSignal.timeout(18000),body:JSON.stringify({action,...fields})});
  if (!response.ok) throw Error();
  return response.json();
}
try {
  const state=params.get("state"), code=params.get("code");
  if (params.has("error") || !code || !state) throw Error();
  const {owner}=await post("status");
  if (!owner) throw Error();
  if (provider==="splice") {
    const result=await post("spliceFinish",owner,{state,code});
    if (!result.connected) throw Error();
    status.textContent="Splice connected. Return to the studio tab.";
    const channel=new BroadcastChannel("pressure-splice");
    channel.postMessage("refresh");
    channel.close();
  } else if (provider==="openrouter") {
    const channel=new BroadcastChannel("pressure-router");
    channel.postMessage({state,code,owner});
    channel.close();
    status.textContent="Return to the original studio tab to check the OpenRouter connection.";
  } else throw Error();
} catch {
  status.textContent="Connection incomplete. Retry from the studio in the same browser.";
}
