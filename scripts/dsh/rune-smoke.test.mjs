import assert from 'node:assert/strict'
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { removeStartupLog } from './rune-smoke.mjs'

test('idle smoke cleanup accepts only a single redacted launch event', async t => {
  const root = await mkdtemp(join(tmpdir(), 'aura-smoke-log-'))
  t.after(() => rm(root, { recursive: true, force: true }))
  await removeStartupLog(root)
  const dir = join(root, 'logs')
  const file = join(dir, 'aura.log')
  await mkdir(dir)
  const launch = '{"time":42,"code":"STARTED"}\n'
  for (const value of [launch + launch, '{"time":42,"code":"PANIC"}\n', 'unrelated']) {
    await writeFile(file, value)
    await assert.rejects(removeStartupLog(root))
    assert.equal(await readFile(file, 'utf8'), value)
  }
  await writeFile(file, launch)
  await removeStartupLog(root)
  assert.deepEqual(await readdir(root), [])
})

test('recovery smoke requires the exact redacted event pair', async t => {
  const root = await mkdtemp(join(tmpdir(), 'aura-smoke-recovery-'))
  t.after(() => rm(root, { recursive: true, force: true }))
  await assert.rejects(removeStartupLog(root, true))
  const dir = join(root, 'logs')
  const file = join(dir, 'aura.log')
  await mkdir(dir)
  const expected = '{"time":42,"code":"STARTED"}\n{"time":43,"code":"CONFIG"}\n'
  await writeFile(file, expected + '{"time":44,"code":"PANIC"}\n')
  await assert.rejects(removeStartupLog(root, true))
  await writeFile(file, expected)
  await assert.rejects(removeStartupLog(root))
  await removeStartupLog(root, true)
  assert.deepEqual(await readdir(root), [])
})
