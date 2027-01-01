import assert from 'node:assert/strict'
import childProcess from 'node:child_process'
import { readFileSync } from 'node:fs'
import { syncBuiltinESMExports } from 'node:module'
import { basename, dirname } from 'node:path'
import { mock } from 'node:test'
import { setTimeout as delay } from 'node:timers/promises'
import { freshProfile, observe } from './rune-smoke.mjs'

export async function smokeInstalled(plugin, ctx, expectedDir) {
  const spawn = childProcess.spawn
  const review = process.argv.includes('--review-ui')
  await freshProfile(async () => {
    let child, observed, dispose
    // Preserve the installed SDK's command, environment and private pipes.
    // Only the test driver observes the first-window signal on stderr.
    const tracked = mock.method(childProcess, 'spawn', (file, args, options) => {
      assert.equal(child, undefined)
      assert.equal(basename(dirname(file)), expectedDir)
      assert.equal(basename(file), 'aura-dsh.exe')
      assert.ok(readFileSync(file).includes(Buffer.from('Aura Translation for DSH (Rune)', 'utf16le')))
      assert.deepEqual(args, ['--aura-companion'])
      assert.deepEqual(options.stdio, ['pipe', 'pipe', 'ignore'])
      assert.equal(options.shell, false)
      child = spawn(file, args, { ...options, timeout: review ? 150_000 : 60_000, stdio: 'pipe' })
      observed = observe(child)
      return child
    })
    syncBuiltinESMExports()
    try {
      try {
        plugin.apply({ ...ctx, effect(start) { dispose = start() } })
      } finally {
        tracked.mock.restore()
        syncBuiltinESMExports()
      }
      assert.ok(child && typeof dispose === 'function')
      await observed.ready()
      if (review) {
        console.log('Read-only visual review: close the window or wait 75 seconds. Do not change settings.')
        await Promise.race([delay(75_000, undefined, { ref: false }), observed.exit])
      }
    } finally {
      if (dispose) await dispose()
      else if (child) child.kill()
      if (observed) await observed.exit
    }
    assert.deepEqual(await observed.exit, [0, null])
    assert.equal(child.killed, false)
  })
}
