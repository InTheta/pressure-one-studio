// SPDX-License-Identifier: GPL-3.0-or-later
export function mountSuno(root, api, onUseSong) {
  let epoch = 0;
  function reset() {
    epoch++;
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
  async function run(action) {
    const active = ++epoch;
    for (const button of root.querySelectorAll("button")) button.disabled = true;
    const button = (label, next) => {
      const control = node("button", label);
      control.type = "button";
      control.onclick = () => run(next);
    };
    let result;
    try { result = await api(action); } catch { /* Show recovery without exposing provider errors. */ }
    if (active !== epoch) return;
    reset();
    if (result?.available === false) return;
    root.hidden = false;
    node("h3", "Suno");
    const status = node("p", "");
    status.setAttribute("role", "status");
    if (!result) {
      status.textContent = "Suno request failed. Wait a few seconds, then check the connection.";
      button("Check connection", "sunoStatus");
    } else if (result.url) {
      status.textContent = "Approve read-only access in a new tab within five minutes. Return here to check the connection.";
      link(result.url, "Continue to Suno ↗");
      button("Check connection", "sunoStatus");
      button("Cancel", "sunoDisconnect");
    } else if (result.connected || result.songs) {
      status.textContent = "Connected for this session, up to one hour. Read-only access.";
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
      } else if (result.songs) status.textContent = "No finished songs found.";
    } else {
      status.textContent = result.revoked === false
        ? "Disconnected locally. Suno could not confirm revocation. Review access in your Suno account."
        : "Browse your latest songs and open them on Suno. No audio import or credit spending.";
      button("Connect Suno", "sunoStart");
    }
  }
  reset();
  return { reset, load: () => run("sunoStatus") };
}
