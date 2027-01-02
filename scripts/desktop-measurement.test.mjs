import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'

const script = fileURLToPath(new URL('../native/scripts/stage2-summary.mjs', import.meta.url))

// Replay synthetic events on either platform. Only the Windows driver needs
// access to real performance counters and Rune windows.
function fixture(t, { missingAck = false, merged = false, overlap = false } = {}) {
  const dir = mkdtempSync(join(tmpdir(), 'aura-measurement-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  const events = []
  const mark = (ms, kind, id) => events.push(`AURA ${ms} ${ms * 1000} ${kind} ${id}`)
  mark(10, 'ready', 0)
  mark(450, 'submit', 1)
  for (let i = 0; i < 72; i++) {
    const at = 460 + i * 10
    mark(at, 'chunk', 1)
    if (merged && i === 20) continue
    mark(at + 1, 'cpu_view', 1)
    if (merged && i === 21) mark(at + 2, 'present', 1)
    mark(at + (i === 0 ? 8 : 3), missingAck && i === 20 ? 'skipped' : 'present', 1)
  }
  mark(1190, 'done', 1)
  mark(1200, 'cpu_view', 1)
  mark(1210, 'present', 1)
  mark(overlap ? 1290 : 1390, 'submit', 2)
  mark(1500, 'submit', 3)
  mark(1700, 'submit', 4)
  mark(1850, 'done', 4)
  mark(1950, 'hidden', 0)
  for (const name of ['standalone', 'dsh']) {
    const folder = join(dir, name)
    mkdirSync(folder)
    const write = (file, data) => writeFileSync(join(folder, file), data)
    write('pid.json', JSON.stringify({ pid: 42, start: 0 }))
    write('result.json', JSON.stringify({ exit: [0, null], calls: [1, 2, 3, 4], aborts: [2, 3] }))
    write('size.json', '{}')
    write('telemetry.log', events.join('\n'))
    write('counters.jsonl', Array.from({ length: 21 }, (_, i) => JSON.stringify({
      wall_ms: i * 100, pid: 42, tree: [42], memoryInstanceCount: 1, engineInstanceCount: 1,
      memory: [], engines: [], windows: i === 7 ? [{ noActivate: true, foreground: false }] : [],
      // Include both generations of process counter records in every case.
      processCycles: name === 'standalone' ? 1000 + i * 123 : undefined,
    })).join('\n'))
  }
  const run = spawnSync(process.execPath, [script, dir, '0'], { encoding: 'utf8' })
  assert.ifError(run.error)
  return { dir, run }
}

test('cycles include the last presentation and exclude the next request', t => {
  const { dir, run } = fixture(t)
  assert.equal(run.status, 0, run.stderr)
  const data = JSON.parse(readFileSync(join(dir, 'summary.json'), 'utf8'))
  const counts = {
    deltas: 72, cpuViews: 73, acknowledgements: 73,
    deltaSpanMs: 710, firstDeltaToPresentMs: 8,
    subsequentDeltaToPresentMs: { count: 71, p50: 3, p95: 3 },
  }
  assert.deepEqual(data.standalone.firstStream, { ...counts, processCycles: 9 * 123, sampleMs: 900 })
  assert.deepEqual(data.dsh.firstStream, counts)
})

test('an overlapping CPU sample cannot be attributed to one request', t => {
  const { run } = fixture(t, { overlap: true })
  assert.notEqual(run.status, 0)
  assert.match(run.stderr, /No CPU sample before replacement/)
})

test('skipped first-stream updates invalidate the comparison', t => {
  const { run } = fixture(t, { missingAck: true })
  assert.notEqual(run.status, 0)
  assert.match(run.stderr, /Incomplete first stream/)
})

test('two acknowledgements for a single view do not count as two frames', t => {
  const { run } = fixture(t, { merged: true })
  assert.notEqual(run.status, 0)
  assert.match(run.stderr, /Missing distinct view/)
})
