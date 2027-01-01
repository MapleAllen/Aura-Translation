import assert from 'node:assert/strict'
import {readFileSync,writeFileSync} from 'node:fs'
import {join} from 'node:path'
const dir=process.argv[2]
const read=name=>readFileSync(join(dir,name),'utf8').trim()
const log=read('telemetry.log').split(/\r?\n/).filter(line=>line.startsWith('AURA ')).map(line=>{
  const [,ms,us,event,value]=line.split(' ')
  return {ms:+ms,us:+us,event,value:+value}
})
const all=type=>log.filter(t=>t.event===type)
const first=type=>all(type)[0]
const counters=read('counters.jsonl').split(/\r?\n/).map(JSON.parse)
const {pid,start}=JSON.parse(read('pid.json'))
assert.ok(counters.length>10&&counters.every(c=>c.pid===pid&&c.memoryInstanceCount>0&&c.engineInstanceCount>0))
assert.ok(counters.some(c=>c.windows.length))
assert.equal(all('edit').length,120)
assert.equal(all('restored').length,1)
// Rune's Windows CPU renderer has no scanout clock. Count completed draws
// only; do not infer presentation or input-to-photon times.
assert.ok(first('cpu_view')&&first('draw'))
assert.equal(all('error').length,0)
const moves=all('edit')
const acknowledgements=all('ack').map(a=>(a.us-moves[a.value].us)/1000).sort((a,b)=>a-b)
assert.equal(new Set(all('ack').map(a=>a.value)).size,120)
const positioned=counters.filter(c=>c.wall_ms>first('resize').ms&&c.wall_ms<first('close').ms).flatMap(c=>c.windows).at(-1)
const restored=counters.filter(c=>c.wall_ms>first('close').ms+700).flatMap(c=>c.windows).at(-1)
assert.ok(positioned?.pinned && restored?.pinned)
assert.ok(counters.some(c=>c.wall_ms>first('close').ms && !c.windows.length))
for(const field of ['x','y','w','h'])assert.ok(Math.abs(positioned[field]-restored[field])<=2,`placement ${field}`)
const active=all('draw').filter(t=>t.us>=first('submit').us&&t.us<=first('edited').us)
const intervals=active.slice(1).map((v,i)=>(v.us-active[i].us)/1000).sort((a,b)=>a-b)
assert.ok(intervals.length>=10,'No sustained drawing; keep the benchmark window visible')
assert.ok(all('ack').every(a=>a.us<first('replay').us),'Updates were deferred until the workload ended')
const peak=rows=>({
  workingSetPrivate:Math.max(...rows.map(c=>c.workingSetPrivate)),
  privateBytes:Math.max(...rows.map(c=>c.privateBytes)),
  cpuCorePct:Math.max(...rows.map(c=>c.cpuCorePct??0)),
})
const during=counters.filter(c=>c.wall_ms>=first('submit').ms&&c.wall_ms<=first('edited').ms)
assert.ok(during.length>=3)
const result={
  pid,renderer:'Cpu',characters:first('long').value,
  firstDrawMs:first('draw').ms-start,samples:counters.length,
  scrollUpdates:all('edit').length,insertions:all('edit').filter(x=>x.value%10===0).length,editScrollMs:(first('edited').us-first('submit').us)/1000,
  scrollOffsetMax:Math.max(...all('draw').map(d=>d.value)),
  restored:{x:restored.x,y:restored.y,w:restored.w,h:restored.h,dpi:restored.dpi,pinned:restored.pinned},
  updateToAckMs:{count:acknowledgements.length,p50:acknowledgements[60],p95:acknowledgements[114]},
  drawIntervalsMs:{count:intervals.length,p50:intervals[Math.floor(intervals.length*.5)],p95:intervals[Math.floor(intervals.length*.95)]},
  editingPeak:peak(during),wholePeak:peak(counters),
  gpuActivity:counters.some(c=>c.memory.some(m=>m.dedicated||m.shared)||c.engines.some(e=>e.running100ns||e.utilization)),
}
writeFileSync(join(dir,'summary.json'),JSON.stringify(result,null,2)+'\n')
console.log(result)
assert.ok(result.scrollOffsetMax>100)
assert.equal(result.gpuActivity,false)
