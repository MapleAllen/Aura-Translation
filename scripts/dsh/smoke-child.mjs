// Disposable CI machine only. No account, live profile or model.
import assert from 'node:assert/strict'
import { execFileSync, spawn, spawnSync } from 'node:child_process'
import { readdir } from 'node:fs/promises'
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

function checkKeys(expected) {
  execFileSync('pwsh', ['-NoProfile', '-NonInteractive', '-File',
    resolve(import.meta.dirname, '../test-shortcuts.ps1'), '-Expected', expected],
  { stdio: 'inherit', timeout: 15000, windowsHide: true })
}

async function launch(profile, windowSignal, keys) {
  const child = spawn(executable, ['--aura-companion'], {
    windowsHide: true, stdio: 'pipe', timeout: 60_000,
  })
  const frames = []
  child.stdout.on('data', bytes => frames.push(bytes))
  const { exit, ready } = observe(child, windowSignal)
  const warnings = []
  const calls = []
  const dispose = connect(child, {
    id: 'dsh',
    async probe() { calls.push('probe') },
    async translate() { calls.push('translate'); return {} },
  }, code => warnings.push(code))
  try {
    await ready()
    if (keys) checkKeys(keys)
  } finally {
    await dispose()
  }
  assert.deepEqual(await exit, [0, null])
  assert.equal(child.killed, false)
  assert.deepEqual(warnings, [])
  assert.deepEqual(calls, [])
  assert.deepEqual(await readdir(profile), ['config.json'])
  assert.deepEqual(JSON.parse(Buffer.concat(frames).toString()), { type: 'ready', protocol: 2, host: 'dsh' })
}
await freshProfile(profile => launch(profile, 'AURA_CENTER_READY'))
await freshProfile(profile => launch(profile, 'AURA_RECOVERY_READY'), { recovery: true })
// Previously reviewed configurations start in the tray. Even with both
// chords saved, a revoked host must not reserve either shortcut.
checkKeys('Free')
for (const authorized of [true, false]) {
  const settings = {
    provider: 'dsh', setup_completed: true, hotkey: 'CmdOrCtrl+Shift+Alt+F9',
    aura_mode_enabled: false,
    desktop: {
      version: 1, selection: 'off', default_on: false, history: 'none',
      manual_hotkey: 'Ctrl+Alt+Shift+F10', local_only: !authorized,
    },
  }
  await freshProfile(profile => launch(profile, null, authorized ? 'Registered' : 'Free'), { settings })
  checkKeys('Free')
}
console.log('Rune startup, recovery, shortcut permissions and clean shutdown passed without WebView2 or model requests.')
