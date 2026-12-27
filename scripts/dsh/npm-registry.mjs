// Read-only, shared by the offline packer, the publisher and the index check.
// Only the public npm origin is consulted. Never execute a registry response.
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { setTimeout as delay } from 'node:timers/promises'
import { arches, nativeName } from '../../packages/host-sdk/native.js'
import { npmRegistry } from './market-index.mjs'
import { componentManifest, previewManifest, provenance, splitManifest } from './package.mjs'

export const sri = bytes => 'sha512-' + createHash('sha512').update(bytes).digest('base64')
export const filename = pkg => pkg.name + '-' + pkg.version + '.tgz'

export function checkReceipt(receipt, name) {
  const { source, run, integrity } = receipt
  provenance(source, run)
  assert.deepEqual(Object.keys(receipt).sort(), ['integrity', 'run', 'source'])
  assert.deepEqual(Object.keys(integrity).sort(), [name, ...arches.map(arch => nativeName(name, arch))].sort())
  for (const hash of Object.values(integrity)) assert.match(hash, /^sha512-[A-Za-z0-9+/]{86}==$/)
}

export async function releasePackages(receipt, origin) {
  const base = await previewManifest()
  checkReceipt(receipt, base.name)
  assert.equal(receipt.source, origin.source)
  assert.equal(receipt.run, origin.run)
  const main = splitManifest(base, provenance(origin.source, origin.run))
  return [...arches.map(arch => componentManifest(main, arch)), main]
}

async function download(url, limit, request, missing = false) {
  const response = await request(url, { redirect: 'error', signal: AbortSignal.timeout(30_000) })
  if (missing && response.status === 404) return null
  assert.equal(response.status, 200, 'npm request failed for ' + url + ' (' + response.status + ')')
  const chunks = []
  let size = 0
  for await (const chunk of response.body) {
    size += chunk.length
    assert.ok(size <= limit, 'Oversized registry response.')
    chunks.push(chunk)
  }
  return Buffer.concat(chunks)
}

// A 404 for an exact version is the only "not published" result. Redirects,
// timeouts and incorrect metadata must not turn into a new publish attempt.
export async function readPublished(pkg, integrity, request = fetch) {
  const url = npmRegistry + pkg.name
  const body = await download(url + '/' + pkg.version, 512 * 1024, request, true)
  if (!body) return false
  const remote = JSON.parse(body.toString('utf8'))
  for (const key of ['name', 'version', 'os', 'cpu', 'license', 'repository', 'auraBuild',
    'scripts', 'dependencies', 'optionalDependencies', 'peerDependencies', 'engines', 'dsh', 'main', 'imports']) {
    assert.deepEqual(remote[key], pkg[key], 'Unexpected ' + key + ' for ' + pkg.name)
  }
  assert.ok(!remote.deprecated && !remote.private, 'Refusing a withdrawn or private package.')
  const archive = url + '/-/' + filename(pkg)
  assert.equal(remote.dist.tarball, archive)
  assert.equal(remote.dist.integrity, integrity, 'Version conflict for ' + pkg.name + '. Increment the whole set.')
  const bytes = await download(archive, 64 * 1024 * 1024, request)
  assert.equal(sri(bytes), integrity, 'Downloaded archive differs from the reviewed build.')
  return true
}

export async function missingPackages(packages, receipt, request = fetch) {
  const missing = []
  for (const pkg of packages) {
    if (!await readPublished(pkg, receipt.integrity[pkg.name], request)) missing.push(pkg)
  }
  if (!missing.includes(packages.at(-1))) {
    assert.equal(missing.length, 0, 'Published main package has missing native dependencies.')
  }
  return missing
}

// Preflight the entire set before writing anything. A resumed run may reuse
// identical native packages, never a conflicting release or a missing peer.
export async function publishMissing(packages, receipt, publish, request = fetch, wait = delay) {
  const missing = await missingPackages(packages, receipt, request)
  for (const pkg of missing) {
    await publish(pkg)
    for (let attempt = 0; ; attempt++) {
      if (await readPublished(pkg, receipt.integrity[pkg.name], request)) break
      if (attempt === 5) throw new Error('Registry readback timed out for ' + pkg.name)
      await wait(2000 * (attempt + 1))
    }
  }
}
