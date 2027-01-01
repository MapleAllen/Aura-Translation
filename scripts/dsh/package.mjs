// Build an installable package from an explicit list, without postinstall or
// runtime downloads. The repository manifest is always private.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { copyFile, mkdir, readFile, readdir, writeFile } from 'node:fs/promises'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { repository } from './market-index.mjs'
import { arches, binaryDigest, nativeName } from '../../packages/host-sdk/native.js'

export const root = fileURLToPath(new URL('../../', import.meta.url))
export const plugin = join(root, 'plugins/dsh-aura-translation')
const sources = ['index.js', 'adapter.json', 'flash.js', 'cordis.patch.yml', 'icon.svg',
  'README.md', 'locale/en.json', 'locale/zh.json']
const shared = new Map([
  ...sources.map(file => [file, join(plugin, file)]),
  ['host.js', join(root, 'packages/host-sdk/index.js')],
  ['native.js', join(root, 'packages/host-sdk/native.js')],
  ['LICENSE', join(root, 'LICENSE')],
])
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
  assert.equal(m.optionalDependencies, undefined)
  assert.equal(m.imports['#aura-host'], '@aura/host-sdk')
  assert.deepEqual(m.cpu, arches)
  assert.deepEqual(m.os, ['win32'])
  for (const [name, range] of Object.entries(m.peerDependencies)) {
    if (name.startsWith('@deepseek-ai/dsh-')) assert.equal(range, m.engines.dsh)
  }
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

async function checksums(directory, files, known = {}) {
  const lines = []
  for (const file of files.toSorted()) {
    const hash = known[file] ?? createHash('sha256').update(await readFile(join(directory, file))).digest('hex')
    lines.push(hash + '  ' + file)
  }
  return lines.join('\n') + '\n'
}

export const previewManifest = () => manifest(arches, true)

export function splitManifest(base, record) {
  const m = structuredClone(base)
  m.files = m.files.filter(file => file !== 'native')
  m.optionalDependencies = Object.fromEntries(arches.map(arch => [nativeName(m.name, arch), m.version]))
  if (record) {
    delete m.private
    m.auraBuild = record
  }
  return m
}

export function componentManifest(main, arch) {
  assert.ok(arches.includes(arch))
  return {
    name: nativeName(main.name, arch), version: main.version,
    description: 'Unsigned Aura Translation desktop component for Windows ' + arch + '. Install ' + main.name + ' instead.',
    license: main.license, author: main.author, repository: main.repository, homepage: main.homepage,
    os: ['win32'], cpu: [arch],
    files: ['aura-dsh.exe', 'LICENSE', 'provenance.json', 'SHA256SUMS.txt'],
    ...(main.private ? { private: true } : { auraBuild: main.auraBuild }),
  }
}

async function finish(directory, m, files, known, record) {
  await writeFile(join(directory, 'package.json'), serialized(m))
  if (record) {
    await writeFile(join(directory, 'provenance.json'), serialized(record))
    await writeFile(join(directory, 'SHA256SUMS.txt'),
      await checksums(directory, [...files, 'package.json', 'provenance.json'], known))
  }
}

async function loadBinary(path, arch) {
  const bytes = await readFile(path)
  const sha256 = binaryDigest(bytes, arch)
  // Both Cargo products share a target directory. Reject the standalone
  // executable, a development fixture or a stale Tauri build before packing.
  if (!bytes.includes(Buffer.from('Aura Translation for DSH (Rune)', 'utf16le'))) {
    throw new Error('Expected the packaged Rune DSH component.')
  }
  return { bytes, sha256 }
}

async function assemble(directory, binaries, origin, layout, load = loadBinary) {
  const split = layout === 'optional'
  const targets = arches.filter(arch => binaries[arch])
  if (!targets.length || ((origin || split) && targets.length !== arches.length)) throw new Error('Missing native component.')
  const base = await manifest(targets, Boolean(origin))
  const record = origin && provenance(origin.source, origin.run)
  const m = split ? splitManifest(base, record) : base
  await mkdir(dirname(directory), { recursive: true })
  await mkdir(directory)
  for (const [name, source] of shared) {
    const destination = join(directory, name)
    await mkdir(dirname(destination), { recursive: true })
    await copyFile(source, destination)
  }
  const map = { host: 'dsh', layout, targets: {} }
  const known = {}
  for (const arch of targets) {
    const { bytes, sha256 } = await load(binaries[arch], arch)
    const pkg = split ? componentManifest(m, arch) : m
    map.targets[arch] = { name: pkg.name, version: pkg.version, os: 'win32', cpu: arch, sha256 }
    if (split) {
      const dir = join(dirname(directory), 'win32-' + arch)
      await mkdir(dir)
      await writeFile(join(dir, 'aura-dsh.exe'), bytes)
      await copyFile(shared.get('LICENSE'), join(dir, 'LICENSE'))
      await finish(dir, pkg, ['aura-dsh.exe', 'LICENSE'], { 'aura-dsh.exe': sha256 }, record)
    } else {
      const file = nativeFile(arch)
      await mkdir(dirname(join(directory, file)), { recursive: true })
      await writeFile(join(directory, file), bytes)
      known[file] = sha256
    }
  }
  await writeFile(join(directory, 'native.json'), serialized(map))
  await finish(directory, m, [...shared.keys(), 'native.json', ...Object.keys(known)], known, record)
  return m
}

