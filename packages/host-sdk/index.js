import { spawn } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'

// Never inherit host secrets, API keys, Node options or WebView command-line overrides.
function windowsEnvironment() {
  const env = {}
  for (const key of ['SystemRoot', 'WINDIR', 'USERPROFILE', 'LOCALAPPDATA', 'APPDATA',
    'TEMP', 'TMP', 'ProgramFiles', 'ProgramFiles(x86)', 'ProgramW6432', 'ProgramData']) {
    if (process.env[key]) env[key] = process.env[key]
  }
  env.PATH = join(env.SystemRoot, 'System32')
  return env
}

/** Start only the native component shipped alongside this plugin. */
export function startCompanion(entryURL, adapter, warn) {
  if (!/^[a-z][a-z0-9-]{0,31}$/.test(adapter.id) || typeof adapter.id !== "string" ||
      typeof adapter.probe !== "function" || typeof adapter.translate !== "function") {
    throw new TypeError("Invalid Aura host adapter.")
  }
  if (process.platform !== 'win32' || !['x64', 'arm64'].includes(process.arch)) {
    throw new Error('Aura Translation requires Windows x64 or ARM64.')
  }
  const folder = dirname(fileURLToPath(entryURL))
  const executable = join(folder, 'native', 'win32-' + process.arch, 'aura-' + adapter.id + '.exe')
  const child = spawn(executable, ['--aura-companion'], {
    cwd: dirname(executable), env: windowsEnvironment(), windowsHide: true,
    shell: false, stdio: ['pipe', 'pipe', 'ignore'],
  })
  return connect(child, adapter, warn)
}

const protocol = 2
const errorCodes = new Set(['account', 'model', 'limit', 'timeout', 'response', 'request', 'busy'])

// This is the complete interface to the bundled native child. No network
// listener, executable override, chat completion endpoint or credential channel.
export class Failure extends Error {}

const maxFrame = 2 * 1024 * 1024
const maxCalls = 4
const timeoutMs = 180_000

/**
 * @typedef {object} HostAdapter
 * @property {string} id
 * @property {(signal: AbortSignal) => Promise<void>} probe Only inspect availability.
 * @property {(input: {instruction: string, text: string}, signal: AbortSignal, emit: (text: string) => void) => Promise<{usage?: object}>} translate
 */

/** @param {HostAdapter} adapter */
export function connect(child, adapter, warn) {
  const active = new Map()
  let pending = Buffer.alloc(0)
  let ready = false
  let closed = false
  let killTimer
  const startup = setTimeout(() => stop('startup'), 30_000)
  const exited = new Promise(resolve => {
    child.once('close', () => {
      clearTimeout(killTimer)
      stop(ready ? undefined : 'startup')
      resolve()
    })
  })

  function stop(reason, graceful = false) {
    if (closed) return
    closed = true
    clearTimeout(startup)
    if (reason) warn(reason)
    for (const call of active.values()) call.abort()
    active.clear()
    pending = Buffer.alloc(0)
    // Request exit explicitly. EOF still handles an unexpected host crash.
    if (!child.stdin.destroyed) {
      child.stdin.end(graceful && ready && child.stdin.writable ? '{"type":"shutdown"}\n' : undefined)
    }
    if (child.pid && child.exitCode === null && !child.signalCode) {
      killTimer = setTimeout(() => child.kill(), 3000)
      killTimer.unref()
    }
  }

  function send(message) {
    if (closed) return
    if (!child.stdin.writable || child.stdin.writableLength > maxFrame) return stop('pipe')
    child.stdin.write(JSON.stringify(message) + '\n')
  }

  async function dispatch(request) {
    const { id } = request
    if (active.size >= maxCalls) return send({ type: 'error', id, code: 'busy' })
    const call = new AbortController()
    active.set(id, call)
    const current = () => active.get(id) === call
    const timer = setTimeout(() => {
      if (!current()) return
      active.delete(id)
      call.abort()
      send({ type: 'error', id, code: 'timeout' })
    }, timeoutMs)
    timer.unref()
    call.signal.addEventListener('abort', () => clearTimeout(timer), { once: true })
    try {
      if (request.type === 'probe') {
        await adapter.probe(call.signal)
        if (current()) send({ type: 'done', id })
        return
      }
      const { text, instruction } = request
      const result = await adapter.translate({ text, instruction }, call.signal, text => {
        // A block-end may carry a complete translation. Bound JSON escaping
        // overhead and avoid breaking a surrogate pair between two frames.
        for (let start = 0; current() && start < text.length;) {
          let end = Math.min(start + 32768, text.length)
          if (end < text.length && /[\uD800-\uDBFF]/u.test(text[end - 1])) end--
          send({ type: 'delta', id, text: text.slice(start, end) })
          start = end
        }
      })
      const usage = result?.usage
      const counts = ['prompt_tokens', 'completion_tokens', 'total_tokens']
      const valid = usage && counts.every(k => Number.isSafeInteger(usage[k]) && usage[k] >= 0)
      if (current()) send({ type: 'done', id, usage: valid ? Object.fromEntries(counts.map(k => [k, usage[k]])) : undefined })
    } catch (error) {
      // Errors from providers can contain submitted text or authentication data.
      const code = error instanceof Failure && errorCodes.has(error.message) ? error.message : 'request'
      if (current()) send({ type: 'error', id, code })
    } finally {
      clearTimeout(timer)
      if (current()) active.delete(id)
    }
  }

  function receive(line) {
    let msg
    try { msg = JSON.parse(line.toString('utf8')) } catch { return stop('protocol') }
    if (!ready) {
      if (msg?.type === 'unavailable' && msg.protocol === protocol && msg.host === adapter.id &&
          msg.code === 'webview' && Object.keys(msg).length === 4) return stop('webview')
      if (msg?.type !== 'ready' || msg.protocol !== protocol || msg.host !== adapter.id || Object.keys(msg).length !== 3) return stop('protocol')
      clearTimeout(startup)
      ready = true
      return
    }
    const id = msg?.id
    if (!Number.isSafeInteger(id) || id < 1 || id > 0xffffffff) return stop('protocol')
    if (Object.keys(msg).length !== (msg.type === 'translate' ? 4 : 2)) return stop('protocol')
    if (msg.type === 'cancel') {
      const call = active.get(id)
      active.delete(id)
      call?.abort()
      return
    }
    if (active.has(id)) return stop('protocol')
    if (msg.type === 'translate') {
      if (typeof msg.text !== 'string' || !msg.text.trim() ||
          typeof msg.instruction !== 'string' || !msg.instruction.trim()) {
        return send({ type: 'error', id, code: 'request' })
      }
    } else if (msg.type !== 'probe') {
      return stop('protocol')
    }
    void dispatch(msg)
  }

  child.on('error', () => stop('startup'))
  child.stdin.on('error', () => stop('pipe'))
  child.stdout.on('error', () => stop('pipe'))
  child.stdout.on('end', () => stop(ready ? undefined : 'startup'))
  child.stdout.on('data', chunk => {
    if (closed) return
    pending = Buffer.concat([pending, chunk])
    while (!closed) {
      const newline = pending.indexOf(10)
      if (newline === -1) {
        if (pending.length > maxFrame) stop('protocol')
        break
      }
      if (newline > maxFrame) return stop('protocol')
      const line = pending.subarray(0, newline)
      pending = pending.subarray(newline + 1)
      receive(line)
    }
  })
  send({ type: 'hello', protocol, host: adapter.id })
  return async () => {
    stop(undefined, true)
    await exited
  }
}
