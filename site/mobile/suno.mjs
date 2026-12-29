// SPDX-License-Identifier: GPL-3.0-or-later
import {mountSunoActions} from "./suno-actions.mjs";
export function mountSuno(root, api, onUseSong, onImport) {
  let epoch = 0, timer, busy = false, queued = false, songsLoaded = false, nextLibraryAt = 0;
  let review, notice = "", pendingState, connectionNote = "";
  // What a search can see, and whether another page can widen it.
  const empty = () => ({ count: 0, more: false, loading: false });
  let library = empty(), loadMore;
  const nav = document.getElementById("library");
  function indicator(state) {
    if (nav) {
      nav.querySelector("span").textContent = state === "Connected" ? "Suno ✓" : "Suno";
      nav.title = "Suno · " + state;
      nav.setAttribute("aria-label", nav.title);
    }
    root.dataset.state = state;
  }
  async function refresh() {
    if (root.hidden) return;
    if (busy) { queued = true; return; }
    await run("sunoStatus", true);
  }
  let updates;
  try {
    updates = new BroadcastChannel("pressure-suno");
    updates.onmessage = ({ data }) => {
      // The sign-in tab reports a refusal or failure for the request it belongs to.
      if (data?.failed) {
        if (root.dataset.state !== "Waiting" || !pendingState || data.state !== pendingState) return;
        notice = data.failed === "denied" ? "Suno access was not approved. Connect again when you are ready."
          : "Suno sign-in did not finish. Connect to try again.";
      }
      refresh();
    };
  } catch { /* The focus handler and Check connection also cover private browsers. */ }
  nav?.addEventListener?.("click", () => {
    if (["Waiting", "Check connection"].includes(root.dataset.state)) refresh();
  });
  function openSignIn() {
    let popup;
    try {
      popup = globalThis.open?.("about:blank", "_blank");
      if (popup) {
        popup.opener = null;
        try { popup.sessionStorage.setItem("pressure-suno-popup","1"); }
        catch { /* The callback can reopen the library if storage is blocked. */ }
        popup.document.title = "Connect Suno";
        popup.document.body.textContent = "Opening Suno… Return to Pressure One if this tab stays open.";
      }
      return popup;
    } catch {
      popup?.close();
    }
  }
  const container = root.parentElement;
  if (container && typeof MutationObserver === "function") {
    new MutationObserver(() => {
      if (!container.hidden && root.dataset.state === "Connected" && !songsLoaded && !busy && Date.now() >= nextLibraryAt) {
        run("sunoLibrary", true);
      }
    }).observe(container, { attributes: true, attributeFilter: ["hidden"] });
  }
  function reset() {
    review = pendingState = loadMore = undefined;
    library = empty();
    notice = "";
    epoch++;
    clearTimeout(timer);
    busy = queued = songsLoaded = false;
    nextLibraryAt = 0;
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
  async function run(action, passive = false, fields) {
    if (action === "sunoLibrary") {
      if (Date.now() < nextLibraryAt) {
        if (!passive) {
          const p = root.querySelector("p");
          if (p) p.textContent = "Wait a few seconds before refreshing songs again.";
        }
        return;
      }
      nextLibraryAt = Date.now() + 6000;
    }
    const prior = root.dataset.state;
    const popup = action === "sunoStart" ? openSignIn() : null;
    let opened = false;
    // Keep the original consent expiry while the user checks a pending sign-in.
    if (!passive && !(action === "sunoStatus" && prior === "Waiting")) clearTimeout(timer);
    if (!passive || action === "sunoLibrary") {
      const status = root.querySelector("p");
      if (status) status.textContent = ({
        sunoStart: "Opening Suno…",
        sunoStatus: "Checking Suno connection…",
        sunoLibrary: "Suno connected · Loading latest songs…",
        sunoDisconnect: "Disconnecting Suno…",
      })[action];
      if (action === "sunoStart") {
        indicator("Connecting");
        notice = "";
        for (const box of root.querySelectorAll("input")) box.disabled = true;
      }
    }
    busy = true;
    const active = ++epoch;
    if (!passive) for (const button of root.querySelectorAll("button")) {
      button.disabled = true;
      if (action === "sunoStart" && button.textContent === "Connect Suno") button.textContent = "Connecting…";
    }
    const button = (label, next, onClick, parent = root) => {
      const control = node("button", label, parent);
      control.type = "button";
      if (label === "Connect Suno" || label === "Disconnect Suno") {
        control.className = "connect-provider " + (label === "Disconnect Suno" ? "linked" : "primary");
        control.insertAdjacentHTML?.("afterbegin", '<svg width="16" height="16" viewBox="0 0 24 24" aria-hidden="true"><use href="#mark-suno"/></svg>');
        control.insertAdjacentHTML?.("beforeend", '<svg width="16" height="16" viewBox="0 0 24 24" aria-hidden="true"><use href="#mark-link"/></svg>');
      }
      control.onclick = onClick || (() => run(next));
      return control;
    };
    let result;
    try { result = await api(action, fields); } catch { /* Show recovery without exposing provider errors. */ }
    if (popup) {
      try {
        if (active === epoch && !popup.closed &&
            result?.url?.startsWith("https://studio-api-prod.suno.com/api/v2/external/oauth/authorize/?")) {
          popup.location.replace(result.url);
          opened = true;
        } else popup.close();
      } catch { /* Always offer the explicit link in this tab. */ }
    }
    if (active !== epoch) return;
    busy = false;
    if (action === "sunoStart" && !result?.url) {
      // Another tab may already have connected. Check before offering a retry.
      notice = "Couldn’t open Suno sign-in. Try again.";
      return run("sunoStatus");
    }
    if (queued) {
      queued = false;
      queueMicrotask(refresh);
    }
    if ((action === "sunoDisconnect" && result?.connected === false) || result?.issue === "reconnect") {
      nextLibraryAt = 0;
      songsLoaded = false;
      updates?.postMessage("refresh");
    }
    if ((!result || result.issue === "provider" || result.issue === "response") && action === "sunoLibrary") {
      for (const control of root.querySelectorAll("button")) control.disabled = false;
      const p = root.querySelector("p");
      if (p) {
        p.textContent = result?.issue === "provider"
          ? "Suno library unavailable (" + result.status + "). Try again shortly."
          : "Couldn’t load songs. Wait six seconds and try again.";
      }
      if (prior === "Connected") {
        clearTimeout(timer);
        timer = setTimeout(refresh, 60000);
      }
      return;
    }
    // Focus can return before consent finishes. Keep the link and loaded library intact.
    if (passive && action === "sunoStatus" && !result && prior === "Waiting") return;
    if (passive && action === "sunoStatus" && !result && prior === "Connected") {
      clearTimeout(timer);
      timer = setTimeout(refresh, 15000);
      const status = root.querySelector("p");
      if (status) status.textContent = "Couldn’t check Suno. Retrying shortly…";
      return;
    }
    if (passive && action === "sunoStatus" && result?.connected && prior === "Connected") {
      clearTimeout(timer);
      timer = setTimeout(refresh, 60000);
      const status = root.querySelector("p");
      if (songsLoaded && status?.textContent.includes("Retrying shortly"))
        status.textContent = connectionNote;
      if (!songsLoaded && container && !container.hidden && Date.now() >= nextLibraryAt) {
        queueMicrotask(() => {
          if (active === epoch && root.dataset.state === "Connected" && !songsLoaded && !busy) run("sunoLibrary", true);
        });
      }
      return;
    }
    if (passive && action === "sunoStatus" && result?.available !== false &&
        result && !result.connected && !notice && ["Waiting", "Disconnected"].includes(prior)) return;
    if (action === "sunoStatus" && !passive && !notice && prior === "Waiting" && !result?.connected && result?.available !== false) {
      for (const control of root.querySelectorAll("button")) control.disabled = false;
      root.querySelector("p").textContent = "Waiting for Suno. Finish sign-in in the other tab, or use the link below.";
      return;
    }
    clearTimeout(timer);
    songsLoaded = false;
    review = loadMore = undefined;
    library = empty();
    root.replaceChildren();
    indicator("Disconnected");
    pendingState = undefined;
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
        notice = "Suno sign-in timed out. Connect to try again.";
        refresh();
      }, 300000);
      pendingState = new URL(result.url).searchParams.get("state");
      status.textContent = (opened ? "Finish sign-in in the Suno tab" : "Use the link below to sign in") +
        " within five minutes. This panel updates automatically.";
      node("p", "Requested: read-only library" + (result.downloadAccess ? ", imports" : "") +
        (result.creditAccess ? ", credits (every charge needs approval)" : "") + ".");
      link(result.url, opened ? "Reopen Suno sign-in ↗" : "Continue to Suno ↗");
      button("Check connection", "sunoStatus");
      button("Cancel", "sunoDisconnect", () => {
        notice = "Suno sign-in canceled. You can close the Suno tab.";
        return run("sunoDisconnect");
      });
    } else if (result.connected || result.songs) {
      indicator("Connected");
      notice = "";
      const loading = !result.songs && !songsLoaded && Date.now() >= nextLibraryAt;
      status.textContent = loading
        ? "Suno connected · Loading latest songs…"
        : "Suno connected" + (result.downloadAccess ? " · Imports enabled" : "") + (result.creditAccess ? " · Review each charge" : "") +
          (result.downloadAccess || result.creditAccess ? "" : " · Read-only for this session, up to one hour.");
      connectionNote = status.textContent;
      timer = setTimeout(refresh, 60000);
      const actions = node("div", "");
      actions.className = "row suno-actions";
      button("Show latest songs", "sunoLibrary", undefined, actions);
      button("Disconnect Suno", "sunoDisconnect", undefined, actions);
      if (result.songs) songsLoaded = true;
      const shown = [], keys = new Set();
      let list;
      // Appends songs not listed yet and returns them with their rows.
      function show(songs) {
        const added = [];
        for (const song of songs) {
          const { id, title, url, style, duration } = song, key = id || url;
          if (key && keys.has(key)) continue;
          if (key) keys.add(key);
          const item = node("li", "", list);
          item.className = "suno-song";
          const meta = node("div", "", item);
          meta.className = "suno-meta";
          if (url) link(url, title + " ↗", meta);
          else node("strong", title, meta);
          if (onUseSong) {
            const use = node("button", "Use in Create", item);
            use.type = "button";
            use.className = "suno-use";
            use.dataset.song = title;
            use.setAttribute("aria-label", "Use in Create — " + title);
            use.onclick = () => onUseSong({ title, style, duration });
          }
          added.push({ song, item, meta });
        }
        shown.push(...added);
        library.count = shown.length;
        const titles = new Map();
        for (const { song } of shown) titles.set(song.title, (titles.get(song.title) ?? 0) + 1);
        // A later page can repeat an earlier title, so earlier rows may need their ID too.
        for (const row of shown) {
          const { id, title, style, duration } = row.song;
          const text = [duration && Math.round(duration) + " s", row.song.bpm && row.song.bpm + " BPM", row.song.musicalKey, id && titles.get(title) > 1 && id.slice(0,8), style].filter(Boolean).join(" · ");
          if (text) row.detail ??= node("p", "", row.meta);
          if (row.detail) row.detail.textContent = text;
        }
        return added;
      }
      if (result.songs && (result.songs.length || result.next)) {
        list = node("ol", "");
        show(result.songs);
        if (result.next || result.limited) pager(result.next, result.limited);
      } else if (result.songs) {
        status.textContent = "Suno connected · No finished songs found.";
      } else if (loading) {
        queueMicrotask(() => {
          if (active === epoch && root.dataset.state === "Connected" && !songsLoaded && !busy) run("sunoLibrary", true);
        });
      }
      review = mountSunoActions(root,api,{songs:shown.map(row=>row.song), rows:shown.map(row=>row.item), onImport,
        downloadAccess: result.downloadAccess===true,creditAccess:result.creditAccess===true});
      function pager(next, limited) {
        const area = node("div", "");
        const progress = node("p", "", area);
        progress.setAttribute("role", "status");
        const count = () => shown.length + (shown.length === 1 ? " song" : " songs") + " shown.";
        const ended = "Suno returned no usable next page. Open Suno to see older songs.";
        progress.textContent = count() + (limited ? " " + ended : "");
        if (!next) return;
        const more = node("button", "Load more songs", area);
        more.type = "button";
        more.className = "suno-more";
        let reading = false;
        const view = library;
        view.more = true;
        more.onclick = loadMore = async () => {
          // Not the disabled attribute: it would drop keyboard focus from the button.
          if (reading || more.disabled) return;
          reading = busy = view.loading = true;
          const active = ++epoch;
          more.setAttribute("aria-disabled", "true");
          more.textContent = "Loading more…";
          progress.textContent = "Loading more songs…";
          let page, failure;
          try { page = await api("sunoLibrary", { page: next }); } catch (error) { failure = error; }
          reading = view.loading = false;
          more.setAttribute("aria-disabled", "false");
          more.textContent = "Load more songs";
          // Disconnect, sign-out or a refreshed list replaced this one.
          if (active !== epoch) { progress.textContent = count(); return; }
          busy = false;
          clearTimeout(timer);
          timer = setTimeout(refresh, 60000);
          if (page?.issue === "reconnect") {
            nextLibraryAt = 0;
            songsLoaded = false;
            updates?.postMessage("refresh");
            notice = "Suno rejected library access. Reconnect to browse songs.";
            return run("sunoStatus");
          }
          if (!Array.isArray(page?.songs)) {
            progress.textContent = count() + " " + (page?.issue === "stale"
              ? "This list is out of date. Choose Show latest songs to start again."
              : page?.issue === "limit" || failure?.limited ? "Too many requests. Wait a minute, then try again."
              : page?.issue === "provider" ? "Suno library unavailable (" + page.status + "). Try again shortly."
              : "Couldn’t load more songs. Try again.");
            // The grant may have ended. This shows the sign-in form when it has.
            if (!page || queued) queueMicrotask(refresh);
            queued = false;
            return;
          }
          if (queued) {
            queued = false;
            queueMicrotask(refresh);
          }
          const added = show(page.songs);
          review?.add(added.map(row=>row.song), added.map(row=>row.item));
          next = page.next;
          view.more = !!next;
          progress.textContent = count() + (next ? added.length ? "" : " That page had no new songs. Load more to continue."
            : " " + (page.limited ? ended : "End of your Suno library."));
          if (next) return true;
          const focused = document.activeElement === more;
          more.hidden = true;
          if (focused) (added[0]?.item.querySelector("a") ?? added[0]?.item.querySelector("button") ??
            root.querySelector("button"))?.focus();
        };
      }
    } else {
      songsLoaded = false;
      status.textContent = result.issue === "reconnect"
        ? "Suno rejected library access. Reconnect to browse songs."
        : result.revoked === false
        ? "Disconnected locally. Suno could not confirm revocation. Review access in your Suno account."
        : notice || "Browse your latest songs here. Connecting never spends credits.";
      notice = "";
      node("p", "Read-only by default, for up to one hour: your song library in pages of 50, song and stem details. Requests api:v0, library:read, and profile:read. Suno may include visuals.");
      const option = text => {
        const label = node("label", "");
        label.style.cssText = "display:flex;align-items:flex-start;gap:8px;margin:8px 0 12px;cursor:pointer";
        const box = document.createElement("input");
        box.type = "checkbox";
        box.style.cssText = "width:auto;min-height:0;margin:3px 0 0;flex:0 0 auto;accent-color:var(--accent)";
        label.append(box, text);
        return box;
      };
      // Both start off on every render, so a retry never carries a wider grant over.
      const download = onImport && option("Optional: add songs to Arrange (download). Only songs and stems Suno already lets you download. Never unlocks a song or uses a credit.");
      const credit = option("Optional: generate and split stems (credits:spend). You review and approve every charge separately.");
      button("Connect Suno", "sunoStart", () => {
        // A second start would replace the sign-in that is already open.
        if (root.dataset.state !== "Disconnected") return;
        return run("sunoStart", false, { apiAccess: true, ...(credit.checked ? {creditAccess:true} : {}),
          ...(download?.checked ? {downloadAccess:true} : {}) });
      });
    }
  }
  reset();
  async function reviewDraft(draft) {
    if (!review) throw Error("Connect Suno with the generate and split option selected, then return to Create to review the draft.");
    if (busy) throw Error("Please wait for the Suno library to finish loading.");
    return review(draft);
  }
  async function models() {
    if (!review) throw Error("Connect Suno with the generate and split option selected to choose a model.");
    if (busy) throw Error("Please wait for the Suno library to finish loading.");
    return review.models();
  }
  async function searchMore(query, active) {
    const read = loadMore;
    // Search forward until a matching page, the end, an error or a new search.
    // Keep a single user request below the service's page-read rate limit.
    for (let i = 0; i < 20 && read && read === loadMore && library.more && active(); i++) {
      const previous = library.count;
      if (!await read()) break;
      const rows = root.querySelectorAll(".suno-use[data-song]");
      for (let j = previous; j < rows.length; j++) {
        if (rows[j].dataset.song.toLowerCase().includes(query)) return;
      }
    }
  }
  return { reset, refresh, library: () => ({...library}), loadMore: () => loadMore?.(), searchMore,
    load: () => run("sunoStatus"), reviewDraft, models };
}
