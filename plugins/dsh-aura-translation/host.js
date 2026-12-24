// This is the complete interface to the bundled native child. No network
// listener, executable override, chat completion endpoint or credential channel.
export class Failure extends Error {}

const maxFrame = 2 * 1024 * 1024
const maxCalls = 4
const timeoutMs = 180_000

export function connect(child, run, warn) {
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

  function stop(reason) {
    if (closed) return
    closed = true
    clearTimeout(startup)
    if (reason) warn(reason)
    for (const call of active.values()) call.abort()
    active.clear()
    pending = Buffer.alloc(0)
    if (!child.stdin.destroyed) child.stdin.end()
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
      const result = await run(request, call.signal, text => {
        // A block-end may carry a complete translation. Bound JSON escaping
        // overhead and avoid breaking a surrogate pair between two frames.
        for (let start = 0; current() && start < text.length;) {
          let end = Math.min(start + 32768, text.length)
          if (end < text.length && /[\uD800-\uDBFF]/u.test(text[end - 1])) end--
          send({ type: 'delta', id, text: text.slice(start, end) })
          start = end
        }
      })
      if (current()) send({ type: 'done', id, usage: result.usage })
    } catch (error) {
      // Errors from providers can contain submitted text or authentication data.
      const code = error instanceof Failure ? error.message :
        error?.code === 'ACCOUNT_SIGN_IN_REQUIRED' ? 'account' : 'request'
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
      if (msg?.type !== 'ready' || msg.protocol !== 1) return stop('protocol')
      clearTimeout(startup)
      ready = true
      return
    }
    const id = msg?.id
    if (!Number.isSafeInteger(id) || id < 1) return stop('protocol')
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
  send({ type: 'hello', protocol: 1 })
  return async () => {
    stop()
    await exited
  }
}
