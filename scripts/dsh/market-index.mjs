// Shared by the live index, publication checks and the loopback preview.
// Reading metadata never needs to run package code.
import { readFile } from 'node:fs/promises'
import { join } from 'node:path'

export const repository = 'https://github.com/MapleAllen/Aura-Translation'
export const indexPath = 'distribution/dsh/index.json'
export const indexUrl = 'https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/' + indexPath
export const npmRegistry = 'https://registry.npmjs.org/'

export function marketIndex(directory, manifest, publishTimestamp, source) {
  return indexFromFiles(file => readFile(join(directory, file)), manifest, publishTimestamp, source)
}

export async function indexFromFiles(read, manifest, publishTimestamp, { registry, commit }) {
  if (commit !== undefined) {
    if (registry || !/^[a-f0-9]{40}$/.test(commit)) throw new Error('Expected a pinned Git package.')
  } else if (registry !== npmRegistry && !/^http:\/\/127\.0\.0\.1:\d+\/$/.test(registry)) {
    throw new Error('Unexpected npm registry.')
  }
  const texts = await Promise.all(['en', 'zh'].map(async lang =>
    JSON.parse(await read('locale/' + lang + '.json')).meta))
  const localize = key => ({ en: texts[0][key], zh: texts[1][key] })
  const icon = (await read('icon.svg')).toString('base64')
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
