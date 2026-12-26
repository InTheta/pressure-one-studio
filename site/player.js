// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
'use strict'
const $ = s => document.querySelector(s)
const deck = $('#deck'), video = $('video'), canvas = $('canvas'), ctx = canvas.getContext('2d')
const seek = $('#seek'), pp = $('#pp'), mute = $('#mute')
const knobs = [...document.querySelectorAll('.eq input')]
const reduced = matchMedia('(prefers-reduced-motion: reduce)')
const bands = [['lowshelf',140],['peaking',1200],['highshelf',6500]]
let audio, analyser, filters, bins, raf, visible = true
const format = t => Math.floor(t / 60) + ':' + String(Math.floor(t % 60)).padStart(2,'0')
const fill = el => el.style.setProperty('--at',100 * (el.value - el.min) / (el.max - el.min) + '%')
function connect() {
  if (!audio && window.AudioContext) {
    audio = new AudioContext()
    const src = audio.createMediaElementSource(video)
    filters = bands.map(([type,f],i) => {
      const node = audio.createBiquadFilter()
      node.type = type
      node.frequency.value = f
      node.gain.value = Number(knobs[i].value)
      return node
    })
    analyser = audio.createAnalyser()
    analyser.fftSize = 2048
    analyser.smoothingTimeConstant = .76
    bins = new Uint8Array(analyser.frequencyBinCount)
    filters.reduce((prev, node) => prev.connect(node), src).connect(analyser).connect(audio.destination)
  }
  if (audio?.state === 'suspended') audio.resume().catch(() => {})
}
function screen(film) {
  video.hidden = !film
  canvas.hidden = film
  $('#viz').setAttribute('aria-pressed',!film)
  $('#film').setAttribute('aria-pressed',film)
  animate()
}
function update() {
  const playing = !video.paused
  deck.classList.toggle('playing',playing)
  pp.setAttribute('aria-label',playing ? 'Pause' : 'Play')
  $('#toggle').setAttribute('aria-label',playing ? 'Pause Sunshine Motel' : 'Play Sunshine Motel')
  $('#pp use').setAttribute('href',playing ? '#pause' : '#play')
  animate()
}
function start(time) {
  stopPair()
  try {
    connect()
    if (typeof time === 'number') video.currentTime = time
    $('#error').hidden = true
    video.play().catch(err => { if (err.name !== 'AbortError') $('#error').hidden = false })
  } catch { $('#error').hidden = false }
}
function watch(t) {
  screen(true)
  start(t)
  deck.scrollIntoView({block:'center',behavior:reduced.matches?'instant':'smooth'})
}
$('#watch').onclick = () => watch(0)
$('#still').onclick = () => watch(30)
$('#viz').onclick = () => screen(false)
$('#film').onclick = () => screen(true)
pp.onclick = $('#toggle').onclick = () => video.paused ? start() : video.pause()
for (const ev of ['pause','play','ended']) video.addEventListener(ev,update)
video.onerror = () => $('#error').hidden = false
video.ontimeupdate = () => {
  seek.value = video.currentTime
  $('#now').textContent = format(video.currentTime)
  seek.setAttribute('aria-valuetext',format(video.currentTime))
  fill(seek)
}
video.onloadedmetadata = () => { if (isFinite(video.duration)) seek.max = video.duration }
seek.oninput = () => { video.currentTime = Number(seek.value); fill(seek) }
mute.onclick = () => { video.muted = !video.muted }
video.onvolumechange = () => {
  mute.setAttribute('aria-pressed',video.muted)
  mute.setAttribute('aria-label',video.muted ? 'Unmute' : 'Mute')
}
$('#full').onclick = () => {
  screen(true)
  if (video.requestFullscreen) video.requestFullscreen().catch(() => video.controls = true)
  else if (video.webkitEnterFullscreen) video.webkitEnterFullscreen()
  else video.controls = true
}
document.onfullscreenchange = () => { video.controls = !!document.fullscreenElement }
knobs.forEach((el,i) => {
  el.oninput = () => {
    const val = Number(el.value)
    el.previousElementSibling.value = (val>0?'+':'') + val + ' dB'
    el.setAttribute('aria-valuetext',el.previousElementSibling.value)
    if (filters) filters[i].gain.setTargetAtTime(val,audio.currentTime,.018)
    fill(el)
    animate()
  }
})
$('#reset').onclick = () => knobs.forEach(el => { el.value=0; el.oninput() })
document.querySelectorAll('.steps button').forEach(el => {
  el.onclick = () => {
    document.querySelectorAll('.steps button').forEach(btn => btn.setAttribute('aria-pressed',el===btn))
    watch(Number(el.dataset.time))
    pp.focus({preventScroll:true})
  }
})
document.querySelectorAll('tbody td').forEach(el => {
  el.dataset.name = document.querySelector('thead tr').cells[el.cellIndex].textContent
})
// Paint the fixed sky once. The wing outline stays recognisable at silent passages.
const sky = document.createElement('canvas')
sky.width=1280
sky.height=720
const g=sky.getContext('2d')
const skyColor=g.createLinearGradient(0,0,0,720)
skyColor.addColorStop(0,'#081f26')
skyColor.addColorStop(.6,'#16423e')
skyColor.addColorStop(1,'#082225')
g.fillStyle=skyColor
g.fillRect(0,0,1280,720)
const glow=g.createRadialGradient(640,287,80,640,287,530)
glow.addColorStop(0,'#ffa04d77')
glow.addColorStop(.6,'#ff96531f')
glow.addColorStop(1,'#ff965300')
g.fillStyle=glow
g.fillRect(0,0,1280,720)
for(let i=1;i<194;i++){
  g.fillStyle='rgba(237,248,211,'+(.22+(i%9)*.05)+')'
  const x=(i*739)%1280,y=i*i*97%564,r=i%3+1
  g.fillRect(x,y,r,r)
  if(i%14===0){ g.fillRect(x-6,y,15,2);g.fillRect(x,y-6,2,15) }
}
g.save()
g.beginPath()
g.arc(640,306,224,0,Math.PI*2)
g.clip()
const sun=g.createLinearGradient(0,85,0,502)
sun.addColorStop(0,'#ffe3a0')
sun.addColorStop(.5,'#ff9464')
sun.addColorStop(1,'#f46557')
g.fillStyle=sun
g.fillRect(412,80,456,204)
for(let i=0;i<16;i++)g.fillRect(412,284+i*16,456,Math.max(2,15-i))
g.restore()
g.strokeStyle='#ddffcf28'
for(let r of [252,320,428,546]){
  g.beginPath()
  g.arc(640,315,r,0,2*Math.PI)
  g.stroke()
}
g.font='bold 20px monospace'
g.fillStyle='#bcdfce'
g.fillText('◉  48 kHz',36,50)
g.textAlign='right'
g.fillText('STEREO',1244,50)
const topLine=[[0,272],[.044,267],[.09,198],[.115,300],[.17,312],[.34,244],[.54,194],[.75,163],[1,142]]
const lowLine=[[0,560],[.17,406],[.28,397],[.405,464],[.45,385],[.58,347],[.71,380],[.72,295],[.81,220],[1,142]]
function interpolate(line,r){
  const k=line.findIndex(([x])=>x>=r)
  if(k<=0)return line[0][1]
  const [a,u]=line[k-1],[b,v]=line[k]
  return u+(v-u)*(r-a)/(b-a)
}
const ink=ctx.createLinearGradient(0,146,0,570)
ink.addColorStop(0,'#c5fcd9')
ink.addColorStop(.45,'#64edc2')
ink.addColorStop(1,'#17a298')
function paint(t) {
  ctx.drawImage(sky,0,0)
  const live=analyser&&!video.paused&&!video.muted
  if(live)analyser.getByteFrequencyData(bins)
  for(let i=-68;i<=68;i++){
    const r=Math.abs(i)/68, x=640+i*8.45, band=Math.min(2,Math.floor(r*3))
    const amp=live?bins[Math.floor(2*Math.pow(390,r))]/255:.36+.22*Math.cos(t*.002+i*.37)*Math.sin(t*.003-i*.9)
    const move=(amp-.38)*70+Number(knobs[band].value)*2
    const y=interpolate(topLine,r)-move*(1-r*.65)
    const bottom=interpolate(lowLine,r)+move*.4
    const h=Math.max(5,bottom-y)
    ctx.fillStyle='#082d30'
    ctx.fillRect(x-4.45,y-7,8.9,h+14)
    ctx.fillStyle=ink
    ctx.fillRect(x-2.9,y,5.8,h)
    ctx.fillStyle='#f7ffdc'
    ctx.fillRect(x-2.9,bottom-h*amp*.68,5.8,h*amp*.68)
    if(Math.abs(i)>15){
      ctx.fillStyle='#a8ffdf65'
      ctx.fillRect(x-2,634-amp*29,4,amp*58+2)
    }
  }
}
function animate() {
  cancelAnimationFrame(raf)
  if (canvas.hidden || !visible) return
  paint(reduced.matches?0:performance.now())
  if (!reduced.matches) raf=requestAnimationFrame(animate)
}
new IntersectionObserver(([entry]) => { visible=entry.isIntersecting;animate() }).observe(deck)
reduced.addEventListener('change',animate)
animate()
// Both four-bar buffers share one audio clock. Change gain, never seek on a switch.
const audition = $('#audition'), sides = [...document.querySelectorAll('.side')]
let clips, playing = false, current = 0, sources = [], gains = [], progress, ticket = 0
function choose(index) {
  current = index
  sides.forEach((el,i) => {
    el.setAttribute('aria-pressed',i === current)
    if (gains[i]) gains[i].gain.setTargetAtTime(i === current ? 1 : 0,audio.currentTime,.006)
  })
}
function stopPair() {
  ++ticket
  playing = false
  for (const node of sources) node.stop()
  sources = []
  gains = []
  cancelAnimationFrame(progress)
  $('.meter span').style.transform = 'scaleX(0)'
  $('#audition use').setAttribute('href','#play')
  audition.setAttribute('aria-label','Play comparison')
  $('#notice').textContent = 'Matched playback · EQ bypassed'
}
async function compare() {
  video.pause()
  const run = ++ticket
  playing = true
  $('#notice').textContent = 'Loading both versions…'
  $('#audition use').setAttribute('href','#pause')
  audition.setAttribute('aria-label','Pause comparison')
  try {
    connect()
    clips ??= Promise.all(['mix.wav','master.wav'].map(async path => {
      const r = await fetch(path)
      if (!r.ok) throw new Error(path)
      return audio.decodeAudioData(await r.arrayBuffer())
    }))
    const data = await clips
    if (ticket !== run) return
    gains = data.map(() => audio.createGain())
    sources = data.map((buffer,i) => {
      const src = audio.createBufferSource()
      src.loop = true
      src.buffer = buffer
      gains[i].gain.value = i===current?1:0
      src.connect(gains[i]).connect(audio.destination)
      return src
    })
    const when = audio.currentTime+.05
    for (const node of sources) node.start(when)
    $('#notice').textContent = 'Looping four bars · EQ bypassed'
    function move(){
      const phase = Math.max(audio.currentTime-when,0)/data[0].duration
      $('.meter span').style.transform = 'scaleX('+ (phase%1) +')'
      if(!reduced.matches) progress=requestAnimationFrame(move)
    }
    move()
  } catch {
    clips = null
    stopPair()
    $('#notice').textContent = 'Audio unavailable. Try the comparison in the video.'
  }
}
sides.forEach((el,i) => el.onclick = () => { choose(i); if (!playing) compare() })
audition.onclick = () => playing ? stopPair() : compare()
video.addEventListener('play',stopPair)
window.addEventListener('pagehide',stopPair)
