// Disposable CI machine only. No account, model, real user data or input.
import assert from 'node:assert/strict'
import { once } from 'node:events'
import { spawn } from 'node:child_process'
import { resolve } from 'node:path'
import { createInterface } from 'node:readline'
import { connect } from '@aura/host-sdk'

assert.equal(process.env.AURA_DISPOSABLE_RUNNER, 'github-hosted')
assert.equal(process.platform, 'win32')
assert.equal(process.arch, 'x64')
const executable = resolve(process.argv.includes('--debug') ?
  'src-tauri/target/debug/aura-translation.exe' : 'artifacts/dsh/dsh-native-x64/aura-dsh.exe')
const child = spawn(executable, ['--aura-companion'], {
  env: { ...process.env, AURA_TRACE: '1' },
  windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'], timeout: 60_000,
})
const exit = once(child, 'close')
const reader = createInterface({ input: child.stdout })
const trace = createInterface({ input: child.stderr })
const settings = new Promise(resolve => {
  trace.on('line', line => {
    const event = /^\[aura\]\[trace\] \{"event":"(setup-start|tray-ready|window-show:settings|ui-ready:settings)","t_ms":(\d+)\}$/.exec(line)
    if (!event) return
    console.log(event[1], event[2] + 'ms')
    if (event[1] === 'ui-ready:settings') resolve()
  })
})
const first = once(reader, 'line')
const prematureExit = exit.then(() => { throw new Error('Companion exited before settings became ready.') })
const warnings = []
const calls = []
const dispose = connect(child, {
  id: 'dsh',
  async probe() { calls.push('probe') },
  async translate() { calls.push('translate'); return {} },
}, code => warnings.push(code))
try {
  const [line] = await Promise.race([first, prematureExit])
  assert.deepEqual(JSON.parse(line), { type: 'ready', protocol: 2, host: 'dsh' })
  // The transport becomes available before the first webview is initialized.
  await Promise.race([settings, prematureExit])
  assert.equal(child.exitCode, null)
} finally {
  await dispose()
}
assert.deepEqual(await exit, [0, null])
assert.deepEqual(warnings, [])
assert.deepEqual(calls, [])
console.log('Companion UI became ready, remained idle and exited with its parent.')
