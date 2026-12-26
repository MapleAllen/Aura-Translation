// Opt in only on a Windows machine with Aura closed and no plugin user data.
// Windows Known Folders can ignore env overrides. Create *new* junctions only,
// refuse any pre-existing path and unlink only the junctions we own.
import assert from 'node:assert/strict'
import childProcess from 'node:child_process'
import { once } from 'node:events'
import { lstat, mkdir, realpath, symlink, unlink } from 'node:fs/promises'
import { syncBuiltinESMExports } from 'node:module'
import { basename, dirname, join, relative } from 'node:path'
import { createInterface } from 'node:readline'
import { mock } from 'node:test'
import { setTimeout as delay } from 'node:timers/promises'

async function isolate(home, variable) {
  const target = join(home, variable)
  await mkdir(target)
  const path = join(process.env[variable], 'aura-translation-dsh')
  await symlink(target, path, 'junction')
  return async () => {
    assert.ok((await lstat(path)).isSymbolicLink() && !relative(target, await realpath(path)))
    await unlink(path)
  }
}

export async function smokeInstalled(plugin, ctx, home, expectedPackage) {
  const cleanup = []
  const spawn = childProcess.spawn
  const review = process.argv.includes('--review-ui')
  let child, exit, dispose, ready, trace
  try {
    for (const variable of ['APPDATA', 'LOCALAPPDATA']) cleanup.push(await isolate(home, variable))
    // Observe the installed plugin's own executable choice and lifecycle.
    // Test-only tracing and a fresh WebView profile never enter the SDK.
    const tracked = mock.method(childProcess, 'spawn', (file, args, options) => {
      assert.equal(child, undefined)
      assert.equal(basename(dirname(file)), expectedPackage)
      assert.equal(basename(file), 'aura-dsh.exe')
      assert.deepEqual(args, ['--aura-companion'])
      child = spawn(file, args, {
        ...options, timeout: review ? 150_000 : 60_000, stdio: ['pipe', 'pipe', 'pipe'],
        env: { ...options.env, AURA_TRACE: '1', WEBVIEW2_USER_DATA_FOLDER: join(home, 'webview') },
      })
      exit = once(child, 'close')
      ready = once(createInterface({ input: child.stdout }), 'line')
      const log = createInterface({ input: child.stderr })
      trace = new Promise(resolve => log.on('line', line => {
        if (/^\[aura\]\[trace\] \{"event":"ui-ready:settings","t_ms":\d+\}$/.test(line)) resolve()
      }))
      return child
    })
    syncBuiltinESMExports()
    try {
      plugin.apply({ ...ctx, effect(start) { dispose = start() } })
    } finally {
      tracked.mock.restore()
      syncBuiltinESMExports()
    }
    assert.ok(child && typeof dispose === 'function')
    const premature = exit.then(() => { throw new Error('Companion exited before UI readiness.') })
    const [line] = await Promise.race([ready, premature])
    assert.deepEqual(JSON.parse(line), { type: 'ready', protocol: 2, host: 'dsh' })
    await Promise.race([trace, premature])
    assert.equal(child.exitCode, null)
    if (review) {
      console.log('Isolated settings window ready for a 75-second visual review.')
      await Promise.race([delay(75_000, undefined, { ref: false }), premature])
    }
    await dispose()
    assert.deepEqual(await exit, [0, null])
    assert.equal(child.killed, false)
  } finally {
    try {
      if (child && child.exitCode === null && !child.signalCode) {
        if (dispose) await dispose()
        else child.kill()
        await exit
      }
    } finally {
      await Promise.all(cleanup.map(remove => remove()))
    }
  }
}
