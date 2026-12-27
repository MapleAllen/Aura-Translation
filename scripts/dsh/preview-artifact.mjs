// Use exactly the archives reviewed in Actions, without extracting them to disk.
// The ZIP digest comes from GitHub separately, not from the ZIP's own receipt.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { open } from 'node:fs/promises'
import { join } from 'node:path'
import { arches, nativeName } from '../../packages/host-sdk/native.js'
import { checkReceipt, filename, sri } from './npm-registry.mjs'
import { componentManifest, previewVersion, provenance } from './package.mjs'

const name = 'dsh-aura-translation'
const archiveLimit = 64 * 1024 * 1024

// Windows ships bsdtar. Only list entries or stream named files to stdout.
// No paths from the archive are passed to a shell or written to the filesystem.
function tar(input, member, maxBuffer = 256 * 1024) {
  const command = process.platform === 'win32' ? join(process.env.SystemRoot, 'System32', 'tar.exe') : 'bsdtar'
  // Windows bsdtar needs seekable stdin for the ZIP central directory.
  // The nested .tgz members are sequential and can stay in memory.
  const source = Buffer.isBuffer(input) ? { input, stdio: 'pipe' } : { stdio: [input, 'pipe', 'pipe'] }
  return execFileSync(command, member ? ['-xOf', '-', member] : ['-tf', '-'], {
    ...source, maxBuffer, timeout: 15_000, windowsHide: true,
  })
}

export async function readArtifact(path, digest) {
  assert.match(digest, /^(?:sha256:)?[a-f0-9]{64}$/i, 'Supply the SHA-256 from the Actions artifact.')
  const file = await open(path, 'r')
  try {
    const info = await file.stat()
    assert.ok(info.isFile() && info.size > 0 && info.size <= 3 * archiveLimit, 'Invalid preview ZIP.')
    assert.equal(createHash('sha256').update(await file.readFile()).digest('hex'), digest.toLowerCase().replace(/^sha256:/, ''),
      'The preview ZIP differs from the Actions artifact.')
    return readPackages(file.fd, Math.floor(info.mtimeMs / 1000))
  } finally {
    await file.close()
  }
}

function readPackages(zip, timestamp) {
  const paths = tar(zip).toString('utf8').trimEnd().split(/\r?\n/)
  const mainFile = paths.find(file => /^dsh-aura-translation-\d.*\.tgz$/.test(file))
  assert.ok(mainFile, 'Expected the dsh-npm-preview artifact.')
  const version = mainFile.slice(name.length + 1, -4)
  previewVersion(version)
  const names = [name, ...arches.map(arch => nativeName(name, arch))]
  const files = names.map(name => filename({ name, version }))
  assert.deepEqual(paths.sort(), [...files, 'receipt.json'].sort(), 'Unexpected preview ZIP contents.')

  const receipt = JSON.parse(tar(zip, 'receipt.json'))
  checkReceipt(receipt, name)
  const packages = files.map((file, index) => {
    const archive = tar(zip, file, archiveLimit)
    const integrity = sri(archive)
    assert.equal(integrity, receipt.integrity[names[index]], 'Archive differs from the receipt: ' + file)
    const manifest = JSON.parse(tar(archive, 'package/package.json'))
    assert.equal(manifest.name, names[index])
    assert.equal(manifest.version, version)
    return { manifest, archive, integrity }
  })

  const [{ manifest, archive }, ...components] = packages
  assert.deepEqual(manifest.auraBuild, provenance(receipt.source, receipt.run))
  assert.equal(manifest.private, undefined)
  assert.equal(manifest.scripts, undefined)
  assert.equal(manifest.dependencies, undefined)
  assert.deepEqual(manifest.os, ['win32'])
  assert.deepEqual(manifest.cpu, arches)
  assert.deepEqual(manifest.optionalDependencies, Object.fromEntries(names.slice(1).map(pkg => [pkg, version])))
  for (const [i, { manifest: component }] of components.entries()) {
    assert.deepEqual(component, componentManifest(manifest, arches[i]))
  }

  return {
    packages, timestamp,
    read: file => tar(archive, 'package/' + file),
  }
}
