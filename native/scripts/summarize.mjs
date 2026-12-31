// Convert a single measurement directory to a machine-readable verdict. Missing instances
// are distinct from valid zeroes. Frame rates are Rune drawing rates, not monitor refresh.
import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'

const sum = a => a.reduce((acc, v) => acc + v, 0)
const finite = a => a.filter(Number.isFinite)
const mean = a => a.length ? sum(a) / a.length : null
const pct = (a, p) => a.length ? [...a].sort((x,y) => x-y)[Math.ceil(p * a.length) - 1] : null
const round = n => Number.isFinite(n) ? Math.round(n * 1000) / 1000 : null
const median = a => pct(a, 0.5)
const records = path => readFileSync(path,'utf8').trim().split(/\r?\n/).filter(Boolean).map(JSON.parse)

// Windows can retain a process-memory instance containing two zeroes after DX12
// has returned its allocation. An idle engine instance still counts as retained.
export function released(row) {
  return row.memoryInstanceCount > 0 && row.engineInstanceCount > 0 &&
    row.engines.length === 0 &&
    row.memory.every(m => m.dedicated === 0 && m.shared === 0)
}

function point(row) {
  const usage = finite(row.engines.map(e => e.utilization))
  return {
    ms: row.wall_ms, workingSetPrivate: row.workingSetPrivate, privateBytes: row.privateBytes,
    cpuCorePct: round(row.cpuCorePct), gpuInstances: row.memory.length, engines: row.engines.length,
    dedicated: row.memory.length ? sum(row.memory.map(d => d.dedicated)) : null,
    shared: row.memory.length ? sum(row.memory.map(d => d.shared)) : null,
    busyEnginePct: usage.length ? round(Math.max(...usage)) : null, windows: row.windows.length,
  }
}

function stats(samples) {
  const p = samples.map(point)
  const values = key => finite(p.map(x => x[key]))
  const peak = key => pct(values(key),1)
  return {
    samples:p.length, privateMedian:median(values('workingSetPrivate')), committedMedian:median(values('privateBytes')),
    peakPrivate:peak('workingSetPrivate'), cpuMean:round(mean(values('cpuCorePct'))),
    dedicatedPeak:peak('dedicated'),sharedPeak:peak('shared'),enginePeakPct:peak('busyEnginePct'),
  }
}

