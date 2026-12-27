// Loopback-only preview of either a private development stage or an
// integrity-pinned Actions ZIP. Neither path runs plugin code here.
import { readFile, stat } from 'node:fs/promises'
import { createServer } from 'node:http'
import { join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'
import { once } from 'node:events'
import { arches, nativeName } from '../../packages/host-sdk/native.js'
import { indexFromFiles } from './market-index.mjs'
import { filename as tarball, sri } from './npm-registry.mjs'
import { readArtifact } from './preview-artifact.mjs'

// Preserve the existing index helpers for consumers of this entry point.
export { indexPath, indexUrl, marketIndex, npmRegistry, repository } from './market-index.mjs'

async function development(stage) {
  const read = file => readFile(join(stage, 'package', file))
  const manifest = JSON.parse(await read('package.json'))
  const { name, version } = manifest
  if (name !== 'dsh-aura-translation' || !/^\d+\.\d+\.\d+-dev\.\d+$/.test(version) || manifest.private !== true) {
    throw new Error('Select a local Aura development package.')
  }
  const timestamp = Math.floor((await stat(join(stage, tarball(manifest)))).mtimeMs / 1000)
  const manifests = [manifest]
  if (manifest.optionalDependencies) {
    for (const arch of arches) {
      const component = JSON.parse(await readFile(join(stage, 'win32-' + arch, 'package.json')))
      if (component.name !== nativeName(name, arch) || component.version !== version ||
          manifest.optionalDependencies[component.name] !== version || component.private !== true) {
        throw new Error('Invalid local component.')
      }
      manifests.push(component)
    }
  }
  const packages = []
  for (const pkg of manifests) {
    const archive = await readFile(join(stage, tarball(pkg)))
    packages.push({ manifest: pkg, archive, integrity: sri(archive) })
  }
  return { read, packages, timestamp }
}

export async function preview(stage, port = 0) {
  return serve(await development(stage), port)
}

export async function previewArtifact(file, digest) {
  return serve(await readArtifact(file, digest), 0)
}

async function serve({ read, packages, timestamp }, port) {
  const { manifest } = packages[0]
  const files = new Map()
  const downloads = new Map()
  const archives = new Map()
  const server = createServer((req, res) => {
    const path = req.url.split('?')[0]
    const data = files.get(path)
    if (!data || req.headers.host !== '127.0.0.1:' + server.address().port ||
        !['GET', 'HEAD'].includes(req.method)) {
      res.writeHead(404).end()
      return
    }
    const pkg = archives.get(path)
    res.writeHead(200, {
      'Content-Type': pkg ? 'application/octet-stream' : 'application/json; charset=utf-8',
      'Content-Length': data.length, 'Cache-Control': 'no-store',
    })
    if (pkg && req.method === 'GET') downloads.set(pkg, downloads.get(pkg) + data.length)
    res.end(req.method === 'HEAD' ? undefined : data)
  })
  server.listen(port, '127.0.0.1')
  await once(server, 'listening')
  try {
    const registry = 'http://127.0.0.1:' + server.address().port + '/'
    const index = await indexFromFiles(read, manifest, timestamp, { registry })
    const document = value => Buffer.from(JSON.stringify(value))
    files.set('/index.json', document(index))
    for (const { manifest: pkg, archive, integrity } of packages) {
      const { name, version } = pkg
      const filename = tarball(pkg)
      const metadata = { ...pkg, dist: { tarball: registry + filename, integrity } }
      files.set('/' + name, document({
        name, 'dist-tags': { latest: version }, versions: { [version]: metadata },
        time: { [version]: new Date(timestamp * 1000).toISOString() },
      }))
      files.set('/' + name + '/' + version, document(metadata))
      files.set('/' + name + '/latest', document(metadata))
      files.set('/' + filename, archive)
      archives.set('/' + filename, name)
      downloads.set(name, 0)
    }
    return { server, url: registry + 'index.json', registry, downloads }
  } catch (error) {
    server.close()
    throw error
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [stage, file, digest, ...extra] = process.argv.slice(2)
  const artifact = stage === '--artifact'
  if (!stage || extra.length || (artifact ? !file || !digest : file)) {
    throw new Error('Provide a development directory or --artifact <dsh-npm-preview.zip> <SHA-256>.')
  }
  const { url } = artifact ? await previewArtifact(resolve(file), digest) : await preview(resolve(stage))
  console.log('DSH / 插件 / 发现 / 添加索引源\n' + url)
  console.log('安装完成后按 Ctrl+C 停止本地预览。')
}
