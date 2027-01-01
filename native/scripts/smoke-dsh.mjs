// Launch the actual SDK fixture (no Harness, network, real profile or account).
import assert from 'node:assert/strict'
import childProcess, { execFileSync } from 'node:child_process'
import { once } from 'node:events'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { mock } from 'node:test'
import { syncBuiltinESMExports } from 'node:module'
import { join, resolve, relative } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { setTimeout as delay } from 'node:timers/promises'
import { startCompanion } from '../../packages/host-sdk/index.js'
import { binaryDigest } from '../../packages/host-sdk/native.js'

const business=process.argv.includes('--stage2')
const base = fileURLToPath(new URL(business?'../../artifacts/rune-stage2/':'../../artifacts/rune-spike/', import.meta.url))
const exe = resolve(process.argv[2] ?? join(base, '0b-static', 'B', 'aura-spike.exe'))
const output = resolve(process.argv[3] ?? join(base, '0b-runs', 'dsh-' + Date.now()))
assert.equal(process.platform, 'win32')
assert.equal(process.arch, 'x64')
assert.ok(relative(base, output) && !relative(base, output).startsWith('..'))
mkdirSync(output, { recursive: true })
const bytes = readFileSync(exe)
const sha256 = binaryDigest(bytes, 'x64')
const main = { name: 'aura-spike-test', version: '0.0.0', os: ['win32'], cpu: ['x64'] }
const system32 = join(process.env.SystemRoot, 'System32')
const sid = execFileSync(join(system32, 'whoami.exe'), ['/user', '/fo', 'csv', '/nh'], { windowsHide: true })
  .toString().match(/S-1-[0-9-]+/i)?.[0]
assert.ok(sid)
const acl = args => execFileSync(join(system32, 'icacls.exe'), args, { windowsHide: true })
const inspect = (pid, scan) => {
  assert.ok(Number.isSafeInteger(pid) && pid > 0)
  const command = scan === 'modules'
    ? '$ErrorActionPreference="Stop"; (Get-Process -Id ' + pid +
      ').Modules.ModuleName | Where-Object { $_ -match "^(d3d12(core)?|dxgi|msedgewebview2|webview2loader|vcruntime140)\.dll$" }'
    : '$ErrorActionPreference="Stop"; (Get-CimInstance Win32_Process -Filter "ParentProcessId = ' +
      pid + '").ProcessId'
  return execFileSync(join(system32, 'WindowsPowerShell', 'v1.0', 'powershell.exe'),
    ['-NoProfile', '-NonInteractive', '-Command', command], { windowsHide: true, timeout: 12000 })
    .toString().trim().toLowerCase().split(/\s+/).filter(Boolean)
}
const writeJson = (path, obj) => writeFileSync(path, JSON.stringify(obj, null, 2) + '\n')
const readLog = path => existsSync(path) ? readFileSync(path, 'utf8').split('\n').slice(0, -1).map(JSON.parse) : []

