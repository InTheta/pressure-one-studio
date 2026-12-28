// SPDX-License-Identifier: GPL-3.0-or-later
export function mountSuno(root, api, onUseSong) {
  let epoch = 0, timer, busy = false, queued = false;
  const nav = document.getElementById("library");
  function indicator(state) {
    nav.querySelector("span").textContent = state === "Connected" ? "Suno ✓" : "Suno";
    nav.title = "Suno · " + state;
    nav.setAttribute("aria-label", nav.title);
    root.dataset.state = state;
  }
  async function refresh() {
    if (root.hidden) return;
    if (busy) { queued = true; return; }
    await run("sunoStatus", true);
  }
  const updates = new BroadcastChannel("pressure-suno");
  updates.onmessage = () => refresh();
  function reset() {
    epoch++;
    clearTimeout(timer);
    busy = queued = false;
    indicator("Disconnected");
    root.hidden = true;
    root.replaceChildren();
  }
  function node(tag, text, parent = root) {
    const element = document.createElement(tag);
    element.textContent = text;
    parent.append(element);
    return element;
  }
  function link(url, text, parent) {
    const anchor = node("a", text, parent);
    anchor.href = url;
    anchor.target = "_blank";
    anchor.rel = "noopener noreferrer";
  }
  async function run(action, passive = false) {
    if (!passive) clearTimeout(timer);
    busy = true;
    const active = ++epoch;
    if (!passive) for (const button of root.querySelectorAll("button")) button.disabled = true;
    const button = (label, next) => {
      const control = node("button", label);
      control.type = "button";
      control.onclick = () => run(next);
    };
    let result;
    try { result = await api(action); } catch { /* Show recovery without exposing provider errors. */ }
    if (active !== epoch) return;
    busy = false;
    if (queued) {
      queued = false;
      queueMicrotask(refresh);
    }
    const prior = root.dataset.state;
    if (action === "sunoDisconnect" || result?.issue === "reconnect") updates.postMessage("refresh");
    if ((!result || result.issue === "provider" || result.issue === "response") && action === "sunoLibrary") {
      for (const control of root.querySelectorAll("button")) control.disabled = false;
      root.querySelector("p").textContent = result?.issue === "provider"
        ? "Suno library unavailable (" + result.status + "). Try again shortly."
        : "Couldn’t load songs. Wait six seconds and try again.";
      return refresh();
    }
    // Focus can return before consent finishes. Keep the link and loaded library intact.
    if (passive && result?.connected && prior === "Connected") {
      clearTimeout(timer);
      timer = setTimeout(refresh, 60000);
      return;
    }
    if (passive && result?.available !== false &&
        result && !result.connected && ["Waiting", "Disconnected"].includes(prior)) return;
    clearTimeout(timer);
    root.replaceChildren();
    indicator("Disconnected");
    if (result?.available === false) { root.hidden = true; return; }
    root.hidden = false;
    node("h3", "Suno");
    const status = node("p", "");
    status.setAttribute("role", "status");
    if (!result) {
      indicator("Check connection");
      status.textContent = "Suno request failed. Wait a few seconds, then check the connection.";
      button("Check connection", "sunoStatus");
    } else if (result.url) {
      indicator("Waiting");
      timer = setTimeout(() => {
        indicator("Check connection");
        refresh();
      }, 300000);
      status.textContent = "Approve read-only access in a new tab within five minutes. This panel updates automatically.";
      link(result.url, "Continue to Suno ↗");
      button("Check connection", "sunoStatus");
      button("Cancel", "sunoDisconnect");
    } else if (result.connected || result.songs) {
      indicator("Connected");
      status.textContent = "Suno connected · Read-only for this session, up to one hour.";
      timer = setTimeout(refresh, 60000);
      button("Show latest songs", "sunoLibrary");
      button("Disconnect Suno", "sunoDisconnect");
      if (result.songs?.length) {
        const list = node("ol", "");
        for (const { title, url, style, duration } of result.songs) {
          const item = node("li", url ? "" : title, list);
          if (url) link(url, title + " ↗", item);
          const details = [duration && Math.round(duration) + " s", style].filter(Boolean);
          if (details.length) node("p", details.join(" · "), item);
          if (onUseSong) {
            const use = node("button", "Use in Create", item);
            use.type = "button";
            use.dataset.song = title;
            use.setAttribute("aria-label", "Use in Create — " + title);
            use.onclick = () => onUseSong({ title, style, duration });
          }
        }
      } else if (result.songs) status.textContent = "Suno connected · No finished songs found.";
    } else {
      status.textContent = result.issue === "reconnect"
        ? "Suno rejected library access. Reconnect to browse songs."
        : result.revoked === false
        ? "Disconnected locally. Suno could not confirm revocation. Review access in your Suno account."
        : "Browse your latest songs and open them on Suno. No audio import or credit spending.";
      button("Connect Suno", "sunoStart");
    }
  }
  reset();
  return { reset, refresh, load: () => run("sunoStatus") };
}
