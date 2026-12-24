import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { appendFile, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { marketIndex, repository } from './market.mjs'
import { inspectPreview, previewVersion, root, stagePackage } from './package.mjs'
import { publishPreview } from './publish.mjs'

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
  for (const invalid of ['0.1.0', '1.0.0-rc.1', '0.1.0-dev.0']) assert.throws(() => previewVersion(invalid))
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

test('append package and index atomically without changing main or creating tags', async t => {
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
  git('commit', '--allow-empty', '-m', 'fixture')
  git('push', 'origin', 'main')
  const origin = { source: git('rev-parse', 'HEAD'), run: '7' }
  const m = await stagePackage(directory, binaries, origin)
  const { commit, indexCommit } = await publishPreview(cwd, directory, origin)
  const show = (sha, path) => git('--git-dir=' + remote, 'show', sha + ':' + path)
  const item = JSON.parse(show(indexCommit, 'index.json')).plugins[0].versions[0]
  assert.equal(item.version, m.version)
  assert.deepEqual(item.source, { type: 'git', url: repository, commit })
  for (const arch of m.cpu) assert.equal(show(commit, 'native/win32-' + arch + '/aura-dsh.exe'), 'fixture ' + arch)
  await assert.rejects(publishPreview(cwd, directory, origin), /duplicate/)
  assert.equal(git('--git-dir=' + remote, 'rev-parse', 'main'), origin.source)
  assert.equal(git('--git-dir=' + remote, 'tag'), '')
  assert.equal(git('--git-dir=' + remote, 'rev-parse', 'dsh-packages'), commit)
  assert.equal(git('--git-dir=' + remote, 'rev-parse', 'dsh-index'), indexCommit)
})

test('actions are pinned and distribution runs only in a separate guarded workflow', async () => {
  const workflow = name => readFile(join(root, '.github/workflows', name + '.yml'), 'utf8')
  const build = await workflow('dsh')
  const publish = await workflow('dsh-publish')
  for (const [, action] of (build + publish).matchAll(/uses:\s*(\S+)/g)) assert.match(action, /@[0-9a-f]{40}$/)
  assert.doesNotMatch(build, /secrets\.|contents: write|persist-credentials: true|windows-release/)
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
