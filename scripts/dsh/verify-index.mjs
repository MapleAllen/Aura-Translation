// Keep both pinned Git releases and exact npm versions in one append-only index.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { pathToFileURL } from 'node:url'
import { indexPath, marketIndex, npmRegistry, repository } from './market-index.mjs'
import { checkReceipt, missingPackages, releasePackages } from './npm-registry.mjs'
import { plugin, previewManifest, previewVersion, provenance, root } from './package.mjs'

export const main = 'refs/heads/main'
export const tagPrefix = 'refs/tags/dsh-aura-translation@'
export const proposalPrefix = 'refs/heads/publish/dsh/'

export function git(cwd, args, input, env = process.env) {
  return execFileSync('git', args, {
    cwd, input, env, encoding: 'utf8', windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'],
  }).trim()
}

export function remoteRefs(cwd, remote) {
  const rows = git(cwd, ['ls-remote', '--refs', remote, main, tagPrefix + '*', proposalPrefix + '*'])
  return new Map(rows.split('\n').map(row => row.split(/\s+/).reverse()))
}

export function newer(version, previous) {
  const a = previewVersion(version)
  const b = previewVersion(previous)
  const i = a.findIndex((value, index) => value !== b[index])
  return i !== -1 && a[i] > b[i]
}

function readJson(cwd, commit, file) {
  return JSON.parse(git(cwd, ['show', commit + ':' + file]))
}

export function versionsAt(cwd, commit, refs) {
  if (!git(cwd, ['ls-tree', '--name-only', commit, '--', indexPath])) return []
  const index = readJson(cwd, commit, indexPath)
  assert.equal(index.format, 1)
  assert.equal(index.plugins.length, 1)
  assert.equal(index.plugins[0].name, 'dsh-aura-translation')
  const { versions } = index.plugins[0]
  assert.ok(Array.isArray(versions) && versions.length)
  for (const [i, item] of versions.entries()) {
    previewVersion(item.version)
    if (item.source.type === 'npm') {
      assert.deepEqual(item.source, { type: 'npm', registry: npmRegistry })
      assert.ok(!refs.has(tagPrefix + item.version), 'Ambiguous Git and npm release.')
      checkReceipt(item.aura, index.plugins[0].name)
    } else {
      assert.match(item.source.commit, /^[0-9a-f]{40}$/)
      assert.deepEqual(item.source, { type: 'git', url: repository, commit: item.source.commit })
      assert.equal(refs.get(tagPrefix + item.version), item.source.commit, 'Missing or mismatched package tag.')
    }
    if (i) assert.ok(newer(versions[i - 1].version, item.version), 'Invalid version order.')
  }
  return versions
}

// On a PR the checkout is the proposed merge commit. On main it is the
// accepted commit. In both cases the first parent must be the built source.
export async function verifyIndex(cwd, head, remote, request = fetch) {
  const base = git(cwd, ['rev-parse', head + '^1'])
  assert.equal(git(cwd, ['diff', '--name-only', base, head]), indexPath, 'Publish only the index in this PR.')
  const refs = remoteRefs(cwd, remote)
  const [latest, ...history] = versionsAt(cwd, head, refs)
  assert.ok(latest, 'Refusing to remove the index.')
  assert.deepEqual(history, versionsAt(cwd, base, refs), 'Published versions must remain unchanged.')
  const manifest = await previewManifest()
  assert.equal(latest.version, manifest.version)
  assert.ok(Number.isSafeInteger(latest.publishTimestamp) && latest.publishTimestamp > 0)
  const expected = await marketIndex(plugin, manifest, latest.publishTimestamp, latest.source)
  if (latest.source.type === 'npm') {
    expected.plugins[0].versions[0].aura = latest.aura
    const packages = await releasePackages(latest.aura, { source: base, run: latest.aura.run })
    assert.deepEqual(await missingPackages(packages, latest.aura, request), [], 'Missing published npm package.')
  }
  expected.plugins[0].versions.push(...history)
  assert.deepEqual(readJson(cwd, head, indexPath), expected, 'Index differs from the reviewed plugin metadata.')
  if (latest.source.type === 'npm') return { version: latest.version, source: base, run: latest.aura.run }

  // Read data from the pinned tree without checking it out or running its code.
  git(cwd, ['fetch', '--no-tags', '--depth=1', remote, tagPrefix + latest.version])
  const commit = latest.source.commit
  assert.equal(git(cwd, ['rev-parse', 'FETCH_HEAD']), commit, 'Package tag changed during verification.')
  assert.deepEqual(readJson(cwd, commit, 'package.json'), manifest)
  const record = readJson(cwd, commit, 'provenance.json')
  assert.deepEqual(record, provenance(base, record.build.split('/').at(-1)), 'Package must be built from the index base.')
  return { version: latest.version, commit, source: base }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  console.log(await verifyIndex(root, 'HEAD', repository))
}
