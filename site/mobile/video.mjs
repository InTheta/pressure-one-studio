// SPDX-License-Identifier: GPL-3.0-or-later
// Tab-local MP4/WebM clips. Video never enters the audio project or a provider request.
export function mountVideo(root, options) {
  const box = document.createElement("div");
  box.innerHTML = `<label>Open local video<input type="file" accept="video/mp4,video/webm"></label>
    <p>Video stays in this tab. Save a trim before leaving.</p>
    <section hidden><video playsinline controls preload="metadata"></video>
    <canvas width="640" height="80" aria-label="Clip waveform"></canvas>
    <div class="row"><label>In · s<input type="number" min="0" step=".01" value="0"></label>
    <label>Out · s<input type="number" min="0" step=".01"></label></div>
    <div class="row"><button type="button">Mark in</button><button type="button">Mark out</button></div>
    <div class="row"><button type="button">Play trim</button><button type="button">Export trim</button></div>
    <output role="status"></output></section>`;
  root.append(box);
  const [file,start,end] = box.querySelectorAll("input");
  const [markIn,markOut,play,save] = box.querySelectorAll("button");
  const video = box.querySelector("video"), canvas=box.querySelector("canvas"), ctx=canvas.getContext("2d");
  const info=box.querySelector("output");
  let src, exporting, peaks, timer, previewing=false;
  const valid = () => start.value!=="" && end.value!=="" && +start.value>=0 && +end.value>+start.value && +end.value<=video.duration;
  function paint() {
    const d=video.duration;
    if (!Number.isFinite(d)||d<=0) return;
    ctx.clearRect(0,0,640,80);
    ctx.fillStyle="#21483d";
    if (valid()) ctx.fillRect(640*start.value/d,0,640*(end.value-start.value)/d,80);
    ctx.fillStyle="#56dfaf";
    if (peaks) peaks.forEach((v,i)=>ctx.fillRect(i*2,40-v,1.7,2*v));
    else ctx.fillRect(0,39,640,2);
    ctx.fillStyle="#fff"; ctx.fillRect(640*video.currentTime/d,0,3,80);
    play.disabled=!valid()||!!exporting;
    save.disabled=play.disabled||!video.captureStream||!globalThis.MediaRecorder||!MediaRecorder.isTypeSupported("video/webm");
  }
  function stop() {
    clearInterval(timer);
    previewing=false;
    video.pause();
    if (exporting?.state==="recording") exporting.stop();
  }
  function dispose() {
    if (exporting) exporting.onstop=null;
    stop(); exporting=null;
    if(src) URL.revokeObjectURL(src);
    src=peaks=null;
    video.removeAttribute("src");video.load();box.querySelector("section").hidden=true;
  }
  function open(blob) {
    dispose();
    if (!blob || blob.size>128*1024*1024) { options.say("Choose a video under 128 MiB."); return; }
    box.querySelector("section").hidden=false;
    info.textContent="Loading clip…";
    video.src=src=URL.createObjectURL(blob);
    video.onloadedmetadata=async()=>{
      const current=src;
      start.value=0;end.value=Math.floor(video.duration*100)/100;
      start.max=end.max=video.duration;paint();
      info.textContent="Drag the player scrubber, then mark in and out.";
      if (video.duration>180 || blob.size>32*1024*1024) { info.textContent="Waveform available on short clips up to 32 MiB and 3 minutes.";return; }
      try {
        const buffer=await new OfflineAudioContext(1,1,22050).decodeAudioData(await blob.arrayBuffer());
        if(current!==src)return;
        const data=buffer.getChannelData(0);
        peaks=new Float32Array(320);
        for(let i=0;i<data.length;i++){
          const b=Math.floor(i*320/data.length);peaks[b]=Math.max(peaks[b],Math.min(39,Math.abs(data[i])*39));
        }
        paint();
      } catch { if(current===src) info.textContent="No decodable audio · video timeline only."; }
    };
  }
  file.onchange=()=>{if(file.files[0])open(file.files[0]);file.value="";};
  video.ontimeupdate=paint;
  video.onerror=()=>{if(src)info.textContent="Cannot play this video in this browser.";};
  start.oninput=end.oninput=paint;
  canvas.onclick=e=>{video.currentTime=video.duration*e.offsetX/canvas.clientWidth;};
  markIn.onclick=()=>{start.value=video.currentTime.toFixed(2);paint();};
  markOut.onclick=()=>{end.value=Math.floor(video.currentTime*100)/100;paint();};
  async function run(record) {
    if(!valid()||previewing)return;
    previewing=true;
    const current=src, until=Number(end.value);
    try {
      video.pause(); video.currentTime=Number(start.value);
      if(video.seeking)await new Promise(resolve=>video.addEventListener("seeked",resolve,{once:true}));
      if(!current||current!==src)return;
      if(record){
        const stream=video.captureStream();
        if(!stream.getVideoTracks().length)throw Error();
        const recorder=exporting=new MediaRecorder(stream,{mimeType:"video/webm"});
        const chunks=[];
        recorder.ondataavailable=e=>{if(e.data.size)chunks.push(e.data);};
        recorder.onstop=()=>{
          exporting=null;paint();
          if(current!==src||!chunks.length||video.currentTime<until-.12){info.textContent="Trim interrupted.";return;}
          const link=document.createElement("a");
          link.href=URL.createObjectURL(new Blob(chunks,{type:"video/webm"}));
          link.download="Pressure One trim.webm";link.click();
          setTimeout(()=>URL.revokeObjectURL(link.href),30000);
          info.textContent="Trim exported · WebM";
        };
        recorder.start();paint(); info.textContent="Exporting in real time. Keep this tab open.";
      }
      timer=setInterval(()=>{if(video.currentTime>=until||video.ended||document.hidden)stop();},16);
      await video.play();
    }catch{stop();info.textContent="Playback or trim export unavailable in this browser.";}
  }
  video.onpause=()=>{if(previewing&&!video.seeking&&video.paused)stop();};
  play.onclick=()=>run(false);save.onclick=()=>run(true);
  return {open,dispose};
}
