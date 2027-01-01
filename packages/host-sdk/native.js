import { createHash } from 'node:crypto'
import { lstatSync, readFileSync, realpathSync } from 'node:fs'
import { basename, dirname, join, relative } from 'node:path'
import { fileURLToPath } from 'node:url'

// One target table for packaging and loading. The architecture is the host
// process's, including when Windows on ARM runs an x64 host under emulation.
const machines = Object.freeze({ x64: 0x8664, arm64: 0xaa64 })
export const arches = Object.freeze(Object.keys(machines))
export const nativeName = (name, arch) => name + '-win32-' + arch

export class NativeError extends Error {
  constructor(code) {
    super(code)
    this.code = code
  }
}

function requireMatch(ok) {
  if (!ok) throw new NativeError('mismatch')
}

export function binaryDigest(bytes, arch) {
  requireMatch(arches.includes(arch) && bytes.length >= 64 && bytes.readUInt16LE(0) === 0x5a4d)
  const pe = bytes.readUInt32LE(0x3c)
  requireMatch(pe >= 64 && pe + 26 <= bytes.length && bytes.readUInt32LE(pe) === 0x4550 &&
    bytes.readUInt16LE(pe + 4) === machines[arch] && bytes.readUInt16LE(pe + 24) === 0x20b)
  return createHash('sha256').update(bytes).digest('hex')
}

function regularFile(root, path, limit) {
  const file = join(root, path)
  const info = lstatSync(file)
  requireMatch(info.isFile() && info.size <= limit && !relative(file, realpathSync.native(file)))
  return file
}

function readJson(root, path) {
  return JSON.parse(readFileSync(regularFile(root, path, 256 * 1024), 'utf8'))
}

// Accept the dependency link created by pnpm, or npm's flat or nested install.
// Never search NODE_PATH, a global npm prefix or a different installation.
function dependencyRoot(root, name) {
  const nested = join(root, 'node_modules', name)
  if (lstatSync(nested, { throwIfNoEntry: false })) return realpathSync.native(nested)
  const modules = dirname(root)
  if (basename(modules) !== 'node_modules') throw new NativeError('missing')
  return realpathSync.native(join(modules, name))
}

export function resolveNative(entryURL, host, platform = process.platform, arch = process.arch) {
  if (platform !== 'win32' || !arches.includes(arch)) throw new NativeError('unsupported')
  try {
    const root = realpathSync.native(dirname(fileURLToPath(entryURL)))
    const main = readJson(root, 'package.json')
    const map = readJson(root, 'native.json')
    const row = map.targets[arch]
    requireMatch(/^[a-z][a-z0-9-]{0,31}$/.test(host) && host === map.host &&
      typeof main.name === 'string' && /^[a-z0-9][a-z0-9._-]*$/.test(main.name) &&
      typeof main.version === 'string' && main.version.length > 0 &&
      Array.isArray(main.os) && main.os.length === 1 && main.os[0] === platform &&
      Array.isArray(main.cpu) && main.cpu.includes(arch) &&
      row.os === platform && row.cpu === arch && row.version === main.version)
    const filename = 'aura-' + host + '.exe'
    let file
    if (map.layout === 'optional') {
      const name = nativeName(main.name, arch)
      requireMatch(row.name === name && main.optionalDependencies?.[name] === main.version)
      const dir = dependencyRoot(root, name)
      const dep = readJson(dir, 'package.json')
      requireMatch(dep.name === name && dep.version === main.version &&
        Array.isArray(dep.os) && dep.os.length === 1 && dep.os[0] === platform &&
        Array.isArray(dep.cpu) && dep.cpu.length === 1 && dep.cpu[0] === arch)
      file = regularFile(dir, filename, 128 * 1024 * 1024)
    } else {
      requireMatch(map.layout === 'bundled' && row.name === main.name && !main.optionalDependencies)
      file = regularFile(root, join('native', 'win32-' + arch, filename), 128 * 1024 * 1024)
    }
    if (binaryDigest(readFileSync(file), arch) !== row.sha256) throw new NativeError('integrity')
    return file
  } catch (error) {
    if (error instanceof NativeError) throw error
    throw new NativeError(error.code === 'ENOENT' ? 'missing' : 'mismatch')
  }
}
