import assert from 'node:assert/strict'
import { EventEmitter } from 'node:events'
import { PassThrough } from 'node:stream'
import { setImmediate as tick } from 'node:timers/promises'
import test from 'node:test'
import { connect, Failure, startCompanion } from '@aura/host-sdk'

function mockChild(run, ready = { type: 'ready', protocol: 2, host: 'fixture' }) {
  const child = Object.assign(new EventEmitter(), { stdin: new PassThrough(), stdout: new PassThrough() })
  const replies = []
  const warnings = []
  child.stdin.on('data', bytes => replies.push(JSON.parse(bytes.toString())))
  child.stdin.on('finish', () => child.emit('close'))
  const dispose = connect(child, {
    id: 'fixture',
    probe: signal => run({ type: 'probe' }, signal),
    translate: (input, signal, emit) => run({ type: 'translate', ...input }, signal, emit),
  }, code => warnings.push(code))
  assert.deepEqual(replies.shift(), { type: 'hello', protocol: 2, host: 'fixture' })
  const write = msg => child.stdout.write(JSON.stringify(msg) + '\n')
  write(ready)
  return { child, replies, warnings, dispose, write }
}

test('split Unicode frames, a no-charge probe and streamed output preserve request identity', async () => {
  const { child, replies, dispose } = mockChild(async (msg, signal, emit) => {
    assert.equal(signal.aborted, false)
    if (msg.type === 'probe') return {}
    assert.equal(msg.text, '🐱\nCat')
    emit('小')
    emit('猫')
    return { usage: { prompt_tokens: 4, completion_tokens: 2, total_tokens: 6 } }
  })
  const bytes = Buffer.from('{"type":"probe","id":1}\n{"type":"translate","id":2,"instruction":"词典","text":"🐱\\nCat"}\n')
  const middle = bytes.indexOf('🐱') + 1
  child.stdout.write(bytes.subarray(0, middle))
  child.stdout.write(bytes.subarray(middle))
  await tick()
  assert.deepEqual(replies.filter(row => row.id === 1), [{ type: 'done', id: 1 }])
  assert.deepEqual(replies.filter(row => row.id === 2), [
    { type: 'delta', id: 2, text: '小' }, { type: 'delta', id: 2, text: '猫' },
    { type: 'done', id: 2, usage: { prompt_tokens: 4, completion_tokens: 2, total_tokens: 6 } },
  ])
  await dispose()
})

test('cancel, overload and shutdown stop work without delivering stale chunks', async () => {
  const signals = []
  const { replies, write, dispose } = mockChild(async (_, signal, emit) => {
    signals.push(signal)
    await new Promise(resolve => signal.addEventListener('abort', resolve, { once: true }))
    emit('abandoned')
    return {}
  })
  for (let id = 1; id <= 5; id++) write({ type: 'translate', id, instruction: 'Translate', text: 'words' })
  write({ type: 'cancel', id: 1 })
  assert.equal(signals[0].aborted, true)
  assert.equal(signals[1].aborted, false)
  await dispose()
  assert.ok(signals.every(signal => signal.aborted))
  assert.deepEqual(replies, [{ id: 5, type: 'error', code: 'busy' }, { type: 'shutdown' }])
})

test('disposal requests graceful shutdown once and missing WebView2 fails before requests', async () => {
  const session = mockChild(assert.fail)
  await Promise.all([session.dispose(), session.dispose()])
  assert.deepEqual(session.replies, [{ type: 'shutdown' }])
  const unavailable = mockChild(assert.fail, { type: 'unavailable', protocol: 2, host: 'fixture', code: 'webview' })
  await unavailable.dispose()
  assert.deepEqual(unavailable.warnings, ['webview'])
  assert.deepEqual(unavailable.replies, [])
})

test('remote errors stay private and unsupported IPC closes the connection', async () => {
  const { replies, write, warnings, dispose } = mockChild(async () => {
    throw new Error('sensitive text from provider')
  })
  write({ type: 'probe', id: 3 })
  await tick()
  assert.deepEqual(replies, [{ id: 3, type: 'error', code: 'request' }])
  write({ type: 'chat/completions', id: 4 })
  assert.deepEqual(warnings, ['protocol'])
  await dispose()
})

test('a different adapter, unexpected version or caller-supplied routing never dispatches', async () => {
  for (const ready of [
    { type: 'ready', protocol: 2, host: 'unknown' },
    { type: 'ready', protocol: 1, host: 'fixture' },
    { type: 'ready', protocol: 2, host: 'fixture', endpoint: 'other' },
    undefined,
  ]) {
    let calls = 0
    const { replies, write, warnings, dispose } = mockChild(async () => { calls++ }, ready)
    write({ id: 1, type: 'translate', text: 'word', instruction: 'translate', model: 'override' })
    await dispose()
    assert.equal(calls, 0)
    assert.deepEqual(replies, [])
    assert.deepEqual(warnings, ['protocol'])
  }
  assert.throws(() => startCompanion(import.meta.url, { id: '../other', probe() {}, translate() {} }, assert.fail),
    /Invalid Aura host adapter/)
})

test('only fixed failures and three numeric usage fields cross the pipe', async () => {
  const { write, replies, dispose } = mockChild(async message => {
    if (message.type === 'probe') throw new Failure('sensitive provider detail')
    assert.deepEqual(Object.keys(message).sort(), ['instruction', 'text', 'type'])
    return { usage: { prompt_tokens: 1, completion_tokens: 2, total_tokens: 3, details: 'private' } }
  })
  write({ id: 1, type: 'probe' })
  write({ id: 2, type: 'translate', text: 'word', instruction: 'translate' })
  await tick()
  assert.deepEqual(replies, [
    { type: 'error', id: 1, code: 'request' },
    { type: 'done', id: 2, usage: { prompt_tokens: 1, completion_tokens: 2, total_tokens: 3 } },
  ])
  await dispose()
})
