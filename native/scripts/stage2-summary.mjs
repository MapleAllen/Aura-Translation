import assert from 'node:assert/strict'
import { readFileSync,writeFileSync } from 'node:fs'
import { join } from 'node:path'

const [root,hold]=process.argv.slice(2)
const round=n=>Math.round(n*1000)/1000
const sum=xs=>xs.reduce((a,b)=>a+b,0)
const quantile=(xs,q)=>xs.slice().sort((a,b)=>a-b)[Math.floor((xs.length-1)*q)]
const distribution=xs=>({count:xs.length,p50:quantile(xs,.5),p95:quantile(xs,.95)})
const summary={}
for (const name of ['standalone','dsh']) {
  const load=file=>readFileSync(join(root,name,file),'utf8').trim()
  const run=JSON.parse(load('result.json'))
  const {pid,start}=JSON.parse(load('pid.json'))
  const rows=load('counters.jsonl').split(/\r?\n/).map(JSON.parse)
  const events=load('telemetry.log').split(/\r?\n/).filter(x=>x.startsWith('AURA ')).map(line=>{
    const [,wall,us,phase,id]=line.split(' ')
    return {wall:+wall,us:+us,phase,id:+id}
  })
  const all=(phase,id)=>events.filter(e=>e.phase===phase&&(id===undefined||e.id===id))
  const first=(phase,id)=>all(phase,id)[0]
  assert.deepEqual(run.exit,[0,null])
  assert.deepEqual(run.calls,[1,2,3,4])
  assert.deepEqual(run.aborts,[2,3])
  assert.deepEqual(all('error'),[])
  assert.deepEqual(all('done').map(e=>e.id),[1,4])
  assert.equal(all('ready').length,1)
  assert.ok(rows.length>15&&rows.every(x=>x.pid===pid&&x.memoryInstanceCount>0&&x.engineInstanceCount>0))
  const submitted=first('submit',1), hidden=first('hidden')
  const chunks=all('chunk',1), views=all('cpu_view',1), frames=all('present',1)
  const firstStream={deltas:chunks.length,cpuViews:views.length,acknowledgements:frames.length}
  // This workload schedules 72 deltas and one final state update. Reject a
  // coalesced or skipped run before comparing its cost to a complete stream.
  assert.ok(firstStream.deltas===72 && frames.length===73 && !all('skipped',1).length &&
    frames.at(-1).us>=first('done',1).us, `Incomplete first stream for ${name}`)
  // Multiple callbacks can acknowledge the same draw. Require each update to
  // have a new view before its own callback, even if the next delta is queued.
  const updates=[...chunks,first('done',1)]
  for (const [i,frame] of frames.entries()) {
    const previous=frames[i-1]??submitted
    assert.ok(views.some(v=>v.us>previous.us && v.us>=updates[i].us && v.us<=frame.us),
      `Missing distinct view for ${name} update ${i+1}`)
  }
  // Separate delivery cadence from the UI's response to each delta. The first
  // delta opens the window. The final done callback is not another delta.
  const latency=chunks.map((chunk,i)=>(frames[i].us-chunk.us)/1000)
  firstStream.deltaSpanMs=(chunks.at(-1).us-chunks[0].us)/1000
  firstStream.firstDeltaToPresentMs=latency[0]
  firstStream.subsequentDeltaToPresentMs=distribution(latency.slice(1))
  const intervals=frames.slice(1).map((v,i)=>(v.us-frames[i].us)/1000)
  const point=r=>({
    atMs:r.wall_ms-start,privateWS:r.workingSetPrivate,commit:r.privateBytes,
    cpuCorePct:r.cpuCorePct==null?null:round(r.cpuCorePct),
    gpuDedicated:sum(r.memory.map(d=>d.dedicated)),gpuShared:sum(r.memory.map(d=>d.shared)),
    enginePct:sum(r.engines.map(d=>d.utilization??0)),engineRunning100ns:sum(r.engines.map(e=>e.running100ns))
  })
  const peak=sample=>{
    assert.ok(sample.length)
    const points=sample.map(point)
    return Object.fromEntries(['privateWS','commit','cpuCorePct','gpuDedicated','gpuShared','enginePct','engineRunning100ns']
      .map(k=>[k,Math.max(...points.map(p=>p[k]??0))]))
  }
  const closest=wall=>{
    const row=rows.reduce((a,b)=>Math.abs(a.wall_ms-wall)<Math.abs(b.wall_ms-wall)?a:b)
    assert.ok(Math.abs(row.wall_ms-wall)<1400)
    return point(row)
  }
  const between=(a,b)=>rows.filter(x=>x.wall_ms>=a.wall&&x.wall_ms<b.wall)
  const cold=between(first('ready'),submitted)
  const streaming=between(submitted,first('done',1))
  assert.ok(cold.length>1&&cold.every(x=>!x.windows.length))
  assert.ok(streaming.some(x=>x.windows.some(w=>w.noActivate&&!w.foreground)))
  // Enclose the first translation and its final presentation in two complete
  // samples. No other translation runs in this interval. Keep old logs usable.
  if (rows.some(r=>r.processCycles!=null)) {
    const before=cold.at(-1)
    const after=rows.find(r=>r.wall_ms>Math.max(first('done',1).wall,frames.at(-1).wall))
    assert.ok(after && after.wall_ms<first('submit',2).wall, 'No CPU sample before replacement')
    assert.ok(Number.isSafeInteger(before.processCycles)&&Number.isSafeInteger(after.processCycles))
    firstStream.processCycles=after.processCycles-before.processCycles
    firstStream.sampleMs=after.wall_ms-before.wall_ms
    assert.ok(firstStream.processCycles>0 && firstStream.sampleMs>0)
  }
  const idle={}
  for(const s of [5,30,60,330]) if(+hold>=s)idle[s]=closest(hidden.wall+s*1000)
  const whole=peak(rows)
  const out=summary[name]={
    ...JSON.parse(load('size.json')),pid,samples:rows.length,renderer:'Cpu',
    readyMs:first('ready').wall-start,cold:point(cold.at(-1)),
    firstTokenMs:(first('chunk',1).us-submitted.us)/1000,
    firstPresentMs:(frames[0].us-submitted.us)/1000,
    firstDoneMs:(first('done',1).us-submitted.us)/1000,
    firstStream,
    updatePresentIntervalsMs:distribution(intervals),
    streamingPeak:peak(streaming),cancelAndReplacePeak:peak(between(first('submit',2),hidden)),
    wholePeak:whole,afterHide:idle,children:[...new Set(rows.flatMap(x=>x.tree))].filter(x=>x!==pid)
  }
  console.log(JSON.stringify(out))
  assert.deepEqual(out.children,[])
}
writeFileSync(join(root,'summary.json'),JSON.stringify(summary,null,2)+'\n')
for(const {wholePeak:p} of Object.values(summary)) assert.equal(p.gpuShared+p.gpuDedicated+p.engineRunning100ns+p.enginePct,0)
