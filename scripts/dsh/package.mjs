// Build an installable package from an explicit list, without postinstall or
// runtime downloads. The repository manifest is always private.
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { copyFile, mkdir, readFile, readdir, writeFile } from 'node:fs/promises'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { repository } from './market.mjs'

export const root = fileURLToPath(new URL('../../', import.meta.url))
export const plugin = join(root, 'plugins/dsh-aura-translation')
const sources = ['index.js', 'adapter.json', 'flash.js', 'cordis.patch.yml', 'icon.svg',
  'README.md', 'locale/en.json', 'locale/zh.json']
const arches = ['x64', 'arm64']
const nativeFile = arch => 'native/win32-' + arch + '/aura-dsh.exe'
const json = async file => JSON.parse(await readFile(file, 'utf8'))
const serialized = value => JSON.stringify(value, null, 2) + '\n'

export function previewVersion(version) {
  if (!/^(?:0|[1-9]\d*)(?:\.(?:0|[1-9]\d*)){2}-preview\.[1-9]\d*$/.test(version)) {
    throw new Error('Expected an unsigned preview version.')
  }
  const parts = version.split(/\.|-preview\./).map(Number)
  assert.ok(parts.every(Number.isSafeInteger), 'Invalid preview number.')
  return parts
}

async function manifest(targets, preview) {
  const m = await json(join(plugin, 'package.json'))
  assert.equal(m.name, 'dsh-aura-translation')
  assert.equal(m.private, true)
  assert.equal(m.scripts, undefined)
  assert.equal(m.dependencies, undefined)
  assert.equal(m.imports['#aura-host'], '@aura/host-sdk')
  assert.deepEqual(m.cpu, arches)
  assert.deepEqual(m.os, ['win32'])
  previewVersion(m.version)
  m.imports['#aura-host'] = './host.js'
  if (!preview) {
    m.version = m.version.split('-')[0] + '-dev.0'
    m.cpu = targets
  }
  return m
}

export function provenance(source, run) {
  if (!/^[a-f0-9]{40}$/.test(source) || !/^[1-9]\d*$/.test(run)) throw new Error('Missing build origin.')
  return {
    channel: 'unsigned-preview', authenticode: false,
    source: repository + '/tree/' + source,
    build: repository + '/actions/runs/' + run,
  }
}

async function checksums(directory, files) {
  const lines = []
  for (const file of files.toSorted()) {
    const hash = createHash('sha256').update(await readFile(join(directory, file))).digest('hex')
    lines.push(hash + '  ' + file)
  }
  return lines.join('\n') + '\n'
}

export const previewManifest = () => manifest(arches, true)

export async function stagePackage(directory, binaries, origin) {
  const targets = arches.filter(arch => binaries[arch])
  if (!targets.length || (origin && targets.length !== arches.length)) throw new Error('Missing native component.')
  const m = await manifest(targets, Boolean(origin))
  await mkdir(dirname(directory), { recursive: true })
  await mkdir(directory)
  const copied = new Map(sources.map(file => [file, join(plugin, file)]))
  copied.set('host.js', join(root, 'packages/host-sdk/index.js'))
  copied.set('LICENSE', join(root, 'LICENSE'))
  for (const arch of targets) copied.set(nativeFile(arch), binaries[arch])
  for (const [name, source] of copied) {
    const destination = join(directory, name)
    await mkdir(dirname(destination), { recursive: true })
    await copyFile(source, destination)
  }
  await writeFile(join(directory, 'package.json'), serialized(m))
  if (origin) {
    await writeFile(join(directory, 'provenance.json'), serialized(provenance(origin.source, origin.run)))
    await writeFile(join(directory, 'SHA256SUMS.txt'),
      await checksums(directory, [...copied.keys(), 'package.json', 'provenance.json']))
  }
  return m
}

// At the publish boundary, reject unknown files, links, mismatched source,
// repackaged scripts or changed binaries before creating either Git commit.
export async function inspectPreview(directory, origin) {
  const files = [...sources, 'host.js', 'LICENSE', 'package.json', 'provenance.json', ...arches.map(nativeFile)]
  const allowedDirs = new Set(['locale', 'native', ...arches.map(arch => 'native/win32-' + arch)])
  async function inventory(prefix) {
    for (const entry of await readdir(join(directory, prefix), { withFileTypes: true })) {
      const file = prefix + entry.name
      if (entry.isDirectory() && allowedDirs.has(file)) await inventory(file + '/')
      else if (!entry.isFile() || (!files.includes(file) && file !== 'SHA256SUMS.txt')) {
        throw new Error('Unexpected preview content.')
      }
    }
  }
  await inventory('')
  const m = await json(join(directory, 'package.json'))
  assert.deepEqual(m, await previewManifest())
  assert.deepEqual(await json(join(directory, 'provenance.json')), provenance(origin.source, origin.run))
  for (const file of [...sources, 'host.js', 'LICENSE']) {
    const source = file === 'host.js' ? join(root, 'packages/host-sdk/index.js') :
      file === 'LICENSE' ? join(root, 'LICENSE') : join(plugin, file)
    if (!(await readFile(source)).equals(await readFile(join(directory, file)))) throw new Error('Package source mismatch.')
  }
  if (await checksums(directory, files) !== await readFile(join(directory, 'SHA256SUMS.txt'), 'utf8')) {
    throw new Error('Preview integrity check failed.')
  }
  return { manifest: m, files: [...files, 'SHA256SUMS.txt'] }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [, , mode, output, arch] = process.argv
  assert.ok(['dev', 'preview'].includes(mode))
  const preview = mode === 'preview'
  const binaries = {}
  for (const target of arches) {
    if (!preview && arch !== 'both' && arch !== target) continue
    const triple = target === 'x64' ? 'x86_64-pc-windows-msvc' : 'aarch64-pc-windows-msvc'
    binaries[target] = preview ? join(root, 'artifacts/dsh/dsh-native-' + target, 'aura-dsh.exe') :
      join(root, 'src-tauri/target', triple, 'debug/aura-translation.exe')
  }
  const origin = preview ? { source: process.env.GITHUB_SHA, run: process.env.GITHUB_RUN_ID } : undefined
  const m = await stagePackage(resolve(output), binaries, origin)
  console.log(m.name, m.version, m.cpu.join(', '), preview ? 'UNSIGNED PREVIEW' : 'development')
}
