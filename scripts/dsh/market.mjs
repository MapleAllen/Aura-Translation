// Generate the Discover index. Only the development preview opens a local
// server. Neither mode ships this script or handles translation requests.
import { createHash } from 'node:crypto'
import { readFile, stat } from 'node:fs/promises'
import { createServer } from 'node:http'
import { join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'
import { once } from 'node:events'
import { arches, nativeName } from '../../packages/host-sdk/native.js'

async function json(file) {
  return JSON.parse(await readFile(file, 'utf8'))
}

export const repository = 'https://github.com/MapleAllen/Aura-Translation'
export const indexPath = 'distribution/dsh/index.json'
export const indexUrl = 'https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/' + indexPath
export const npmRegistry = 'https://registry.npmjs.org/'

export async function marketIndex(directory, manifest, publishTimestamp, { registry, commit }) {
  if (commit !== undefined) {
    if (registry || !/^[a-f0-9]{40}$/.test(commit)) throw new Error('Expected a pinned Git package.')
  } else if (registry !== npmRegistry && !/^http:\/\/127\.0\.0\.1:\d+\/$/.test(registry)) {
    throw new Error('Unexpected npm registry.')
  }
  const texts = await Promise.all(['en', 'zh'].map(async lang =>
    (await json(join(directory, 'locale', lang + '.json'))).meta))
  const localize = key => ({ en: texts[0][key], zh: texts[1][key] })
  const icon = await readFile(join(directory, 'icon.svg'), 'base64')
  return {
    format: 1,
    title: registry && registry !== npmRegistry ? { en: 'Aura local preview', zh: 'Aura 本机预览' } :
      { en: 'Aura Translation · unsigned preview', zh: 'Aura Translation · 未签名预览版' },
    plugins: [{
      name: manifest.name,
      title: localize('title'),
      description: localize('description'),
      author: manifest.author,
      keywords: manifest.keywords,
      icon: 'data:image/svg+xml;base64,' + icon,
      homepage: manifest.homepage,
      repository: { url: manifest.homepage, directory: manifest.repository.directory },
      versions: [{
        version: manifest.version,
        publishTimestamp,
        source: registry ? { type: 'npm', registry } : { type: 'git', url: repository, commit },
        engines: manifest.engines,
      }],
    }],
  }
}

export async function preview(stage, port = 0) {
  const directory = join(stage, 'package')
  const manifest = await json(join(directory, 'package.json'))
  const { name, version } = manifest
  if (name !== 'dsh-aura-translation' || !/^\d+\.\d+\.\d+-dev\.\d+$/.test(version) || manifest.private !== true) {
    throw new Error('Select a local Aura development package.')
  }
  const file = name + '-' + version + '.tgz'
  const timestamp = Math.floor((await stat(join(stage, file))).mtimeMs / 1000)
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
    const index = await marketIndex(directory, manifest, timestamp, { registry })
    const document = value => Buffer.from(JSON.stringify(value))
    files.set('/index.json', document(index))
    const packages = [manifest]
    if (manifest.optionalDependencies) {
      for (const arch of arches) {
        const component = await json(join(stage, 'win32-' + arch, 'package.json'))
        if (component.name !== nativeName(name, arch) || component.version !== version ||
            manifest.optionalDependencies[component.name] !== version || component.private !== true) {
          throw new Error('Invalid local component.')
        }
        packages.push(component)
      }
    }
    for (const pkg of packages) {
      const name = pkg.name
      const filename = name + '-' + version + '.tgz'
      const archive = await readFile(join(stage, filename))
      const integrity = 'sha512-' + createHash('sha512').update(archive).digest('base64')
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
  const stage = process.argv[2]
  if (!stage) throw new Error('Provide the local-* directory printed by build.ps1.')
  const { url } = await preview(resolve(stage))
  console.log('DSH / 插件 / 发现 / 添加索引源\n' + url)
  console.log('安装完成后按 Ctrl+C 停止本地预览。')
}
