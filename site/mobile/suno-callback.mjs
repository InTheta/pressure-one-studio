// SPDX-License-Identifier: GPL-3.0-or-later
const params = new URLSearchParams(location.search);
history.replaceState(null, "", "/api/auth/callback/suno");
async function post(action, owner = "", fields = {}) {
  const response = await fetch("/v1/mobile", { method: "POST", redirect: "error", cache: "no-store",
    headers: { "Content-Type": "application/json", "X-Pressure-Owner": owner },
    signal: AbortSignal.timeout(10000), body: JSON.stringify({ action, ...fields }) });
  if (!response.ok) throw Error();
  return response.json();
}

const status = document.querySelector("p");
try {
  if (params.has("error") || !params.get("code") || !params.get("state")) throw Error();
  const { owner } = await post("status");
  const result = await post("sunoFinish", owner, { code: params.get("code"), state: params.get("state") });
  if (!result.connected) throw Error();
  status.textContent = "Suno connected. Return to your studio tab to browse songs. You can close this tab.";
  const channel = new BroadcastChannel("pressure-suno");
  channel.postMessage("refresh");
  channel.close();
  const home = document.createElement("a");
  home.href = "/";
  home.textContent = "Open Pressure One here";
  status.after(home);
} catch {
  status.textContent = "Suno did not connect. Return to Pressure One and try again in the same browser.";
}