export const stagePackage = (directory, binaries, origin) => assemble(directory, binaries, origin, 'bundled')
export const stageSplit = (stage, binaries, origin) => assemble(join(stage, 'package'), binaries, origin, 'optional')

export function packSplit(stage) {
  const args = ['pack', '--json', '--offline', '--ignore-scripts', '--workspaces=false',
    ...arches.map(arch => './win32-' + arch), './package']
  const windows = process.platform === 'win32'
  if (windows) args.unshift(join(dirname(process.execPath), 'node_modules/npm/bin/npm-cli.js'))
  const result = execFileSync(windows ? process.execPath : 'npm', args,
    { cwd: stage, encoding: 'utf8', windowsHide: true })
  return JSON.parse(result)
}

// At the publish boundary, reject unknown files, links, mismatched source,
// repackaged scripts or changed binaries before creating either Git commit.
export async function inspectPreview(directory, origin) {
  const files = [...shared.keys(), 'native.json', 'package.json', 'provenance.json', ...arches.map(nativeFile)]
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
  await verifySources(directory)
  const known = {}
  const targets = {}
  const components = {}
  for (const arch of arches) {
    const file = nativeFile(arch)
    components[arch] = await loadBinary(join(directory, file), arch)
    const { sha256 } = components[arch]
    targets[arch] = { name: m.name, version: m.version, os: 'win32', cpu: arch, sha256 }
    known[file] = sha256
  }
  if (await checksums(directory, files, known) !== await readFile(join(directory, 'SHA256SUMS.txt'), 'utf8')) {
    throw new Error('Preview integrity check failed.')
  }
  assert.deepEqual(await json(join(directory, 'native.json')), { host: 'dsh', layout: 'bundled', targets })
  return { manifest: m, files: [...files, 'SHA256SUMS.txt'], components }
}

export async function verifySources(directory) {
  for (const [file, source] of shared) {
    if (!(await readFile(source)).equals(await readFile(join(directory, file)))) throw new Error('Package source mismatch.')
  }
}

export async function stageVerifiedSplit(stage, directory, origin) {
  const { components } = await inspectPreview(directory, origin)
  return assemble(join(stage, 'package'), components, origin, 'optional', verified => verified)
}

async function main(mode, output, arch) {
  assert.ok(['dev', 'preview', 'split-dev'].includes(mode))
  if (mode === 'split-dev') {
    // Use existing binaries from one trusted dual-architecture build.
    const stage = resolve(output)
    const binaries = Object.fromEntries(arches.map(target => [target, resolve(arch, nativeFile(target))]))
    await stageSplit(stage, binaries)
    for (const item of packSplit(stage)) console.log(item.filename, item.size, 'bytes')
    return
  }
  const preview = mode === 'preview'
  const binaries = {}
  for (const target of arches) {
    if (!preview && arch !== 'both' && arch !== target) continue
    const triple = target === 'x64' ? 'x86_64-pc-windows-msvc' : 'aarch64-pc-windows-msvc'
    binaries[target] = preview ? join(root, 'artifacts/dsh/dsh-native-' + target, 'aura-dsh.exe') :
      join(root, 'native/target', triple, 'debug/aura-desktop.exe')
  }
  const origin = preview ? { source: process.env.GITHUB_SHA, run: process.env.GITHUB_RUN_ID } : undefined
  const m = await stagePackage(resolve(output), binaries, origin)
  if (preview) await inspectPreview(resolve(output), origin)
  console.log(m.name, m.version, m.cpu.join(', '), preview ? 'UNSIGNED PREVIEW' : 'development')
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  await main(...process.argv.slice(2))
}
