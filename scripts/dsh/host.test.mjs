import assert from 'node:assert/strict'
import { EventEmitter } from 'node:events'
import { PassThrough } from 'node:stream'
import { setImmediate as tick } from 'node:timers/promises'
import test from 'node:test'
import { connect } from '../../plugins/dsh-aura-translation/host.js'

function mockChild(run) {
  const child = Object.assign(new EventEmitter(), { stdin: new PassThrough(), stdout: new PassThrough() })
  const replies = []
  const warnings = []
  child.stdin.on('data', bytes => replies.push(JSON.parse(bytes.toString())))
  child.stdin.on('finish', () => child.emit('close'))
  const dispose = connect(child, run, code => warnings.push(code))
  assert.deepEqual(replies.shift(), { type: 'hello', protocol: 1 })
  const write = msg => child.stdout.write(JSON.stringify(msg) + '\n')
  write({ type: 'ready', protocol: 1 })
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
  assert.deepEqual(replies, [{ id: 5, type: 'error', code: 'busy' }])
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
