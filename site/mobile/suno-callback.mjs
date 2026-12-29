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
const linkHome = () => {
  const home = document.createElement("a");
  home.href = "/#suno";
  home.textContent = "Open Pressure One here";
  status.after(home);
};
function failed(reason) {
  try {
    const channel = new BroadcastChannel("pressure-suno");
    channel.postMessage({ failed: reason, state: params.get("state") });
    channel.close();
  } catch { /* The studio keeps its Cancel and Check connection controls. */ }
}
try {
  if (params.get("error") === "access_denied") {
    status.textContent = "Suno access was not approved. Return to Pressure One if you want to try again.";
    failed("denied");
    linkHome();
  } else {
    if (params.has("error") || !params.get("code") || !params.get("state")) throw Error();
    const { owner } = await post("status");
    const result = await post("sunoFinish", owner, { code: params.get("code"), state: params.get("state") });
    if (!result.connected) throw Error();
    status.textContent = "Suno connected. Returning to Pressure One…";
    try {
      const channel = new BroadcastChannel("pressure-suno");
      channel.postMessage("refresh");
      channel.close();
    } catch { /* Focus or the return navigation rechecks the server session. */ }
    linkHome();
    // A script-opened tab can close, preserving the original unsaved arrangement.
    // Browsers that refuse to close it return here without OAuth parameters.
    setTimeout(() => {
      let popup = false;
      try {
        popup = sessionStorage.getItem("pressure-suno-popup") === "1";
        sessionStorage.removeItem("pressure-suno-popup");
      } catch { /* Storage disabled. Use the clean return URL. */ }
      if (!popup) {
        location.replace("/#suno");
        return;
      }
      window.close();
      setTimeout(() => location.replace("/#suno"), 250);
    }, 750);
  }
} catch {
  status.textContent = "Suno did not connect. Return to Pressure One and try again in the same browser.";
  failed("error");
  linkHome();
}
