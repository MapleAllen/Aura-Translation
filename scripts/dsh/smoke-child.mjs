// Disposable CI machine only. No account, model, real user data or input.
import assert from 'node:assert/strict'
import { setTimeout as delay } from 'node:timers/promises'
import { once } from 'node:events'
import { spawn } from 'node:child_process'
import { resolve } from 'node:path'
import { createInterface } from 'node:readline'
import { connect } from '@aura/host-sdk'

assert.equal(process.env.AURA_DISPOSABLE_RUNNER, 'github-hosted')
assert.equal(process.platform, 'win32')
assert.equal(process.arch, 'x64')
const executable = resolve('artifacts/dsh/dsh-native-x64/aura-dsh.exe')
const child = spawn(executable, ['--aura-companion'], {
  windowsHide: true, stdio: ['pipe', 'pipe', 'ignore'], timeout: 45_000,
})
const exit = once(child, 'close')
const reader = createInterface({ input: child.stdout })
const first = Promise.race([
  once(reader, 'line'),
  exit.then(() => { throw new Error('Child exited before the host handshake.') }),
])
const warnings = []
const calls = []
const dispose = connect(child, {
  id: 'dsh',
  async probe() { calls.push('probe') },
  async translate() { calls.push('translate'); return {} },
}, code => warnings.push(code))
try {
  const [line] = await first
  assert.deepEqual(JSON.parse(line), { type: 'ready', protocol: 2, host: 'dsh' })
  // The handshake precedes WebView creation. Exercise idle startup and normal shutdown.
  await delay(4000)
  assert.equal(child.exitCode, null)
} finally {
  await dispose()
}
assert.deepEqual(await exit, [0, null])
assert.deepEqual(warnings, [])
assert.deepEqual(calls, [])
console.log('Release companion started, remained idle and exited with its parent.')