export function summarize(dir) {
  const run = JSON.parse(readFileSync(join(dir,'run.json'),'utf8'))
  const t = records(join(dir,'telemetry.jsonl'))
  const c = records(join(dir,'counters.jsonl'))
  const all = k => t.filter(v => v.event === k)
  const between = (from, to) => c.filter(v => v.wall_ms>=from && v.wall_ms<to)
  const failures = all('failure').map(r => r.data.message)
  const check = (ok,msg) => {if (!ok) failures.push(msg)}
  const views = all('view')
  const exit = all('exit').at(-1)?.data
  const start = all('start')[0]?.data
  const hold = all('hold')[0]?.wall_ms
  const out = {
    run, failures, exit,
    renderers:[...new Set(views.map(e=>e.data.renderer))],
    adapters:[...new Set(views.map(e=>e.data.adapter).filter(Boolean))],
    devices:all('gpu').map(row=>[row.us,row.data.state]),
    counters:stats(c), worstReadMs:pct(c.map(r=>r.read_ms),1),
    windowDpi:[...new Set(c.flatMap(x=>x.windows.map(w=>w.dpi)))],
    tree:[...new Set(c.flatMap(x=>x.tree))],
  }
  check(run.exit===0 && exit?.failed===false,'missing clean exit')
  check(run.pid===start?.pid && run.scenario===start?.case && run.profile===start?.profile,'wrong run identity')
  check(hold && c.length>0 && c.every(x=>x.pid===run.pid && x.memoryInstanceCount>0 && x.engineInstanceCount>0),
    'missing process or GPU counter samples')
  if (['tray','cpu','only'].includes(run.scenario)) {
    check(!all('gpu').length && !exit?.gpu_ready && views.every(x=>x.data.renderer==='Cpu'&&!x.data.adapter),
      'unexpected GPU creation or handover')
    check(c.every(x=>x.memory.every(m=>m.dedicated===0&&m.shared===0) &&
      x.engines.every(e=>!e.utilization&&!e.running100ns)),'unexpected per-PID GPU activity')
  }
  if (run.scenario==='tray') {
    check(!views.length && !c.some(x=>x.windows.length) && all('tray_created').length===1,'tray created a window or failed')
  }
  if (run.hold>=330 && hold) {
    out.idle = [5,30,60,330].map(seconds=>{
      const target=hold+seconds*1000
      const sample=c.find(x=>x.wall_ms>=target)
      check(sample && sample.wall_ms-target<1500 && !sample.windows.length,'missing or visible at '+seconds+' s')
      return sample && {seconds,actual:(sample.wall_ms-hold)/1000,...point(sample)}
    })
  }
  if (['cpu','dx12'].includes(run.scenario)) {
    const req=all('overlay_request'), frames=all('overlay_frame'), hidden=all('hidden')
    const anchors=all('anchor')
    check(start.crt_static,'probe was built without static CRT')
    check(req.length===3 && frames.length===3 && hidden.length===3 && anchors.length===3,
      'incomplete overlay cycles')
    check(frames.every((r,i)=>r.data.committed && r.data.cycle===i && !r.data.error &&
      r.data.surface?.startsWith(run.scenario==='cpu'?'CpuPainter':'Dx12')), 'overlay commit or backend mismatch')
    check(new Set(anchors.map(x=>x.data.above)).size===2,'edge flip not exercised')
    out.cycles=hidden.map((h,i)=>{
      const begin=req.find(x=>x.data.cycle===i)
      const anchor=anchors.find(x=>x.data.cycle===i)?.data
      if(!begin || !anchor) {check(false,'missing anchor or request'); return null}
      const shown=between(begin.wall_ms,h.wall_ms)
      const ws=shown.flatMap(x=>x.windows)
      const after=c.find(x=>x.wall_ms>=h.wall_ms+300)
      const cards=all('card').filter(x=>x.data.cycle===i)
      const first=all('first_present').find(r=>r.data.cycle===i && r.data.presented)
      const sizes=new Set(ws.map(w=>[w.hwnd,w.x,w.y,w.w,w.h].join(',')))
      const [x,y]=anchor.origin_px
      const [width,height]=anchor.canvas.map(n=>Math.round(n*anchor.scale))
      check(!h.data.surface && after && !after.windows.length, 'surface/window retained in cycle '+i)
      check(ws.length>=2 && ws.every(w=>w.noActivate&&!w.foreground), 'activation or insufficient samples in cycle '+i)
      check(sizes.size===1 && ws.every(w=>Math.abs(w.x-x)<=1 && Math.abs(w.y-y)<=1 &&
        Math.abs(w.w-width)<=1 && Math.abs(w.h-height)<=1),'native window moved or resized in cycle '+i)
      check(cards.length && cards.at(-1).data.complete && cards.at(-1).data.chars===begin.data.total,
        'incomplete text in cycle '+i)
      const moved=cards.slice(1).map((r,j)=>r.data.height-cards[j].data.height)
      const maxStep=Math.max(0,...moved)
      const mismatch=cards.filter(({data:f},j)=>f.prefix<1 || f.fraction<0 || f.fraction>1 ||
        Math.abs(f.height-(54+24*(f.rows-1+f.fraction)))>0.01 ||
        f.canvas.some((n,k)=>Math.abs(n-anchor.canvas[k])>1.1) ||
        (j>0 && f.chars<cards[j-1].data.chars))
      check(!mismatch.length && moved.every(n=>n>=0),'out-of-order text/geometry in cycle '+i)
      check(new Set(cards.map(x=>x.data.rows)).size===6 && moved.filter(n=>n>0).length>=25 && maxStep<12,
        'missing gradual growth in cycle '+i)
      const gaps=cards.slice(1).map((r,j)=>(r.us-cards[j].us)/1000)
      return {cycle:i,firstAckMs:first && (first.us-begin.us)/1000,...stats(shown),
        origin:[x,y],windowSamples:ws.length,windowRects:[...sizes],views:cards.length,
        chars:cards.at(-1)?.data.chars, mismatches:mismatch.length,
        growthSteps:moved.filter(n=>n>0).length,maxStep:round(maxStep),
        gapP95:round(pct(gaps,.95)),gapMax:round(pct(gaps,1)),
        hidden:after && point(after)}
    })
    out.afterHiddenCallbacks=all('hidden_callback').length
    out.surfaces=[...new Set(frames.map(x=>x.data.surface))]
    if(run.scenario==='dx12'){
      check(views.some(x=>x.data.backend==='Dx12') && c.some(x=>x.memory.some(m=>m.dedicated>0||m.shared>0)) &&
        c.some(x=>x.engines.some(e=>e.utilization>0)), 'DX12 positive control failed')
      if(run.hold>=330 && hold) {
        const idle=c.filter(x=>x.wall_ms>=hold)
        const last=idle.findLast(x=>!released(x))
        const firstClear=idle.find(x=>x.wall_ms>(last?.wall_ms??hold)&&released(x))
        out.lastRetainedSeconds=last && (last.wall_ms-hold)/1000
        out.clearSeconds=firstClear && (firstClear.wall_ms-hold)/1000
        out.tail=stats(idle.filter(x=>x.wall_ms>=hold+325000))
        check(firstClear && firstClear.wall_ms<=hold+330000, 'GPU memory or engines retained after 330 s')
      }
    }
  }
  if (['only','auto','warp'].includes(run.scenario)){
    const starts=all('work_start'),ends=all('work_end')
    check(starts.length===(run.scenario==='warp'?2:1) && starts.length===ends.length,'incomplete editor run')
    out.rounds=starts.map((a,i)=>{
      const z=ends[i]
      if(!z)return null
      const rows=between(a.wall_ms,z.wall_ms)
      const active=all('drawn').filter(x=>x.us>=a.us&&x.us<z.us)
      const intervals=active.slice(1).map((r,j)=>(r.us-active[j].us)/1000)
      const offsets=finite(active.map(x=>x.data.scroll_y))
      const ws=rows.flatMap(r=>r.windows)
      const pixels=ws.filter(w=>w.printOk)
      check(active.length>2 && Math.max(...offsets)>0 && active.some(x=>x.data.zoom===1.5),'missing drawn scroll workload')
      check(new Set(ws.map(w=>w.w)).size>=2,'window resize not observed')
      if(run.scenario==='warp'){
        check(views.every(r=>r.data.backend==='Dx12'&&r.data.device==='Cpu'&&r.data.vendor===0x1414) &&
          z.data.backend==='Dx12' && z.data.adapter,'no live DX12 software adapter')
        check(pixels.length>=2 && pixels.every(w=>w.colors>10&&w.light>0&&w.dark>0),'missing or blank WARP pixel sample')
        const next=starts[i+1]?.wall_ms??c.at(-1)?.wall_ms
        check(between(z.wall_ms,next).some(r=>r.windows.length===0),'window did not disappear')
      }
      return {round:i,...stats(rows),...z.data,frames:active.length,fps:round(active.length*1e6/(z.us-a.us)),
        medianMs:round(median(intervals)),p95Ms:round(pct(intervals,.95)),maxMs:round(pct(intervals,1)),
        maxScroll:Math.max(...offsets),focusSeen:ws.some(w=>w.foreground),pixelSamples:pixels.length,
        minColors:pixels.length?Math.min(...pixels.map(w=>w.colors)):null}
    })
    out.confirmedPresents=all('present').filter(x=>x.data.confirmed).length
    out.zoom=[...new Set(all('drawn').map(x=>x.data.zoom))]
  }
  return out
}

if(process.argv[1] && import.meta.url===pathToFileURL(process.argv[1]).href) {
  for(const dir of process.argv.slice(2)){
    const s=summarize(dir)
    writeFileSync(join(dir,'summary.json'),JSON.stringify(s,null,2)+'\n')
    console.log(s.run.profile,s.run.scenario,s.failures.length?s.failures:'OK')
    if(s.failures.length)process.exitCode=1
  }
}
