// SPDX-License-Identifier: GPL-3.0-or-later
// Why Suno gave no file. Only a requires_credit answer is described as locked.
export const importIssues = {
  locked: "Suno asks for a download credit to unlock this song. Pressure One did not unlock it or spend a credit. Unlock it on Suno, then try again.",
  plan: "Suno does not offer this format on your current plan. Choose the other format, or import a file you already have from Files.",
  denied: "Suno does not let this account download this song. Import a file you have permission to use from Files.",
  permission: "This Suno connection has no download access. Disconnect Suno, then connect again with the add songs to Arrange option selected.",
  quota: "Suno’s download limit is reached. Try again later.",
  processing: "Suno is still preparing this file. Try again shortly.",
  unlisted: "This song is no longer in the loaded list. Choose Show latest songs, find it again, then retry.",
  size: "This file is larger than the 10 MiB mix limit. Choose Download file to save it to this device instead.",
  unsupported: "Arrange cannot read this WAV encoding. Choose Download file to save it, or add the MP3.",
  large: "This file is larger than the 160 MiB download limit. Download it on Suno instead.",
  expired: "This download ended before the file was complete. Choose Download file to start again.",
  busy: "Another Suno request is running or there were too many. Wait a moment, then try again.",
  unavailable: "Suno did not provide this file and gave no reason. Try again, or import a file from Files.",
};
// Mounted on a freshly rendered connection panel. Never persist prompts or approval tickets.
export function mountSunoActions(root, api, { songs = [], creditAccess = false, rows = [], downloadAccess = false, onImport }) {
  function node(parent, kind, text = "") {
    const el = document.createElement(kind);
    el.textContent = text;
    parent.append(el);
    return el;
  }
  function check(parent, text) {
    const label = node(parent, "label");
    label.style.cssText = "display:flex;align-items:flex-start;gap:8px;margin:10px 0";
    const box = node(label, "input");
    box.type = "checkbox";
    box.style.cssText = "width:auto;min-height:0;flex:0 0 auto";
    label.append(text);
    return box;
  }
  function button(parent, text, run) {
    const control = node(parent, "button", text);
    control.type = "button";
    control.onclick = run;
    return control;
  }
  songs = [...songs];
  // The control whose import or download is running, and the format picked last.
  let importing, lastFormat = "mp3", release;
  const section = node(root, "section");
  node(section, "h4", "Song details and tools");
  const status = node(section, "p");
  status.setAttribute("role", "status");
  if (!creditAccess) status.textContent = "No credit access. To review generation or new splits, disconnect and reconnect with that option selected.";
  const controls = node(section, "div");
  const output = node(section, "div");
  let busy = false;
  async function run(action, fields, show) {
    if (busy || section.isConnected === false) return;
    busy = true;
    status.textContent = action === "sunoCommit" ? "Sending once to Suno…" : "Checking Suno…";
    try {
      const result = await api(action, fields);
      if (section.isConnected === false) return;
      if (result.issue === "uncertain") throw Error();
      if (result.issue) {
        status.textContent = result.issue === "changed" ? "The quote or session changed. Review again."
          : "Unavailable for this connection. No submission confirmed.";
        return;
      }
      status.textContent = "";
      return show(result);
    } catch {
      status.textContent = action === "sunoCommit"
        ? "Could not confirm submission. Check your Suno library and credit history before starting another request."
        : "Could not verify Suno access. Check the connection.";
    } finally { busy = false; }
  }
  function link(parent, url) {
    if (!url || !/^https:\/\/suno\.com\/song\/[\w-]{1,128}$/.test(url)) return;
    const a = node(parent, "a", "Open on Suno ↗");
    a.href = url;
    a.target = "_blank";
    a.rel = "noopener noreferrer";
  }
  // Reads one file in pieces through the account service. The mix stays usable meanwhile.
  async function readFile(id, format, stopped, progress) {
    const ask = fields => api("sunoImport",fields).catch(error=>{
      if (error?.limited) return {issue:"busy"};
      throw error;
    });
    const start = await ask({id,format,file:true});
    if (!start.file) return {issue:start.issue};
    const parts = [];
    for (let offset = 0, size = 1, waits = 0; offset < size;) {
      if (stopped()) return {stopped:true};
      const piece = await ask({file:start.file,offset});
      // Rate limits clear by themselves. Read the same piece again after a pause.
      if (piece.issue === "busy" && waits++ < 12) {
        await new Promise(resolve=>setTimeout(resolve,5000));
        continue;
      }
      if (!piece.data) return {issue:piece.issue};
      const text = atob(piece.data), bytes = new Uint8Array(text.length);
      for (let i = 0; i < text.length; i++) bytes[i] = text.charCodeAt(i);
      if (!bytes.length || (offset && piece.size !== size)) return {issue:"unavailable"};
      size = piece.size;
      offset += bytes.length;
      if (offset > size) return {issue:"unavailable"};
      parts.push(bytes);
      progress(Math.floor(offset / size * 100));
    }
    if (stopped()) return {stopped:true};
    return {blob:new Blob(parts,{type:format === "wav" ? "audio/wav" : "audio/mpeg"})};
  }
  function arrange(parent,id,title,fileName = title) {
    if (!onImport || !id) return;
    let note;
    function tell(text, live) {
      if (!note) {
        if (!text) return;
        note = node(parent,"p");
        note.className = "import-note";
        note.style.cssText = "flex-basis:100%";
      }
      // The studio already announces an import result.
      note.setAttribute("role",live ? "status" : "note");
      note.textContent = text;
    }
    const format = node(parent,"select");
    format.setAttribute("aria-label","Audio format — " + title);
    format.style.cssText = "width:auto;margin:0;flex:none";
    for (const [value,text] of [["mp3","MP3"],["wav","WAV"]]) node(format,"option",text).value = value;
    format.value = lastFormat;
    format.onchange = () => {
      lastFormat = format.value;
      if (!importing) tell(lastFormat === "wav"
        ? "A full WAV is often larger than the 10 MiB mix limit. Download file saves it to this device." : "",true);
    };
    const add = button(parent,"Add to Arrange",async()=>{
      if (!downloadAccess) return tell(importIssues.permission + " Or import your downloaded audio from Files.", true);
      if (importing) {
        if (importing !== add && importing !== save) tell(importIssues.busy,true);
        return;
      }
      importing = add;
      tell("");
      try {
        const issue = await onImport(id,title,format.value);
        if (issue) tell(importIssues[issue] ?? importIssues.unavailable);
      } finally { importing = undefined; }
    });
    let stop = false;
    const label = text => {
      save.textContent = text;
      save.setAttribute("aria-label",text + " — " + title);
    };
    const save = button(parent,"Download file",async()=>{
      if (!downloadAccess) return tell(importIssues.permission,true);
      if (importing === save) {
        stop = true;
        label("Canceling…");
        return;
      }
      if (importing) {
        if (importing !== add) tell(importIssues.busy,true);
        return;
      }
      importing = save;
      stop = false;
      const type = format.value, name = (fileName || "Suno").replace(/[\\/:*?"<>|\x00-\x1f]/g,"_").slice(0,80) + "." + type;
      release?.();
      label("Cancel download");
      tell("Downloading the " + type.toUpperCase() + " to this device…",true);
      try {
        const result = await readFile(id,type,()=>stop || section.isConnected === false,
          percent=>{ if (!stop) label("Cancel download · " + percent + "%"); });
        if (result.stopped) return tell("Download canceled. Nothing saved.",true);
        if (!result.blob) return tell(importIssues[result.issue] ?? importIssues.unavailable,true);
        tell(type.toUpperCase() + " ready · " + (result.blob.size / 1048576).toFixed(1) + " MiB. If it was not saved, choose ",true);
        const file = node(note,"a","Save " + name);
        const url = file.href = URL.createObjectURL(result.blob);
        file.download = name;
        // Free the audio after five minutes, or when another download starts.
        const free = () => {
          clearTimeout(expiry);
          URL.revokeObjectURL(url);
          release = undefined;
          if (file.parentElement === note) tell("");
        };
        const expiry = setTimeout(free,300000);
        expiry.unref?.();
        release = free;
        file.click();
      } catch {
        tell("The download stopped. Check the connection, then try again.",true);
      } finally {
        importing = undefined;
        label("Download file");
      }
    });
    add.setAttribute("aria-label","Add to Arrange — " + title);
    label("Download file");
  }
  function groupButton(id, group, label) {
    button(output, label, () => run("sunoStems", { id, group }, result => {
      output.replaceChildren();
      node(output, "p", "Stem group · " + (result.status || "Unknown status"));
      for (const stem of result.stems) {
        const p = node(output, "p", [stem.part, stem.take && "Take " + stem.take, stem.status].filter(Boolean).join(" · ") + " ");
        link(p, stem.url);
        if (stem.status === "complete") {
          const name = [stem.part,stem.take].filter(Boolean).join(" ");
          arrange(p,stem.id,name,[songs.find(s=>s.id===id)?.title,name].filter(Boolean).join(" - "));
        }
      }
      groupButton(id, group, "Refresh stem group");
    }));
  }
  const defaultModel = "Suno default";
  function modelPicker(parent, value = "") {
    if (!caps?.models?.length) return;
    const choices = node(node(parent,"label","Model"),"select");
    node(choices,"option",defaultModel).value = "";
    for (const id of caps.models) node(choices,"option",id).value = id;
    choices.value = value;
    return choices;
  }
  function review(draft) {
    if (busy) return;
    output.replaceChildren();
    return run("sunoReview", draft, quote => {
      output.replaceChildren();
      const generate = !quote.mode, unquoted = quote.cost === null;
      const action = quote.operation === "sounds" ? "Generate two sounds" :
        quote.operation === "speech" ? "Generate speech" : generate ? "Generate two songs" : "Split " + quote.title;
      node(output, "h4", action);
      const song = generate && (!quote.operation || quote.operation === "custom");
      const chosen = quote.suno?.model ?? quote.model;
      if (song) {
        node(output,"p","Model · " + (chosen || defaultModel + ". Suno chooses the model for your plan."));
        const choices = modelPicker(output,chosen);
        // A different model is a different request: the old ticket and both approvals go.
        if (choices) choices.onchange = () => {
          if (busy) { choices.value = chosen || ""; return; }
          const model = choices.value ? {model:choices.value} : {};
          if (!quote.suno) return review({description:quote.description,...model});
          const {model:_,...suno} = quote.suno;
          return review({operation:quote.operation,suno:{...suno,...model}});
        };
      }
      if (quote.suno) {
        const fields = {title:"Title",lyrics:"Lyrics",style:"Style",negative_style:"Exclude styles",instrumental:"Instrumental",
          script:"Script",prompt:"Speech prompt",backing_music:"Backing music",duration:"Seconds",
          description:"Sound",key:"Key",tempo:"BPM",loop:"Loop",voice_id:"Voice"};
        for (const [key,value] of Object.entries(quote.suno)) {
          if (key === "model") continue;
          if (key === "controls") {
            for (const [name,n] of Object.entries(value))
              node(output,"p",(name==="weirdness"?"Weirdness":"Style influence")+" · "+Math.round(n*100)+"%");
          } else {
            const line=node(output,"p",fields[key]+" · "+(key==="voice_id"?quote.voice:value));
            line.style.cssText="white-space:pre-wrap;overflow-wrap:anywhere";
          }
        }
        if (caps?.ownVoices?.length && !quote.suno.instrumental && quote.operation!=="sounds") {
          const choices=node(node(output,"label","Voice"),"select");
          node(choices,"option","Automatic").value="";
          for (const v of caps.ownVoices) node(choices,"option",v.name).value=v.id;
          choices.value=quote.suno.voice_id||"";
          choices.onchange=()=>{
            const suno={...quote.suno};
            if (choices.value) suno.voice_id=choices.value;
            else delete suno.voice_id;
            return review({operation:quote.operation,suno});
          };
        }
      } else node(output, "p", generate ? quote.description : (quote.mode === "two" ? "2 parts" : "12 parts") + " · two takes");
      node(output, "p", (unquoted ? "Suno does not quote the generation price. One request will spend an unknown number of song credits."
        : "Suno quotes " + quote.cost + " song credits for " + (generate?"both sounds.":"this split.")) + " Balance: " + quote.credits + ". Review expires in two minutes.");
      const rights = check(output, "I own or have permission to use this material and any selected voice.");
      const pay = check(output, unquoted ? "I accept the unknown price for one generation." : "I approve the quoted price.");
      const send = button(output, generate ? "Generate once with Suno credits" : "Split once with Suno credits", () => {
        if (!rights.checked || !pay.checked) {
          status.textContent = "Confirm your rights and the charge before sending.";
          (!rights.checked ? rights : pay).focus();
          return;
        }
        if (busy) return;
        send.disabled = true;
        output.replaceChildren();
        return run("sunoCommit", { ticket: quote.ticket, rights: true, approveCredits: true, acceptUnquoted: unquoted }, result => {
          if (result.group) {
            node(output, "p", "Stem split submitted. Check progress here.");
            groupButton(result.id, result.group, "Check stem group");
          } else {
            node(output, "p", "Submitted to Suno. Check progress or refresh your library.");
            if (song) node(output, "p", "Requested model · " + (result.model || defaultModel));
            if (result.moderationWarning) node(output, "p", "Suno replaced an artist name with genre tags.");
            const kind=quote.operation==="sounds"?"sound":quote.operation==="speech"?"speech":"song";
            const details=node(output,"div");
            for (const [i,id] of result.ids.entries())
              infoButton(details,id,"Check "+kind+" "+(i+1),details);
          }
        });
      });
      button(output, "Cancel review", () => { output.replaceChildren(); status.textContent = "Canceled. Nothing sent."; });
    });
  }
  let caps;
  function infoButton(parent, id, label, choices = null) {
    button(parent, label, () => run("sunoInfo", { id }, song => {
      if (choices) output.replaceChildren(choices);
      else output.replaceChildren();
      node(output, "h4", song.title);
      node(output, "p", [song.status, song.bpm && song.bpm + " BPM", song.musicalKey, song.style].filter(Boolean).join(" · "));
      node(output, "p", song.model ? "Model reported by Suno · " + song.model : "Suno has not reported a model for this take.");
      link(output, song.url);
      if (song.status === "complete") arrange(output,id,song.title);
      if (song.status !== "complete") {
        infoButton(output,id,"Refresh progress",choices);
        return;
      }
      if (caps.stems) song.groups.forEach((group, i) => groupButton(id, group, "Inspect existing stem group " + (i + 1)));
      if (!song.groups.length) {
        const prefix = song.title.trim().toLowerCase() + " - ";
        const candidates = songs.filter(s=>s.id && s.id!==id && s.title.toLowerCase().startsWith(prefix) &&
          /^(instrumental|vocals|backing vocals|drums|bass|guitar|piano|keyboard|percussion|strings|synth|fx|brass|woodwinds|other)$/i
            .test(s.title.slice(prefix.length).trim()));
        node(output,"p",candidates.length ?
          "Suno returned no group. These library titles match. Check the take before adding." :
          "Suno returned no stem group. Check the library for individual parts.");
        for (const part of candidates) {
          const entry = node(output,"div");
          node(entry,"strong",part.title.slice(prefix.length)+" · "+part.id.slice(0,8));
          link(entry,part.url);
          arrange(entry,part.id,part.title);
        }
        if (!creditAccess) node(output,"p","For a new split, reconnect with credit access and review the price.");
      }
      if (song.canSplit && caps.modes.length) {
        node(output, "h4", "New stem split");
        node(output, "p", "Review the price first. A new split makes two takes. Existing stems need no new split.");
      }
      if (song.canSplit) for (const {mode, cost} of caps.modes) {
        const label = "Review " + (mode === "two" ? 2 : 12) + "-part split · " + cost + " credits";
        node(output,"p", mode === "two" ? "Vocals and instrumental" : "Vocals, drums, bass and nine more parts");
        if (caps.credits >= cost) button(output, label, () => review({ id, mode }));
        else node(output, "p", (mode === "two" ? 2 : 12) + "-part split needs " + cost + " credits. Insufficient balance.");
      }
      infoButton(output, id, "Refresh song details",choices);
    }));
  }
  function songTools(song,row) {
    if (!song.id || !row) return;
    arrange(row,song.id,song.title);
    button(row,"Get stems",()=>{
      if (busy) return;
      row.append(section);
      output.replaceChildren();
      return run("sunoCapabilities",{},result=>{
        caps=result;
        if (!caps.info) return node(output,"p","Song inspection is unavailable.");
        infoButton(output,song.id,"Check stems");
        const inspect = output.lastElementChild;
        queueMicrotask(()=>inspect?.click());
      });
    });
  }
  songs.forEach((song,index)=>songTools(song,rows[index]));
  let inspecting = false;
  button(controls, "Check available Suno tools", () => run("sunoCapabilities", {}, result => {
    caps = result;
    controls.replaceChildren();
    const inspectors = node(controls,"div");
    inspecting = caps.info ? inspectors : false;
    if (caps.info) for (const song of songs) {
      if (song.id) infoButton(inspectors, song.id, "Inspect " + song.title);
    }
    if (!inspectors.children.length) node(controls, "p", "Song inspection unavailable. Try refreshing the library.");
    if (!creditAccess) return;
    node(controls, "p", caps.credits === null ? "Credit balance unavailable." : "Song credits available: " + caps.credits);
    if (caps.generate) {
      const prompt = node(node(controls, "label", "Describe a new original song"), "textarea");
      prompt.maxLength = 400;
      const choices = modelPicker(controls, caps.models?.includes("v6.1") ? "v6.1" : "");
      button(controls, "Review generation", () => {
        if (!prompt.value?.trim()) { prompt.focus(); return; }
        return review({ description: prompt.value.trim(), ...(choices?.value ? {model:choices.value} : {}) });
      });
    } else node(controls, "p", "Generation unavailable for this account.");
    if (!caps.modes.length) node(controls, "p", "No verified stem prices or split access.");
  }));
  const reviewDraft = async draft=>{
    if (busy) throw Error("A Suno request is still in progress.");
    if (!creditAccess) throw Error("Reconnect Suno with credit access before reviewing generation.");
    const operation=draft?.mode==="custom"?"custom":draft?.operation;
    if (draft?.provider!=="suno" || !["custom","speech","sounds"].includes(operation) || !draft.suno)
      throw Error("Choose a Suno song, sound or speech draft.");
    root.prepend(section);
    section.scrollIntoView?.({block:"nearest"});
    output.replaceChildren();
    const suno=structuredClone(draft.suno);
    const ready=await run("sunoCapabilities",{listVoices:operation!=="sounds"&&!suno.instrumental},result=>{
      caps=result;
      if (operation==="sounds" && !caps.soundCost)
        return node(output,"p","Sounds require Suno Pro or Premier, a verified price and enough credits.");
      if (operation==="speech" && !caps.speech)
        return node(output,"p","Speech is unavailable for this Suno connection.");
      if (operation==="custom") {
        if (!caps.custom) return node(output,"p","Custom songs are unavailable for this Suno connection.");
        if (draft.preferV61 && !suno.model && caps.models?.includes("v6.1")) suno.model = "v6.1";
        if (suno.model && !caps.models?.includes(suno.model)) {
          node(output,"p",suno.model+" is not offered for this Suno account. Choose another model in Create, or continue with Suno’s default.");
          button(output,"Review with Suno default",()=>{
            delete suno.model;
            return reviewDraft({...draft,suno,preferV61:false});
          });
          return;
        }
        if (!caps.advanced && (suno.controls || suno.negative_style)) {
          node(output,"p","Advanced controls are unavailable. Review without sliders or excluded styles instead.");
          button(output,"Review without advanced controls",()=>{
            delete suno.controls;
            delete suno.negative_style;
            return review({operation,suno});
          });
          return;
        }
      }
      // Finish discovery before starting a separate, non-spending quote.
      return true;
    });
    if (ready === true) return review({operation,suno});
  };
  // A read for the Create form. It keeps an open review and its voices untouched.
  reviewDraft.models = async () => {
    if (busy) throw Error("A Suno request is still in progress.");
    if (!creditAccess) throw Error("Reconnect Suno with credit access to choose a model.");
    const models = await run("sunoCapabilities",{},result=>result.models);
    if (!models?.length) throw Error("No models received from Suno. Check the connection, or keep Suno default.");
    return models;
  };
  // Another library page. Open details, reviews and approvals stay as they are.
  reviewDraft.add = (more,moreRows) => more.forEach((song,index)=>{
    songs.push(song);
    songTools(song,moreRows[index]);
    if (inspecting && song.id) infoButton(inspecting,song.id,"Inspect "+song.title);
  });
  return reviewDraft;
}
