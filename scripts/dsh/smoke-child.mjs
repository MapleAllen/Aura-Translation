// Disposable CI machine only. No account, live profile or model.
import assert from 'node:assert/strict'
import { spawn, spawnSync } from 'node:child_process'
import { resolve } from 'node:path'
import { connect } from '@aura/host-sdk'
import { freshProfile, observe } from './rune-smoke.mjs'

assert.equal(process.env.AURA_DISPOSABLE_RUNNER, 'github-hosted')
assert.equal(process.platform, 'win32')
assert.equal(process.arch, 'x64')
const executable = resolve(process.argv.includes('--debug')
  ? 'native/target/x86_64-pc-windows-msvc/debug/aura-desktop.exe'
  : 'artifacts/dsh/dsh-native-x64/aura-dsh.exe')

for (const args of [[], ['--listen'], ['--aura-companion', '--stage2-fixture=0'], ['--aura-companion', '--editor']]) {
  const result = spawnSync(executable, args, {
    input: '{"type":"hello","protocol":2,"host":"dsh"}\n', timeout: 5000, windowsHide: true,
  })
  assert.ifError(result.error)
  assert.equal(result.status, 1)
  assert.equal(result.stdout.length, 0)
}

await freshProfile(async () => {
  const child = spawn(executable, ['--aura-companion'], {
    windowsHide: true, stdio: 'pipe', timeout: 60_000,
  })
  const { exit, ready } = observe(child)
  const warnings = []
  const calls = []
  const dispose = connect(child, {
    id: 'dsh',
    async probe() { calls.push('probe') },
    async translate() { calls.push('translate'); return {} },
  }, code => warnings.push(code))
  try {
    await ready()
  } finally {
    await dispose()
  }
  assert.deepEqual(await exit, [0, null])
  assert.equal(child.killed, false)
  assert.deepEqual(warnings, [])
  assert.deepEqual(calls, [])
})
console.log('Rune management ready without WebView2, no account requests, clean shutdown.')
