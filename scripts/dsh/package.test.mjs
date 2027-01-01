import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { appendFile, mkdir, mkdtemp, readFile, realpath, rename, rm, symlink, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { pathToFileURL } from 'node:url'
import test from 'node:test'
import { indexPath, indexUrl, marketIndex, npmRegistry, repository } from './market-index.mjs'
import { preview, previewArtifact } from './market.mjs'
import { inspectPreview, packSplit, previewVersion, root, stagePackage, stageSplit } from './package.mjs'
import { proposeNpmIndex, publishPreview } from './publish.mjs'
import { checkArchives, prepareArchives } from './npm-preview.mjs'
import { filename, publishMissing, sri } from './npm-registry.mjs'
import { proposalPrefix, tagPrefix, verifyIndex } from './verify-index.mjs'
import { nativeName, resolveNative } from '../../packages/host-sdk/native.js'
import { startCompanion } from '@aura/host-sdk'

function image(arch) {
  const data = Buffer.alloc(256)
  data.write('MZ')
  data.writeUInt32LE(128, 0x3c)
  data.write('PE\0\0', 128)
  data.writeUInt16LE(arch === 'x64' ? 0x8664 : 0xaa64, 132)
  data.writeUInt16LE(0x20b, 152)
  data.write('Aura Translation for DSH (Rune)', 160, 'utf16le')
  return data
}

async function fixture(t) {
  const cwd = await mkdtemp(join(tmpdir(), 'aura-preview-test-'))
  t.after(() => rm(cwd, { recursive: true, force: true }))
  const binaries = {}
  for (const arch of ['x64', 'arm64']) {
    binaries[arch] = join(cwd, arch)
    await writeFile(binaries[arch], image(arch))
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
  assert.equal(m.dsh.bundle.patch, './cordis.patch.yml')
  assert.deepEqual(index.plugins[0].versions[0].engines, m.engines)
  assert.deepEqual(m.engines.dsh.split(' || '), ['>=0.3.0-rc.2 <0.4.0-0', '0.4.0-alpha.1', '0.4.0-rc.1'])
  assert.ok(m.peerDependencies['@deepseek-ai/cordis'].split(' || ').includes('4.3.0'))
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

test('a Windows executable with the right architecture but no Rune package identity cannot be staged', async t => {
  const { directory, binaries } = await fixture(t)
  await writeFile(binaries.x64, image('x64').fill(0, 160))
  await assert.rejects(stagePackage(directory, { x64: binaries.x64 }), /packaged Rune DSH/)
})

test('the developer package is single-architecture and resolves a local SDK with no install scripts', async t => {
  const { directory, binaries } = await fixture(t)
  const m = await stagePackage(directory, { arm64: binaries.arm64 })
  assert.deepEqual(m.cpu, ['arm64'])
  assert.match(m.version, /-dev\.0$/)
  assert.equal(m.imports['#aura-host'], './host.js')
  assert.deepEqual(await readFile(join(directory, 'native/win32-arm64/aura-dsh.exe')), image('arm64'))
  const entry = pathToFileURL(join(directory, 'index.js'))
  assert.equal(resolveNative(entry, 'dsh', 'win32', 'arm64'), await realpath(join(directory, 'native/win32-arm64/aura-dsh.exe')))
  for (const patch of [{ cpu: ['x64'] }, { os: ['linux'] }]) {
    await writeFile(join(directory, 'package.json'), JSON.stringify({ ...m, ...patch }))
    assert.throws(() => resolveNative(entry, 'dsh', 'win32', 'arm64'), { code: 'mismatch' })
  }
})

const json = async path => JSON.parse(await readFile(path, 'utf8'))

test('the development registry still serves private packages and counts GET bodies only', async t => {
  const { cwd, binaries } = await fixture(t)
  const main = await stageSplit(cwd, binaries)
  const packed = packSplit(cwd)
  const { server, registry, url, downloads } = await preview(cwd)
  t.after(() => server.close())
  const index = await (await fetch(url)).json()
  assert.equal(index.plugins[0].versions[0].version, main.version)
  const metadata = await (await fetch(registry + main.name)).json()
  const { tarball } = metadata.versions[main.version].dist
  assert.equal((await fetch(tarball, { method: 'HEAD' })).status, 200)
  assert.equal(downloads.get(main.name), 0)
  const bytes = await (await fetch(tarball)).arrayBuffer()
  assert.equal(bytes.byteLength, packed.find(item => item.name === main.name).size)
  assert.equal(downloads.get(main.name), bytes.byteLength)
  assert.equal((await fetch(registry + 'package.json')).status, 404)
})

test('a pinned Actions ZIP serves its own metadata and exact archives, never a broken set',
  { skip: process.platform !== 'win32' }, async t => {
    const { cwd, binaries, directory } = await fixture(t)
    const origin = { source: 'a'.repeat(40), run: '12' }
    await stagePackage(directory, binaries, origin)
    const stage = join(cwd, 'npm')
    const { packages, receipt } = await prepareArchives(stage, directory, origin)
    const zip = join(cwd, 'reviewed preview.zip')
    const files = [...packages.map(filename), 'receipt.json']
    const makeZip = async entries => {
      execFileSync(join(process.env.SystemRoot, 'System32', 'tar.exe'),
        ['--format=zip', '-cf', zip, ...entries], { cwd: stage, windowsHide: true })
      return 'sha256:' + createHash('sha256').update(await readFile(zip)).digest('hex')
    }
    const digest = await makeZip(files)
    await assert.rejects(previewArtifact(zip, '0'.repeat(64)), /differs from the Actions artifact/)
    const { server, registry, url, downloads } = await previewArtifact(zip, digest)
    t.after(() => server.close())
    const main = packages.at(-1)
    const { plugins } = await (await fetch(url)).json()
    assert.equal(plugins.length, 1)
    assert.equal(plugins[0].name, main.name)
    assert.match(plugins[0].title.zh, /未签名/)
    assert.deepEqual(plugins[0].versions[0].source, { type: 'npm', registry })
    assert.equal(plugins[0].versions[0].version, main.version)
    assert.deepEqual(plugins[0].versions[0].engines, main.engines)
    for (const pkg of packages) {
      const { dist, ...metadata } = await (await fetch(registry + pkg.name + '/' + pkg.version)).json()
      assert.deepEqual(metadata, pkg)
      assert.equal(dist.integrity, receipt.integrity[pkg.name])
      if (pkg.cpu.length === 1 && pkg.cpu[0] === 'arm64') continue
      const data = Buffer.from(await (await fetch(dist.tarball)).arrayBuffer())
      assert.deepEqual(data, await readFile(join(stage, filename(pkg))))
      assert.equal(downloads.get(pkg.name), data.length)
    }
    assert.equal(downloads.get(nativeName(main.name, 'arm64')), 0)
    assert.equal((await fetch(registry + 'receipt.json')).status, 404)
    await assert.rejects(previewArtifact(zip, await makeZip(files.slice(1))), /Unexpected preview ZIP contents/)
    await appendFile(join(stage, filename(packages[1])), 'changed')
    await assert.rejects(previewArtifact(zip, await makeZip(files)), /Archive differs from the receipt/)
  })

test('split packages pin one version and link only the host architecture', async t => {
  const { cwd, binaries, directory } = await fixture(t)
  await assert.rejects(stageSplit(cwd, { x64: binaries.x64 }), /Missing native/)
  const m = await stageSplit(cwd, binaries, { source: 'a'.repeat(40), run: '7' })
  assert.equal(m.private, undefined)
  assert.equal(m.scripts, undefined)
  assert.equal(m.files.includes('native'), false)
  await assert.rejects(readFile(join(directory, 'native/win32-x64/aura-dsh.exe')), { code: 'ENOENT' })
  assert.deepEqual(m.optionalDependencies, {
    'dsh-aura-translation-win32-x64': m.version, 'dsh-aura-translation-win32-arm64': m.version,
  })
  const modules = join(cwd, 'node_modules')
  await mkdir(modules)
  const installed = join(modules, m.name)
  await rename(directory, installed)
  const entry = pathToFileURL(join(installed, 'index.js'))
  for (const arch of ['x64', 'arm64']) {
    const pkg = join(cwd, 'win32-' + arch)
    const sub = await json(join(pkg, 'package.json'))
    assert.deepEqual(sub.cpu, [arch])
    assert.deepEqual(sub.os, ['win32'])
    assert.equal(sub.version, m.version)
    assert.equal(sub.scripts, undefined)
    assert.equal(sub.dsh, undefined)
    assert.deepEqual(sub.auraBuild, m.auraBuild)
    assert.equal(sub.name, nativeName(m.name, arch))
    const location = arch === 'x64' ? modules : join(installed, 'node_modules')
    await mkdir(location, { recursive: true })
    await symlink(pkg, join(location, sub.name), 'junction')
    assert.equal(resolveNative(entry, 'dsh', 'win32', arch), await realpath(join(pkg, 'aura-dsh.exe')))
  }
  assert.throws(() => resolveNative(entry, 'dsh', 'linux', 'x64'), { code: 'unsupported' })
  assert.throws(() => resolveNative(entry, 'dsh', 'win32', 'ia32'), { code: 'unsupported' })
})

test('missing, mismatched and corrupt components fail before spawn or account access, without fallback', async t => {
  const { cwd, binaries, directory } = await fixture(t)
  const m = await stageSplit(cwd, binaries)
  const entry = pathToFileURL(join(directory, 'index.js'))
  const locate = () => resolveNative(entry, 'dsh', 'win32', 'x64')
  const dir = join(cwd, 'win32-x64')
  const file = join(dir, 'aura-dsh.exe')
  const bundled = join(directory, 'native/win32-x64/aura-dsh.exe')
  await mkdir(dirname(bundled), { recursive: true })
  await writeFile(bundled, image('x64'))
  assert.throws(locate, { code: 'missing' })
  const warnings = []
  const adapter = { id: 'dsh', probe: assert.fail, translate: assert.fail }
  const supported = process.platform === 'win32' && ['x64', 'arm64'].includes(process.arch)
  assert.throws(() => startCompanion(entry, adapter, code => warnings.push(code)), { code: supported ? 'missing' : 'unsupported' })
  assert.equal(warnings.length, 1)
  const nested = join(directory, 'node_modules')
  await mkdir(nested)
  await symlink(dir, join(nested, nativeName(m.name, 'x64')), 'junction')
  const path = join(dir, 'package.json')
  const original = await json(path)
  for (const patch of [{ version: '1.2.3' }, { name: 'wrong' }, { cpu: ['arm64'] }, { os: ['linux'] }]) {
    await writeFile(path, JSON.stringify({ ...original, ...patch }))
    assert.throws(locate, { code: 'mismatch' })
  }
  await writeFile(path, JSON.stringify(original))
  for (const bytes of [Buffer.alloc(1), image('arm64'), Buffer.alloc(64, 0xff)]) {
    await writeFile(file, bytes)
    assert.throws(locate, { code: 'mismatch' })
  }
  await writeFile(file, Buffer.concat([image('x64'), Buffer.of(1)]))
  assert.throws(locate, { code: 'integrity' })
  await rm(file)
  await symlink(join(cwd, 'win32-arm64'), file, 'junction')
  assert.throws(locate, { code: 'mismatch' })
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
  for (const arch of m.cpu) assert.equal(bare('cat-file', '-s', commit + ':native/win32-' + arch + '/aura-dsh.exe'), '256')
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

function registryFixture() {
  const store = new Map()
  const published = []
  const request = async (url, options) => {
    assert.equal(options.redirect, 'error')
    assert.ok(url.startsWith(npmRegistry))
    return store.has(url) ? new Response(store.get(url)) : new Response(null, { status: 404 })
  }
  function put(pkg, bytes) {
    published.push(pkg.name)
    const url = npmRegistry + pkg.name
    const dist = { tarball: url + '/-/' + filename(pkg), integrity: sri(bytes) }
    store.set(url + '/' + pkg.version, JSON.stringify({ ...pkg, dist }))
    store.set(dist.tarball, bytes)
  }
  return { request, put, published, store }
}

test('npm publishes verified native archives first, can resume and appends a single reviewed npm index entry', async t => {
  const { cwd, origin, directory, m, bare, show, git } = await gitFixture(t, true)
  const stage = join(cwd, 'npm')
  const { packages, receipt } = await prepareArchives(stage, directory, origin)
  await checkArchives(stage, packages, receipt)
  const [x64, arm64, main] = packages
  assert.deepEqual(packages.map(pkg => pkg.name), [m.name + '-win32-x64', m.name + '-win32-arm64', m.name])
  const { request, put, store, published } = registryFixture()
  const publish = async pkg => put(pkg, await readFile(join(stage, filename(pkg))))
  await assert.rejects(publishMissing(packages, receipt, async pkg => {
    if (pkg === arm64) throw new Error('interrupted')
    await publish(pkg)
  }, request), /interrupted/)
  assert.deepEqual(published, [x64.name])
  await publishMissing(packages, receipt, publish, request)
  await publishMissing(packages, receipt, assert.fail, request)
  assert.deepEqual(published, [x64.name, arm64.name, main.name])
  const { indexCommit } = await proposeNpmIndex(cwd, main, origin, receipt)
  assert.equal(bare('rev-parse', 'main'), origin.source)
  assert.equal(bare('tag', '--list', tagPrefix.slice('refs/tags/'.length) + main.version), '')
  const doc = JSON.parse(show(indexCommit, indexPath))
  const [latest, prior] = doc.plugins[0].versions
  assert.deepEqual(latest.source, { type: 'npm', registry: npmRegistry })
  assert.equal(prior.source.type, 'git')
  assert.deepEqual(await verifyIndex(cwd, indexCommit, 'origin', request), { version: m.version, ...origin })
  const modify = async (edit, pattern) => {
    const changed = structuredClone(doc)
    edit(changed.plugins[0].versions[0])
    await writeFile(join(cwd, indexPath), JSON.stringify(changed))
    git('add', indexPath)
    const commit = git('commit-tree', git('write-tree'), '-p', origin.source, '-m', 'invalid release')
    await assert.rejects(verifyIndex(cwd, commit, 'origin', request), pattern)
  }
  await modify(item => { item.source.registry = 'https://untrusted.invalid/' }, /deep-equal/)
  await modify(item => { item.aura.source = '1'.repeat(40) }, /strictly equal/)
  await modify(item => { item.aura.integrity[main.name] = sri('different') }, /Version conflict/)
  store.set(npmRegistry + main.name + '/-/' + filename(main), Buffer.of(0))
  await assert.rejects(verifyIndex(cwd, indexCommit, 'origin', request), /Downloaded archive/)
  await appendFile(join(stage, filename(arm64)), 'changed')
  await assert.rejects(checkArchives(stage, packages, receipt), /Unexpected archive/)
})

test('npm preflight blocks conflicts and publication stops on failed readback', async () => {
  const packages = ['first', 'second', 'last'].map(name => ({ name, version: '1.0.0-preview.1' }))
  const receipt = { integrity: Object.fromEntries(packages.map(pkg => [pkg.name, sri(pkg.name)])) }
  const { request, put } = registryFixture()
  put(packages[1], 'foreign build')
  await assert.rejects(publishMissing(packages, receipt, assert.fail, request), /Version conflict/)
  await assert.rejects(publishMissing(packages, receipt, assert.fail, async () => new Response(null, { status: 503 })), /request failed/)
  const empty = registryFixture()
  const attempts = []
  await assert.rejects(publishMissing(packages, receipt, pkg => attempts.push(pkg.name), empty.request, async () => {}), /timed out/)
  assert.deepEqual(attempts, ['first'])
  empty.put(packages[2], 'last')
  await assert.rejects(publishMissing(packages, receipt, assert.fail, empty.request), /missing native/)
})

test('actions are pinned and distribution runs only in a separate guarded workflow', async () => {
  const workflow = name => readFile(join(root, '.github/workflows', name + '.yml'), 'utf8')
  const build = await workflow('dsh')
  const publish = await workflow('dsh-publish')
  const index = await workflow('dsh-index')
  const windows = await workflow('windows')
  const npm = await workflow('dsh-npm')
  for (const [, action] of (build + publish + index + npm).matchAll(/uses:\s*(\S+)/g)) assert.match(action, /@[0-9a-f]{40}$/)
  assert.match(npm, /default: check-only/)
  assert.match(npm, /\.head_sha == \$sha/)
  assert.match(npm, /github\.ref == 'refs\/heads\/main'/)
  assert.match(npm, /github\.repository_id == '1493949644'/)
  assert.doesNotMatch(npm, /secrets\.|pull_request|windows-release|NODE_AUTH_TOKEN|npm (ci|install)/)
  const [prepare, release, propose] = npm.split(/\n  (?:publish|propose):\n/)
  assert.doesNotMatch(prepare, /id-token: write|contents: write/)
  assert.match(release, /id-token: write/)
  assert.match(release, /artifact-ids: \$\{\{ needs.prepare.outputs.archive_id \}\}/)
  assert.match(release, /if: inputs\.operation == 'publish-npm-preview'/)
  assert.doesNotMatch(release, /contents: write|persist-credentials: true/)
  assert.match(propose, /needs: \[prepare, publish\]/)
  assert.match(propose, /contents: write/)
  assert.doesNotMatch(propose, /id-token: write/)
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
  const checks = await readFile(join(root, 'native/scripts/check.ps1'), 'utf8')
  assert.match(build, /run: \.\/native\/scripts\/check\.ps1 -Product DSH\s*$/m)
  assert.match(checks, /'DSH' \{ 'dsh-companion', 'dsh-package' \}/)
  assert.match(checks, /'--no-default-features', '--features', \$feature/)
  assert.match(checks, /cargo test @flags/)
  assert.doesNotMatch(build + checks, /webview2|tauri\/custom-protocol|vite\/bin|--all-features/i)
  assert.match(build, /aarch64-pc-windows-msvc/)
  assert.doesNotMatch(publish, /pull_request|gh release|secrets\.|windows-release|npm (ci|install|publish)/)
  assert.match(publish, /github\.ref == 'refs\/heads\/main'/)
  assert.match(publish, /github\.repository_id == '1493949644'/)
  assert.match(publish, /\.head_sha == \$sha/)
  assert.match(publish, /needs: origin/)
  assert.match(publish, /if: inputs\.operation == 'publish-unsigned-preview'/)
  assert.match(publish, /run-id: \$\{\{ inputs.build_id \}\}/)
})
