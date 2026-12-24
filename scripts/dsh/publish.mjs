// Append package and index commits together. Only the caller's Git checkout
// is authenticated. No code from the downloaded package is executed.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtemp, readFile, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'
import { inspectPreview, previewVersion, root } from './package.mjs'
import { marketIndex, repository } from './market.mjs'

const packages = 'refs/heads/dsh-packages'
const market = 'refs/heads/dsh-index'
const main = 'refs/heads/main'
const indexUrl = 'https://raw.githubusercontent.com/MapleAllen/Aura-Translation/dsh-index/index.json'
const oid = /^[0-9a-f]{40}$/

function git(cwd, args, input, env = process.env) {
  return execFileSync('git', args, {
    cwd, input, env, encoding: 'utf8', windowsHide: true, stdio: ['pipe', 'pipe', 'pipe'],
  }).trim()
}

async function commitFiles(cwd, files, parent, message) {
  const tmp = await mkdtemp(join(tmpdir(), 'aura-git-index-'))
  try {
    const env = { ...process.env, GIT_INDEX_FILE: join(tmp, 'index') }
    const entries = files.map(([name, content]) => {
      const hash = git(cwd, ['hash-object', '-w', '--stdin'], content)
      return '100644 ' + hash + '\t' + name + '\n'
    })
    git(cwd, ['update-index', '--index-info'], entries.join(''), env)
    const tree = git(cwd, ['write-tree'], '', env)
    return git(cwd, ['commit-tree', tree, ...(parent ? ['-p', parent] : [])], message + '\n')
  } finally {
    await rm(tmp, { recursive: true, force: true })
  }
}

function newer(version, previous) {
  const a = previewVersion(version)
  const b = previewVersion(previous)
  const i = a.findIndex((value, index) => value !== b[index])
  return i !== -1 && a[i] > b[i]
}

export async function publishPreview(cwd, directory, origin) {
  const { manifest, files } = await inspectPreview(directory, origin)
  const refs = new Map(git(cwd, ['ls-remote', '--refs', 'origin', main, packages, market])
    .split('\n').map(row => row.split(/\s+/).reverse()))
  assert.equal(refs.get(main), origin.source, 'Refusing a stale build.')
  assert.equal(refs.has(packages), refs.has(market), 'The preview branches diverged.')
  const history = []
  if (refs.has(market)) {
    git(cwd, ['fetch', '--no-tags', '--depth=1', 'origin', packages, market])
    const previous = JSON.parse(git(cwd, ['show', refs.get(market) + ':index.json']))
    assert.equal(previous.format, 1)
    assert.equal(previous.plugins.length, 1)
    assert.equal(previous.plugins[0].name, manifest.name)
    assert.equal(previous.plugins[0].versions[0].source.commit, refs.get(packages))
    for (const item of previous.plugins[0].versions) {
      assert.ok(newer(manifest.version, item.version), 'Refusing a duplicate or older preview.')
      assert.match(item.source.commit, oid)
      assert.deepEqual(item.source, { type: 'git', url: repository, commit: item.source.commit })
      history.push(item)
    }
  }

  const description = manifest.name + '@' + manifest.version
  const review = '\n\nReviewed unsigned preview payload and build provenance.\nSource ' + origin.source +
    '\nBuild ' + repository + '/actions/runs/' + origin.run
  const contents = await Promise.all(files.map(async name => [name, await readFile(join(directory, name))]))
  const commit = await commitFiles(cwd, contents, refs.get(packages), 'Bundle ' + description + ' for Windows x64 and ARM64' + review)
  const index = await marketIndex(directory, manifest, Math.floor(Date.now() / 1000), { commit })
  index.plugins[0].versions.push(...history)
  const readme = [
    '# Aura Translation · DSH 未签名预览版', '',
    '在 DeepSeek Harness 中启用自定义插件索引，在「发现」添加以下地址。', '', indexUrl, '',
    '安装前核对 Git 来源与提交。此包包含未签名的 Windows x64 和 ARM64 原生程序。授权翻译后会使用已登录账号余额。', '',
    'Unsigned preview for Windows x64 and ARM64. After consent, translation uses your signed-in DeepSeek account balance.', '',
    '- [' + description + '](' + repository + '/tree/' + commit + ')',
    '- [SHA-256](' + repository + '/blob/' + commit + '/SHA256SUMS.txt)',
    '- [Source](' + repository + '/tree/' + origin.source + '/plugins/dsh-aura-translation)',
    '- [Build](' + repository + '/actions/runs/' + origin.run + ')', '',
  ].join('\n')
  const indexCommit = await commitFiles(cwd, [
    ['index.json', JSON.stringify(index, null, 2) + '\n'], ['README.md', readme],
  ], refs.get(market), 'Pin ' + description + ' in the public DSH preview index\n\nPackage ' + commit + review)
  git(cwd, ['push', '--atomic', '--no-follow-tags', 'origin', commit + ':' + packages, indexCommit + ':' + market])
  return { version: manifest.version, commit, indexCommit, indexUrl }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const e = process.env
  assert.equal(e.GITHUB_EVENT_NAME, 'workflow_dispatch')
  assert.equal(e.GITHUB_REPOSITORY_ID, '1493949644')
  assert.equal(e.GITHUB_REF, main)
  assert.equal(e.PREVIEW_ACTION, 'publish-unsigned-preview')
  assert.equal(git(root, ['remote', 'get-url', '--push', 'origin']).replace(/\.git$/, ''), repository)
  assert.equal(git(root, ['rev-parse', 'HEAD']), e.GITHUB_SHA)
  const result = await publishPreview(root, resolve(process.argv[2]), { source: e.GITHUB_SHA, run: e.BUILD_ID })
  console.log(JSON.stringify(result))
}
