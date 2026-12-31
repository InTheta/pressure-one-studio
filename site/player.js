// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
'use strict'
// Put this computer's download first. Phones and tablets get told to open the page on a computer.
{
  const agent = navigator.userAgent, name = navigator.userAgentData?.platform || navigator.platform || ''
  const tablet = /mac/i.test(name) && navigator.maxTouchPoints > 1
  const phone = tablet || navigator.userAgentData?.mobile || /Android|iPhone|iPad|iPod/.test(agent)
  const system = phone || /CrOS/.test(agent) ? '' : /win/i.test(name) ? 'windows' : /mac/i.test(name) ? 'mac' : /linux/i.test(name) ? 'linux' : ''
  document.documentElement.classList.add(phone ? 'phone' : 'desktop')
  const mine = system && document.querySelector(`.systems [data-system=${system}]`)
  if (mine) {
    mine.classList.add('mine')
    mine.parentNode.prepend(mine)
  }
}
const $ = s => document.querySelector(s)
const deck = $('#deck'), video = $('#deck video'), canvas = $('#visual'), ctx = canvas.getContext('2d')
const seek = $('#seek'), pp = $('#pp'), mute = $('#mute')
const knobs = [...document.querySelectorAll('.eq input')]
const reduced = matchMedia('(prefers-reduced-motion: reduce)')
const bands = [['lowshelf',140],['peaking',1200],['highshelf',6500]]
const release = $('#error a').href
let audio, analyser, filters, bins, raf, visible = true, external = false, native = false
const format = t => Math.floor(t / 60) + ':' + String(Math.floor(t % 60)).padStart(2,'0')
const fill = el => el.style.setProperty('--at',100 * (el.value - el.min) / (el.max - el.min) + '%')
function setEq(on) {
  for (const el of [...knobs,$('#reset')]) el.disabled = !on
  $('#eqnote').hidden = on
}
// Web Audio is optional. Nothing here may stop the video from playing.
function connect() {
  try {
    audio ??= new (window.AudioContext || window.webkitAudioContext)()
    if (audio.state === 'running') route()
    else audio.resume().then(route).catch(() => {})
  } catch { setEq(false) }
}
// A routed video is silent while its context is blocked, so wait until the context runs.
// Metadata must be loaded too, because the release copy would be silent in Web Audio.
function route() {
  if (filters || external || audio?.state !== 'running' || video.readyState < 1) return
  try {
    const nodes = bands.map(([type,f],i) => {
      const node = audio.createBiquadFilter()
      node.type = type
      node.frequency.value = f
      node.gain.value = Number(knobs[i].value)
      return node
    })
    const meter = audio.createAnalyser()
    meter.fftSize = 2048
    meter.smoothingTimeConstant = .76
    bins = new Uint8Array(meter.frequencyBinCount)
    nodes.reduce((prev, node) => prev.connect(node)).connect(meter).connect(audio.destination)
    audio.createMediaElementSource(video).connect(nodes[0])
    analyser = meter
    filters = nodes
    setEq(true)
  } catch { setEq(false) }
}
function nativeControls() {
  showFilm(true)
  if (document.activeElement === $('#toggle')) pp.focus({preventScroll:true})
  $('#toggle').hidden = true
  video.controls = native = true
}
function showError() {
  $('#error').hidden = false
  nativeControls()
}
// GitHub release files send no CORS headers. Drop crossorigin to play one, without the EQ.
function useRelease() {
  if (external || filters) return false
  external = true
  const again = !video.paused, at = video.currentTime
  setEq(false)
  video.removeAttribute('crossorigin')
  video.src = release
  if (again) start(at)
  else if (at) video.currentTime = at
  return true
}
function showFilm(film) {
  video.hidden = !film
  $('#start').lastChild.textContent = film ? 'Play demo' : 'Play track'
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
  $('#error').hidden = true
  if (typeof time === 'number') video.currentTime = time
  // Play inside the click. Audio setup runs beside it and never delays it.
  video.play()?.catch(err => {
    if (err.name === 'AbortError') return
    if (err.name !== 'NotSupportedError' || !useRelease()) showError()
  })
  connect()
}
function watch(t) {
  showFilm(true)
  start(t)
  deck.scrollIntoView({block:'center',behavior:reduced.matches?'instant':'smooth'})
}
$('#watch').onclick = () => watch(0)
$('.demo-pill')?.addEventListener('click', e => {
  e.preventDefault()
  watch(0)
  pp.focus({preventScroll:true})
})
$('#still').onclick = () => watch(30)
$('#viz').onclick = () => showFilm(false)
$('#film').onclick = () => showFilm(true)
pp.onclick = $('#toggle').onclick = () => video.paused ? start() : video.pause()
for (const ev of ['pause','play','ended']) video.addEventListener(ev,update)
for (const ev of ['playing','canplay']) video.addEventListener(ev,() => { $('#error').hidden = true })
video.addEventListener('playing',() => setTimeout(() => { if (!filters) setEq(false) },800))
video.onerror = () => { if (!useRelease()) showError() }
// Let the browser try both local codecs before using the download mirror.
video.querySelector('source:last-of-type').onerror = useRelease
video.ontimeupdate = () => {
  seek.value = video.currentTime
  $('#now').textContent = format(video.currentTime)
  seek.setAttribute('aria-valuetext',format(video.currentTime))
  fill(seek)
}
video.onloadedmetadata = () => {
  if (isFinite(video.duration)) seek.max = video.duration
  route()
}
seek.oninput = () => {
  const t = Number(seek.value)
  video.currentTime = t
  $('#now').textContent = format(t)
  seek.setAttribute('aria-valuetext',format(t))
  fill(seek)
}
mute.onclick = () => { video.muted = !video.muted }
video.onvolumechange = () => {
  mute.setAttribute('aria-pressed',video.muted)
  mute.setAttribute('aria-label',video.muted ? 'Unmute' : 'Mute')
}
$('#full').onclick = () => {
  showFilm(true)
  if (video.requestFullscreen) video.requestFullscreen().catch(nativeControls)
  else if (video.webkitEnterFullscreen) video.webkitEnterFullscreen()
  else nativeControls()
}
document.onfullscreenchange = () => { video.controls = native || !!document.fullscreenElement }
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
  el.dataset.name = el.closest('table').querySelector('thead tr')?.cells[el.cellIndex]?.textContent ?? ''
})
// The page and the video deck share one analyser. Sample bands logarithmically.
const background = $('#field'), field = background.getContext('2d')
let pointer = .7, target = .7, lift = 0, targetLift = 0, lastPaint = 0
const hero = $('.hero')
hero.addEventListener('pointermove',e=>{
  const bounds=hero.getBoundingClientRect()
  target=(e.clientX-bounds.left)/bounds.width
  targetLift=1-(e.clientY-bounds.top)/bounds.height
})
hero.addEventListener('pointerleave',()=>{targetLift=0})
function ribbons(g,night,t,levels) {
  const w=g.canvas.width, h=g.canvas.height
  g.clearRect(0,0,w,h)
  if(night){
    const sky=g.createLinearGradient(0,0,0,h)
    sky.addColorStop(0,'#07252b')
    sky.addColorStop(1,'#28665d')
    g.fillStyle=sky
    g.fillRect(0,0,w,h)
    const sun=g.createLinearGradient(0,94,0,476)
    sun.addColorStop(0,'#ffe7a9')
    sun.addColorStop(1,'#f67548')
    g.fillStyle=sun
    g.beginPath()
    g.arc(w*.56,h*.46,192+levels[5]*18,0,Math.PI*2)
    g.fill()
  }
  const step=w/(levels.length-1), count=night?40:32
  for(let j=0;j<count;j++){
    const k=j/count
    g.beginPath()
    for(let i=0;i<levels.length;i++){
      const r=i/(levels.length-1)
      const swell=Math.sin(r*10+t*.76+k*3.7)*.11 + Math.cos(r*18-t*.54-k*4.2)*.06
      const touch=Math.exp(-((r-pointer)**2)*40)*lift*.23
      const y=h*((night ? .54 : .8)+k*.23+swell-touch-levels[i]*(1-k)*.32)
      if(i===0)g.moveTo(0,y)
      else g.lineTo(i*step,y)
    }
    g.strokeStyle=night?(j<12?'#ffe2a3':'#69e9bf'):(j<12?'#ea793d':'#167961')
    g.globalAlpha=night ? .9 : .52
    g.lineWidth=night?2.6:1.6
    g.stroke()
  }
  g.globalAlpha=1
}
const levels=new Float32Array(181)
function paint(now){
  const t=now/1000
  const live=analyser&&!video.paused&&!video.muted
  if(live)analyser.getByteFrequencyData(bins)
  pointer+=(target-pointer)*.13
  lift+=(targetLift-lift)*.09
  for(let i=0;i<levels.length;i++){
    const r=i/(levels.length-1)
    const bin=Math.floor(2*Math.pow(402,r))
    const level=live?bins[bin]/255:.22+.10*Math.sin(t*2.1+r*17)+.08*Math.cos(t+r*30)
    levels[i]=Math.max(.01,level+.012*Number(knobs[Math.min(2,Math.floor(r*3))].value))
  }
  ribbons(field,false,t,levels)
  if(video.hidden)ribbons(ctx,true,t,levels)
}
function animate(now=performance.now()) {
  cancelAnimationFrame(raf)
  if (!visible || document.hidden) return
  if (reduced.matches || now-lastPaint>=32) {
    paint(reduced.matches?0:now)
    lastPaint=now
  }
  if(!reduced.matches)raf=requestAnimationFrame(animate)
}
new IntersectionObserver(([entry])=>{visible=entry.isIntersecting;animate()}).observe(hero)
document.addEventListener('visibilitychange',()=>animate())
reduced.addEventListener('change',()=>animate())
animate()
// The sources can fail before this deferred script adds its listeners.
if (video.networkState === HTMLMediaElement.NETWORK_NO_SOURCE) useRelease()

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
  for (const film of films) film.pause()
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
      if (reduced.matches) {
        $('.meter span').style.transform = 'scaleX(1)'
        return
      }
      const phase = Math.max(audio.currentTime-when,0)/data[0].duration
      $('.meter span').style.transform = 'scaleX('+ (phase%1) +')'
      progress=requestAnimationFrame(move)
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
const films = [...document.querySelectorAll('video')]
for (const film of films) {
  if (film !== video) {
    const unavailable = () => {
      const link = film.closest('.reel').querySelector('a')
      link.textContent = 'Download MP4 ↓'
      const notice = film.closest('.reel').querySelector('p')
      notice.setAttribute('role', 'status')
      notice.textContent = 'Inline playback is unavailable. Use the MP4 link to watch this session.'
    }
    film.addEventListener('error', unavailable)
    film.querySelector('source:last-of-type').addEventListener('error', unavailable)
    if (film.networkState === HTMLMediaElement.NETWORK_NO_SOURCE) unavailable()
  }
  film.addEventListener('play', () => {
    if (film.paused) return
    stopPair()
    for (const other of films) if (other !== film) other.pause()
  })
}
window.addEventListener('pagehide',stopPair)
// Start a demo further down the page at the moment a section describes.
document.querySelectorAll('[data-reel]').forEach(el => {
  const film = document.querySelector('#' + el.dataset.reel + ' video')
  el.onclick = () => {
    const at = Number(el.dataset.at)
    if (film.readyState) film.currentTime = at
    else film.addEventListener('loadedmetadata',() => { film.currentTime = at },{once:true})
    film.play()?.catch(() => {})
    film.scrollIntoView({block:'center',behavior:reduced.matches?'instant':'smooth'})
    film.focus({preventScroll:true})
  }
})
document.querySelectorAll('[data-copy]').forEach(el => {
  const code = el.previousElementSibling, name = el.getAttribute('aria-label')
  let timer
  el.onclick = async () => {
    let done = 'Copied'
    try { await navigator.clipboard.writeText(code.textContent) }
    catch {
      getSelection().selectAllChildren(code)
      done = 'Selected'
    }
    el.textContent = done
    el.setAttribute('aria-label',done)
    clearTimeout(timer)
    timer = setTimeout(() => { el.textContent = 'Copy'; el.setAttribute('aria-label',name) },1800)
  }
})
// Without this script every route stays visible, one after another.
const routes = [...document.querySelectorAll('.route-tabs [role=tab]')]
function pickRoute(tab, focus) {
  for (const el of routes) {
    const on = el === tab
    el.setAttribute('aria-selected',on)
    el.tabIndex = on ? 0 : -1
    document.getElementById(el.getAttribute('aria-controls')).hidden = !on
  }
  if (focus) tab.focus()
}
routes.forEach((el,i) => {
  const panel = document.getElementById(el.getAttribute('aria-controls'))
  panel.setAttribute('role','tabpanel')
  panel.setAttribute('aria-labelledby',el.id)
  el.onclick = () => pickRoute(el)
  el.onkeydown = e => {
    const to = {ArrowRight:i+1,ArrowLeft:i-1,Home:0,End:routes.length-1}[e.key]
    if (to === undefined) return
    e.preventDefault()
    pickRoute(routes.at(to % routes.length),true)
  }
})
if (routes.length) {
  $('.route-tabs').hidden = false
  pickRoute(routes[0])
}
// Native playback stays available if the interactive deck cannot initialize.
if (!native) {
  video.controls = false
  $('#toggle').hidden = false
}
