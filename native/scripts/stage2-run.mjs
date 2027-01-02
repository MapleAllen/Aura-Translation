// Synthetic provider and v2 host. No production profile, account, or user input.
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { mkdirSync, writeFileSync, appendFileSync, readFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { join, resolve } from 'node:path'
import { createInterface } from 'node:readline'
import { setTimeout as delay } from 'node:timers/promises'
import { connect } from '../../packages/host-sdk/index.js'

const [exe, folder, mode, seconds='0', sourcePid, theme='system', language='zh-CN'] = process.argv.slice(2)
const root=resolve(folder)
const editor=mode==='editor'
const input=mode==='input'
const editorCheck=mode==='editor-check'
const manual=mode==='manual'||editor||input
const host=['dsh','eof'].includes(mode)
assert.ok(host||manual||editorCheck||mode==='standalone')
const env={SystemRoot:process.env.SystemRoot,WINDIR:process.env.WINDIR,PATH:join(process.env.SystemRoot,'System32')}
for (const k of ['USERPROFILE','APPDATA','LOCALAPPDATA','TEMP','TMP']) {
  env[k]=join(root,'env',k==='APPDATA'?'AppData/Roaming':k==='LOCALAPPDATA'?'AppData/Local':k==='USERPROFILE'?'.':k)
  mkdirSync(env[k],{recursive:true})
}
const usage={prompt_tokens:7,completion_tokens:2,total_tokens:9}
const calls=[],aborts=[],warnings=[],protocol=[]
let probes=0,active=0,child,server,dispose
const write=(name,value)=>writeFileSync(join(root,name),JSON.stringify(value,null,2))
async function translate({instruction,text},signal,emit){
  assert.ok(instruction?.length)
  const id=calls.length+1
  if(editorCheck)assert.ok(text==='The light moves across the water. 松林上空，夜色泛起绿光。\n'.repeat(440),'unexpected sample')
  else if(!manual) assert.equal(text,`Aura Stage 2 · synthetic ${id}`)
  calls.push(id)
  active++
  try {
    if(mode==='eof') {
      // Simulate the parent losing its write handle mid-stream. Don't try to
      // write another delta to the closed pipe: let child EOF abort this call.
      emit('原生翻译。')
      child.stdin.end()
      await delay(10_000,undefined,{signal})
      assert.fail('Orphaned host call')
    }
    const parts=input ? [...(text.length > 100 ? '松林上空，夜色泛起绿光。一束微光越过山脊，映在湖面上。\n'.repeat(16) : '一束微光越过山脊，映在湖面上。')]
      :editorCheck ? (id===1?Array(90).fill('本机流式译文。\n'.repeat(4)):['重译成功'])
      :manual ? [...`本机回环已收到：${text}`] : Array(id===1?72:id===4?12:120).fill('原生翻译。')
    for(let i=0;i<parts.length;){
      const size=manual?Math.max(1,Math.ceil(parts.length/90)):1
      emit(parts.slice(i,i+size).join(''))
      i+=size
      await delay(manual?25:42,undefined,{signal})
    }
    return {usage}
  } catch(e) {
    if(!signal.aborted)throw e
    aborts.push(id)
  } finally {active--}
}
const args=editor||editorCheck||input?[`--${mode}`]:manual?['--listen']:[`--stage2-fixture=${seconds}`]
if(input){
  assert.ok(['system','light','dark'].includes(theme))
  args.push(`--${theme}`)
  if(language==='en')args.push('--en')
}
if(host)args.unshift('--aura-companion')
else {
  server=createServer(async(req,res)=>{
    if(req.method!=='POST'||req.url!=='/v1/chat/completions'||req.headers.authorization){
      res.writeHead(403).end();return
    }
    const chunks=[]
    let size=0
    for await(const b of req){if((size+=b.length)>262144){res.writeHead(413).end();return} chunks.push(b)}
    let data
    try{data=JSON.parse(Buffer.concat(chunks))}catch{res.writeHead(400).end();return}
    if(!Array.isArray(data?.messages)||typeof data.messages[1]?.content!=='string'||!data.messages[0]?.content){res.writeHead(400).end();return}
    if(editorCheck && data.model!=='local'){res.writeHead(422).end();return}
    const ctl=new AbortController()
    res.on('close',()=>ctl.abort())
    res.writeHead(200,{'Content-Type':'text/event-stream'})
    const frame=value=>res.write(`data: ${JSON.stringify(value)}\n\n`)
    await translate({instruction:data.messages[0].content,text:data.messages[1].content},ctl.signal,content=>frame({choices:[{delta:{content}}]}))
    if(!res.destroyed){frame({choices:[],usage});res.end('data: [DONE]\n\n')}
  })
  server.listen(0,'127.0.0.1')
  await once(server,'listening')
  args.push(`--local-port=${server.address().port}`)
  if(manual&&Number(sourcePid)>0)args.push(`--source-pid=${sourcePid}`)
}
const start=Date.now()
let ready=false, startupError, timer
try {
  child=spawn(resolve(exe),args,{cwd:root,windowsHide:true,stdio:['pipe','pipe','pipe'],env})
  const closed=once(child,'close')
  write('pid.json',{pid:child.pid,start})
  if (manual) {
    timer=setTimeout(()=>{
      startupError=editor||input?'输入窗口启动超时。':'启动超时，托盘或划词监听未就绪。'
      child.kill()
    },30_000)
    // Only surface fixed startup diagnostics. Do not log arbitrary stderr or selections.
    createInterface({input:child.stderr}).on('line',line=>{
      if (line==='AURA_MANUAL_LISTENER_FAILED') startupError='Windows 桌面事件监听初始化失败。'
      if (line.includes('Aura native development shell is already running.')) startupError='已有 Aura 开发版正在运行，请先从其托盘退出。'
      if (line!==(input?'AURA_INPUT_READY':editor?'AURA_EDITOR_READY':'AURA_MANUAL_READY')||ready||startupError)return
      clearTimeout(timer)
      ready=true
      write('ready.json',{pid:child.pid,readyMs:Date.now()-start})
      if(input){
        console.log(`手动输入已就绪（PID ${child.pid}）。Ctrl+Enter 提交，Enter 换行。`)
        console.log('仅使用本机模拟译文，不记录历史或读取选区。关闭输入窗或浮窗即退出试用。')
        return
      }
      if(editor){
        console.log(`双语编辑窗口已就绪（PID ${child.pid}）。Ctrl+Enter 提交，Ctrl+S 保存草稿，Ctrl+H 查看历史。`)
        console.log('仅在本机回显；草稿和历史仅保留到本次退出。关闭窗口后从托盘重开，结束时从托盘退出。')
        return
      }
      console.log(`划词监听已就绪（PID ${child.pid}）${Number(sourcePid)>0?`，仅监听来源 PID ${sourcePid}`:''}。`)
      console.log('请保留此终端，在记事本中拖选非敏感示例文字，松开鼠标后点击图标。仅在本机回显，不保存历史。结束时从托盘退出。')
    })
  } else {
    timer=setTimeout(()=>child.kill(),(Number(seconds)+35)*1000)
    child.stderr.on('data',b=>appendFileSync(join(root,'telemetry.log'),b))
  }
  if(host){
    child.stdout.on('data',b=>protocol.push(b))
    dispose=connect(child,{id:'dsh',probe:async()=>{probes++},translate},code=>warnings.push(code))
  }
  const exit=await closed
  clearTimeout(timer)
  await dispose?.()
  const frames=Buffer.concat(protocol).toString().trim().split(/\r?\n/).filter(Boolean).map(JSON.parse)
  if(manual&&!ready)startupError??=`Aura 在${editor||input?'输入窗口':'划词监听'}就绪前退出（${exit[0]??exit[1]}）。`
  write('result.json',{exit,calls,aborts,active,probes,warnings,frames:frames.map(({type,id})=>({type,id})),elapsed:Date.now()-start,...(manual?{ready,startupError}:{})})
  if(startupError){
    console.error(startupError)
    process.exitCode=1
  } else assert.deepEqual(exit,[0,null])
  assert.deepEqual(warnings,[])
  assert.equal(active,0)
  if(host){
    assert.deepEqual(frames[0],{type:'ready',protocol:2,host:'dsh'})
    assert.equal(probes,1)
  }
  if(editorCheck){
    const log=readFileSync(join(root,'telemetry.log'),'utf8')
    // A covered window can defer all 120 acknowledgements until teardown.
    // Keep the full trace in the run directory instead of printing it twice.
    assert.ok(log.includes(' ack '),'No editor presentation. Keep the test window visible on an active desktop; see telemetry.log.')
    assert.ok(!log.includes(' error '),'Editor workload reported errors; see telemetry.log.')
    assert.ok(log.includes(' restored 2'),'Editor did not restore the saved draft and window; see telemetry.log.')
    assert.deepEqual(calls,[1,2])
    assert.deepEqual(aborts,[])
  }else if(!manual){
    assert.deepEqual(calls,mode==='eof'?[1]:[1,2,3,4])
    assert.deepEqual(aborts,mode==='eof'?[1]:[2,3])
  }
} finally {
  clearTimeout(timer)
  server?.close()
  server?.closeAllConnections()
  if(child && child.exitCode===null && !child.signalCode)child.kill()
}
