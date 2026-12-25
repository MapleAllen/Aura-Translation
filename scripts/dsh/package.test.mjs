import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { appendFile, mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import test from 'node:test'
import { indexPath, indexUrl, marketIndex, repository } from './market.mjs'
import { inspectPreview, previewVersion, root, stagePackage } from './package.mjs'
import { publishPreview } from './publish.mjs'
import { proposalPrefix, tagPrefix, verifyIndex } from './verify-index.mjs'

async function fixture(t) {
  const cwd = await mkdtemp(join(tmpdir(), 'aura-preview-test-'))
  t.after(() => rm(cwd, { recursive: true, force: true }))
  const binaries = {}
  for (const arch of ['x64', 'arm64']) {
    binaries[arch] = join(cwd, arch)
    await writeFile(binaries[arch], 'fixture ' + arch)
  }
  return { cwd, binaries, directory: join(cwd, 'package') }
}

test('preview requires both native architectures, fixed commit and a prerelease', async t => {
  const { binaries, directory } = await fixture(t)
  const origin = { source: 'a'.repeat(40), run: '12' }
  await assert.rejects(stagePackage(directory, { x64: binaries.x64 }, origin), /Missing native/)
  for (const invalid of ['0.1.0', '1.0.0-rc.1', '0.1.0-dev.0', '1.0.0-preview.999999999999999999']) assert.throws(() => previewVersion(invalid))
  const m = await stagePackage(directory, binaries, origin)
  assert.equal(m.imports['#aura-host'], './host.js')
  assert.equal(m.scripts, undefined)
  assert.equal(m.private, true)
  const index = await marketIndex(directory, m, 123, { commit: 'f'.repeat(40) })
  assert.match(index.plugins[0].title.zh, /未签名/)
  assert.match(index.plugins[0].title.en, /unsigned preview/i)
  await assert.rejects(marketIndex(directory, m, 123, { commit: 'main' }), /pinned/)
  await assert.rejects(marketIndex(directory, m, 123, {}), /registry/)
  await assert.rejects(inspectPreview(directory, { ...origin, run: '99' }), /strictly deep-equal/)
  await appendFile(join(directory, 'native/win32-arm64/aura-dsh.exe'), 'changed')
  await assert.rejects(inspectPreview(directory, origin), /integrity/)
  await writeFile(join(directory, 'extra.cmd'), 'unexpected')
  await assert.rejects(inspectPreview(directory, origin), /Unexpected/)
})

test('the developer package is single-architecture and resolves a local SDK with no install scripts', async t => {
  const { directory, binaries } = await fixture(t)
  const m = await stagePackage(directory, { arm64: binaries.arm64 })
  assert.deepEqual(m.cpu, ['arm64'])
  assert.match(m.version, /-dev\.0$/)
  assert.equal(m.imports['#aura-host'], './host.js')
  assert.equal(await readFile(join(directory, 'native/win32-arm64/aura-dsh.exe'), 'utf8'), 'fixture arm64')
})

async function gitFixture(t, previous = false) {
  const { cwd, binaries, directory } = await fixture(t)
  // A fresh repository with a local-only bare remote. No GitHub access.
  const remote = join(cwd, 'remote.git')
  const git = (...args) => execFileSync('git', ['-c', 'protocol.allow=never', '-c', 'protocol.file.allow=always', ...args], {
    cwd, encoding: 'utf8', windowsHide: true, stdio: 'pipe',
  }).trim()
  git('init', '--bare', remote)
  git('init', '-b', 'main')
  git('config', 'user.name', 'test')
  git('config', 'user.email', 'test@example.org')
  git('config', 'commit.gpgsign', 'false')
  git('remote', 'add', 'origin', remote)
  git('config', 'protocol.allow', 'never')
  git('config', 'protocol.file.allow', 'always')
  await writeFile(join(cwd, 'README.md'), 'source')
  git('add', 'README.md')
  git('commit', '-m', 'fixture')
  if (previous) {
    const item = {
      version: '0.0.0-preview.1', publishTimestamp: 123,
      source: { type: 'git', url: repository, commit: git('rev-parse', 'HEAD') },
    }
    git('push', 'origin', 'HEAD:' + tagPrefix + item.version)
    await mkdir(dirname(join(cwd, indexPath)), { recursive: true })
    const prior = { format: 1, plugins: [{ name: 'dsh-aura-translation', versions: [item] }] }
    await writeFile(join(cwd, indexPath), JSON.stringify(prior))
    git('add', indexPath)
    git('commit', '-m', 'prior index')
  }
  git('push', 'origin', 'main')
  const origin = { source: git('rev-parse', 'HEAD'), run: '7' }
  const m = await stagePackage(directory, binaries, origin)
  const bare = (...args) => git('--git-dir=' + remote, ...args)
  const show = (sha, path) => bare('show', sha + ':' + path)
  return { git, bare, show, cwd, directory, origin, m }
}

test('create an isolated package tag and a reviewable index commit without changing main', async t => {
  const { git, bare, show, cwd, directory, origin, m } = await gitFixture(t)
  const { commit, indexCommit, compare } = await publishPreview(cwd, directory, origin)
  const item = JSON.parse(show(indexCommit, indexPath)).plugins[0].versions[0]
  assert.equal(item.version, m.version)
  assert.deepEqual(item.source, { type: 'git', url: repository, commit })
  for (const arch of m.cpu) assert.equal(show(commit, 'native/win32-' + arch + '/aura-dsh.exe'), 'fixture ' + arch)
  assert.equal(bare('rev-list', '--parents', '-n1', commit), commit)
  assert.equal(show(indexCommit, 'README.md'), 'source')
  assert.equal(bare('rev-parse', 'main'), origin.source)
  assert.equal(bare('for-each-ref', '--format=%(refname)'), [
    'refs/heads/main', proposalPrefix + m.version, tagPrefix + m.version,
  ].join('\n'))
  assert.equal(bare('rev-parse', tagPrefix + m.version), commit)
  assert.equal(bare('rev-parse', proposalPrefix + m.version), indexCommit)
  assert.equal(compare, repository + '/compare/main...publish/dsh/' + m.version + '?expand=1')
  assert.deepEqual(await verifyIndex(cwd, indexCommit, 'origin'), { version: m.version, commit, source: origin.source })
  await assert.rejects(publishPreview(cwd, directory, origin), /pending/)
  git('push', 'origin', ':' + proposalPrefix + m.version)
  await assert.rejects(publishPreview(cwd, directory, origin), /duplicate/)
})

test('the index must preserve history, package pins and reviewed metadata', async t => {
  const { git, bare, show, cwd, directory, origin, m } = await gitFixture(t, true)
  const { indexCommit } = await publishPreview(cwd, directory, origin)
  await verifyIndex(cwd, indexCommit, 'origin')
  const index = JSON.parse(show(indexCommit, indexPath))
  const versions = index.plugins[0].versions
  assert.equal(versions.length, 2)
  const checkChange = async (change, message) => {
    const altered = structuredClone(index)
    change(altered.plugins[0])
    await writeFile(join(cwd, indexPath), JSON.stringify(altered))
    git('add', indexPath)
    const changed = git('commit-tree', git('write-tree'), '-p', origin.source, '-m', 'tampered')
    await assert.rejects(verifyIndex(cwd, changed, 'origin'), message)
  }
  await checkChange(item => item.versions.pop(), /remain unchanged/)
  await checkChange(item => item.versions.reverse(), /version order/)
  await checkChange(item => { item.title.zh = 'changed' }, /reviewed plugin metadata/)
  await checkChange(item => { item.versions[0].source.url += '/untrusted' }, /deep-equal/)
  bare('update-ref', tagPrefix + m.version, origin.source)
  await assert.rejects(verifyIndex(cwd, indexCommit, 'origin'), /mismatched package tag/)
})

test('server rejection of either ref leaves no orphan, and a stale build cannot publish', async t => {
  const { git, bare, cwd, directory, origin } = await gitFixture(t)
  for (const hidden of [proposalPrefix, 'refs/tags/']) {
    bare('config', 'receive.hideRefs', hidden)
    await assert.rejects(publishPreview(cwd, directory, origin), /git push/)
    assert.equal(bare('for-each-ref', '--format=%(refname)'), 'refs/heads/main')
  }
  bare('config', '--unset', 'receive.hideRefs')
  git('commit', '--allow-empty', '-m', 'newer main')
  git('push', 'origin', 'main')
  await assert.rejects(publishPreview(cwd, directory, origin), /stale build/)
})

test('actions are pinned and distribution runs only in a separate guarded workflow', async () => {
  const workflow = name => readFile(join(root, '.github/workflows', name + '.yml'), 'utf8')
  const build = await workflow('dsh')
  const publish = await workflow('dsh-publish')
  const index = await workflow('dsh-index')
  const windows = await workflow('windows')
  for (const [, action] of (build + publish + index).matchAll(/uses:\s*(\S+)/g)) assert.match(action, /@[0-9a-f]{40}$/)
  assert.doesNotMatch(build, /secrets\.|contents: write|persist-credentials: true|windows-release/)
  assert.doesNotMatch(index, /secrets\.|contents: write|persist-credentials: true|windows-release|npm (ci|install|publish)/)
  assert.match(index, /fetch-depth: 2/)
  assert.match(index, /node scripts\/dsh\/verify-index\.mjs/)
  for (const file of [build, windows]) assert.ok(file.includes("paths-ignore: ['" + indexPath + "']"))
  assert.ok(index.includes("paths: ['" + indexPath + "']"))
  for (const readme of ['README.md', 'plugins/dsh-aura-translation/README.md']) {
    assert.ok((await readFile(join(root, readme), 'utf8')).includes(indexUrl))
  }
  assert.match(build, /-PreviewNative/)
  assert.match(build, /aarch64-pc-windows-msvc/)
  assert.doesNotMatch(publish, /pull_request|gh release|secrets\.|windows-release|npm (ci|install|publish)/)
  assert.match(publish, /github\.ref == 'refs\/heads\/main'/)
  assert.match(publish, /github\.repository_id == '1493949644'/)
  assert.match(publish, /\.head_sha == \$sha/)
  assert.match(publish, /needs: origin/)
  assert.match(publish, /if: inputs\.operation == 'publish-unsigned-preview'/)
  assert.match(publish, /run-id: \$\{\{ inputs.build_id \}\}/)
})
