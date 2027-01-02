// Observe the real packaged process. The SDK gets only the v2 protocol on
// stdout; the first management window signals readiness separately on stderr.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { once } from 'node:events'
import { lstat, mkdir, readFile, readdir, rmdir, unlink, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { createInterface } from 'node:readline'

function windows(command) {
  const exe = join(process.env.SystemRoot, 'System32/WindowsPowerShell/v1.0/powershell.exe')
  const prelude = '$ErrorActionPreference="Stop"; [Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); '
  return execFileSync(exe, ['-NoProfile', '-NonInteractive', '-Command', prelude + command], {
    encoding: 'utf8', windowsHide: true, timeout: 15000,
  }).trim()
}

export function observe(child, windowSignal = 'AURA_CENTER_READY') {
  const exit = once(child, 'close')
  const line = once(createInterface({ input: child.stdout }), 'line')
  const shown = new Promise(resolve => {
    createInterface({ input: child.stderr }).on('line', text => {
      if (text === windowSignal) resolve()
    })
  })
  async function ready() {
    const premature = exit.then(() => { throw new Error('Rune companion exited before startup finished.') })
    const [first] = await Promise.race([line, premature])
    assert.deepEqual(JSON.parse(first), { type: 'ready', protocol: 2, host: 'dsh' })
    if (windowSignal) await Promise.race([shown, premature])
    assert.equal(child.exitCode, null)
    assert.ok(Number.isSafeInteger(child.pid) && child.pid > 0)
    const modules = windows(`(Get-Process -Id ${child.pid}).Modules.ModuleName`)
    assert.match(modules, /kernel32\.dll/i)
    assert.doesNotMatch(modules, /webview2|d3d12|vcruntime140/i)
  }
  return { exit, ready }
}

// Only the exact redacted sequence from the chosen fixture is disposable.
// An older build may not create an idle log at all.
export async function removeStartupLog(root, recovery = false) {
  const dir = join(root, 'logs')
  const info = await lstat(dir).catch(error => {
    if (error.code !== 'ENOENT') throw error
  })
  if (!info && !recovery) return
  assert.ok(info, 'Missing recovery diagnostics')
  assert.ok(info.isDirectory() && !info.isSymbolicLink())
  assert.deepEqual(await readdir(dir), ['aura.log'])
  const file = join(dir, 'aura.log')
  const stat = await lstat(file)
  assert.ok(stat.isFile() && !stat.isSymbolicLink() && stat.size < 128)
  const line = await readFile(file, 'utf8')
  const expected = recovery
    ? /^\{"time":\d+,"code":"STARTED"\}\n\{"time":\d+,"code":"CONFIG"\}\n$/
    : /^\{"time":\d+,"code":"STARTED"\}\n$/
  assert.ok(expected.test(line), 'Unexpected diagnostic record')
  await unlink(file)
  await rmdir(dir)
}

// Known folders need not follow APPDATA. Reserve *both* empty directories
// exclusively; never redirect an existing profile or follow a junction.
export async function freshProfile(run, { recovery = false, settings } = {}) {
  const initial = recovery ? '{' : JSON.stringify(settings)
  const roots = windows('[Environment]::GetFolderPath("ApplicationData"); [Environment]::GetFolderPath("LocalApplicationData")').split(/\r?\n/)
  assert.equal(roots.length, 2)
  const owned = []
  try {
    for (const root of roots) {
      assert.ok(root)
      const path = join(root, 'aura-translation-dsh-rune')
      await mkdir(path)
      const info = await lstat(path, { bigint: true })
      assert.ok(info.isDirectory() && !info.isSymbolicLink())
      owned.push({ path, ino: info.ino, dev: info.dev })
    }
    if (initial !== undefined) {
      await writeFile(join(owned[0].path, 'config.json'), initial, { flag: 'wx' })
    }
    await run(owned[0].path)
  } finally {
    for (const item of owned.reverse()) {
      const info = await lstat(item.path, { bigint: true })
      assert.ok(info.isDirectory() && info.ino === item.ino && info.dev === item.dev)
      if (item.path === join(roots[1], 'aura-translation-dsh-rune')) {
        await removeStartupLog(item.path, recovery)
        await rmdir(item.path)
        continue
      }
      const file = join(item.path, 'config.json')
      const stat = await lstat(file).catch(error => {
        if (error.code !== 'ENOENT') throw error
      })
      if (stat) {
        assert.ok(stat.isFile() && !stat.isSymbolicLink() && stat.size < 16384)
        const data = await readFile(file, 'utf8')
        if (initial !== undefined) {
          assert.ok(data === initial, 'Startup modified the supplied fixture without approval')
        } else {
          const config = JSON.parse(data)
          assert.ok(config.provider === 'dsh' && config.desktop.local_only && !config.setup_completed &&
            !config.api_key && !config.hotkey && !config.aura_mode_enabled && config.desktop.selection === 'off')
        }
        await unlink(file)
      }
      // Refuse to delete any other files, including changes made during review.
      await rmdir(item.path)
    }
  }
}