async function exercise(blocked) {
  const root = join(output, blocked ? 'denied' : 'empty')
  mkdirSync(root) // A fresh per-run tree. Never edit ACLs on an existing profile.
  const dir = join(root, 'native', 'win32-x64')
  const native = join(dir, 'aura-dsh.exe')
  mkdirSync(dir, { recursive: true })
  writeFileSync(native, bytes, { flag: 'wx' })
  if (!business) writeFileSync(join(dir, 'probe.fixture'), 'aura-spike-v2')
  writeJson(join(root, 'package.json'), main)
  writeJson(join(root, 'native.json'), {
    host: 'dsh', layout: 'bundled', targets: { x64: { ...main, cpu: 'x64', os: 'win32', sha256 } },
  })
  const home = join(root, 'home')
  const isolated = {
    USERPROFILE: home, LOCALAPPDATA: join(home, business?'AppData/Local':'Local'), APPDATA: join(home, business?'AppData/Roaming':'Roaming'),
    TEMP: join(home, 'Temp'), TMP: join(home, 'Temp'), AURA_SPIKE_NOT_FOR_CHILD: 'filtered',
  }
  for (const key of ['APPDATA', 'TEMP', 'LOCALAPPDATA']) mkdirSync(isolated[key], { recursive: true })
  const cache = join(isolated.LOCALAPPDATA, 'AuraSpike', 'Cache')
  mkdirSync(cache, { recursive: true })
  const trace = join(dir, 'telemetry.jsonl')
  const warn = []
  const chunks = []
  let child, closed, dispose, calls = 0, denied = false
  const diag = { blocked, sha256, warn }
  try {
    if (blocked) {
      // Cover the entire fresh LOCALAPPDATA tree, not just our own canary.
      // TEMP/TMP remain usable and the actual Windows profile is untouched.
      acl([isolated.LOCALAPPDATA, '/deny', '*' + sid + ':(OI)(CI)(WD,AD)'])
      denied = true
      const deniedWrite = err => ['EACCES', 'EPERM'].includes(err.code)
      assert.throws(() => mkdirSync(join(isolated.LOCALAPPDATA, 'D3DSCache')), deniedWrite)
      assert.throws(() => writeFileSync(join(isolated.LOCALAPPDATA, 'denied-test'), 'test', { flag: 'wx' }), deniedWrite)
      diag.localAppDataCreationDenied = true
    }
    const before = { ...process.env }
    Object.assign(process.env, isolated)
    const spawn = childProcess.spawn
    const wrapped = mock.method(childProcess, 'spawn', (file, args, options) => {
      assert.equal(file, native)
      assert.deepEqual(args, ['--aura-companion'])
      assert.deepEqual(options.stdio, ['pipe','pipe','ignore'])
      assert.equal(options.env.PATH, system32)
      assert.equal(options.env.AURA_SPIKE_NOT_FOR_CHILD, undefined)
      diag.keys = Object.keys(options.env).sort()
      diag.path = options.env.PATH
      // Assert the SDK arguments above, then isolate the lifecycle test. Windows
      // known folders ignore APPDATA overrides; never open a user's live profile.
      child = spawn(file, business ? [...args, '--stage2-idle'] : args, options)
      diag.pid = child.pid
      closed = once(child, 'close')
      child.stdout.on('data', data => chunks.push(data))
      return child
    })
    syncBuiltinESMExports()
    try {
      const forbidden = () => { calls++; throw new Error('No provider access in 0B') }
      dispose = startCompanion(pathToFileURL(join(root, 'index.js')).href,
        { id: 'dsh', probe: forbidden, translate: forbidden }, code => warn.push(code))
    } finally {
      wrapped.mock.restore()
      syncBuiltinESMExports()
      for (const key in isolated) {
        if (before[key] === undefined) delete process.env[key]
        else process.env[key] = before[key]
      }
    }
    const start = Date.now()
    if (business) {
      while (Date.now()-start<10000 && child.exitCode===null && !Buffer.concat(chunks).includes(10)) await delay(25)
      assert.ok(Buffer.concat(chunks).includes(10),'Missing ready')
      diag.readyMs=Date.now()-start
      diag.modules=inspect(child.pid,'modules')
      assert.ok(!diag.modules.some(m=>/webview|d3d12|vcruntime140/.test(m)))
    } else {
    while (Date.now() - start < 25_000 && child.exitCode === null) {
      const events = readLog(trace)
      if (events.some(e => e.event === 'window_ready') && events.some(e => e.event === 'drawn')) break
      await delay(80)
    }
    const events = readLog(trace)
    diag.firstFrame = events.find(e => e.event === 'drawn')?.us
    diag.environment = events.find(e => e.event === 'environment')?.data
    diag.renderer = events.find(e => e.event === 'view' && e.data.adapter)?.data
    assert.ok(diag.firstFrame && events.some(e => e.event === 'window_ready'), 'No live frame')
    assert.equal(diag.renderer?.backend, 'Dx12')
    diag.modules = inspect(child.pid, 'modules')
    assert.ok(diag.modules.includes('dxgi.dll') && diag.modules.includes('d3d12.dll'))
    assert.ok(!diag.modules.some(m => m.includes('webview')))
    assert.equal(diag.environment?.system32_only, true)
    assert.equal(diag.environment?.sentinel_leaked, false)
    assert.equal(diag.environment?.cache_write, !blocked)
    if (blocked) assert.equal(diag.environment.os_error, 5, 'Expected access denied')
    }
    if (blocked) child.stdin.end() // Host disappears without a shutdown message.
    else await dispose()
    let limit
    try {
      const timeout = new Promise((_, fail) => {
        limit = setTimeout(() => fail(new Error('Companion did not stop')), 7000)
      })
      diag.exit = await Promise.race([closed, timeout])
    } finally { clearTimeout(limit) }
    assert.deepEqual(diag.exit, [0, null])
    diag.remainingChildren = inspect(child.pid, 'children')
    assert.deepEqual(diag.remainingChildren, [])
    const stream = Buffer.concat(chunks)
    diag.stdoutBytes = stream.length
    assert.match(stream.toString('utf8'), /^\{[^\r\n]+\}\r?\n$/)
    assert.deepEqual(JSON.parse(stream.toString('utf8')), { type: 'ready', host: 'dsh', protocol: 2 })
    if (!business) {
    const final = readLog(trace)
    diag.stop = final.find(e => e.event === 'host_end')?.data.reason
    assert.equal(diag.stop, blocked ? 'eof' : 'shutdown')
    assert.equal(final.some(e => e.event === 'failure'), false)
    }
    assert.deepEqual(warn, [])
    assert.equal(calls, 0)
    diag.ok = true
  } catch (e) {
    diag.error = e.message
    throw e
  } finally {
    if (child && child.exitCode === null && !child.signalCode) {
      if (dispose) await dispose()
      else child.kill()
      await closed
    }
    if (denied) {
      acl([isolated.LOCALAPPDATA, '/remove:d', '*' + sid])
      writeFileSync(join(cache, 'write-after-restore'), 'test', { flag: 'wx' })
      diag.restored = true
    }
    diag.calls = calls
    diag.closed = !!child && child.exitCode !== null
    writeFileSync(join(root, 'stdout.bin'), Buffer.concat(chunks))
    writeJson(join(root, 'result.json'), diag)
  }
  return diag
}
let failed = false
for (const blocked of process.argv.includes('--denied-only') ? [true] : [false, true]) {
  try { console.log(JSON.stringify(await exercise(blocked))) }
  catch (e) { failed = true; console.error(e) }
}
if (failed) process.exitCode = 1
