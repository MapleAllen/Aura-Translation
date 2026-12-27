// Run with the Windows DSH desktop runtime in Node mode. No user profile,
// account, remote inference or live session is opened by this test.
import assert from 'node:assert/strict'
import { createRequire, registerHooks } from 'node:module'
import { dirname, join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'
import { once } from 'node:events'
import { execFile, spawn } from 'node:child_process'
import { promisify } from 'node:util'
import { mkdir, mkdtemp, readFile } from 'node:fs/promises'
import { indexUrl, npmRegistry, repository } from './market-index.mjs'
import { preview, previewArtifact } from './market.mjs'
import { inspectPreview, previewManifest, provenance, splitManifest, verifySources } from './package.mjs'
import { arches, nativeName, resolveNative } from '../../packages/host-sdk/native.js'

const stage = resolve(process.argv[2])
const anchor = pathToFileURL(join(dirname(process.execPath), 'resources', 'app.asar', 'dsh', 'package.json'))
const runtime = createRequire(anchor)
registerHooks({
  resolve(specifier, context, next) {
    if (specifier.startsWith('@deepseek-ai/')) {
      return next(specifier, { ...context, parentURL: anchor.href })
    }
    return next(specifier, context)
  },
})
const { marketInstallTarget, parseMarketIndex } = await import('@deepseek-ai/dsh-plugin-market-index')
const publicNpm = process.argv.includes('--public-npm')
const publicAt = process.argv.indexOf(publicNpm ? '--public-npm' : '--public')
const published = publicAt > 0
const artifactAt = process.argv.indexOf('--artifact')
const fromArtifact = artifactAt > 0
const install = process.argv.includes('--install')
if (fromArtifact) {
  assert.ok(!published && install && artifactAt > 2 && process.argv[artifactAt + 2],
    'Use <scratch directory> --artifact <ZIP> <SHA-256> --install for a local preview.')
}
const smoke = process.argv.includes('--smoke')
if (smoke) assert.ok(!publicNpm && (published || install), 'Use --smoke with --install or a pinned --public Git preview.')
const parameters = process.argv.slice(publicAt + 1)
const expectedCommit = published && !publicNpm ? parameters.shift() : null
const [source, run] = parameters
if (published && !publicNpm) assert.match(expectedCommit, /^[a-f0-9]{40}$/)
await mkdir(stage, { recursive: true })
let directory = join(stage, 'package')
let home
const { server, url, registry, downloads } = published
  ? { url: indexUrl, registry: publicNpm ? npmRegistry : undefined }
  : fromArtifact
    ? await previewArtifact(process.argv[artifactAt + 1], process.argv[artifactAt + 2])
    : await preview(stage)
const split = publicNpm || downloads?.size > 1
try {
  const response = await fetch(url, { redirect: 'error' })
  assert.equal(response.status, 200)
  const index = parseMarketIndex(await response.json(), url)
  const entry = index.plugins[0]
  const latest = entry.versions[0]
  const target = marketInstallTarget(entry.name, latest)
  assert.equal(entry.name, 'dsh-aura-translation')
  if (publicNpm) {
    assert.equal(target.spec, entry.name + '@' + latest.version)
    assert.equal(target.registry, npmRegistry)
    assert.equal(latest.version, (await previewManifest()).version)
    provenance(source, run)
  } else if (published) {
    assert.equal(target.spec, 'git+' + repository + '.git#' + expectedCommit)
    assert.match(latest.version, /-preview\.[1-9]\d*$/)
    assert.equal(target.registry, undefined)
    console.log('DSH accepted the public index and pinned Git target', target.spec)
  } else {
    assert.equal(target.registry, registry)
    assert.equal(target.spec, entry.name + '@' + entry.versions[0].version)
    const metadata = await (await fetch(registry + entry.name)).json()
    const dist = metadata.versions[entry.versions[0].version].dist
    const head = await fetch(dist.tarball, { method: 'HEAD' })
    assert.equal(head.status, 200)
    assert.ok(Number(head.headers.get('content-length')) > 0)
    assert.equal((await fetch(registry + 'package.json')).status, 404)
    assert.equal((await fetch(url, { method: 'POST' })).status, 404)
    console.log('DSH market schema and local tarball route passed')
  }
  if (published || install) {
    const host = JSON.parse(await readFile(new URL('node_modules/@deepseek-ai/dsh-desktop-host/package.json', anchor), 'utf8'))
    console.log('DSH', host.version, process.arch, entry.name + '@' + latest.version)
    // Keep all pnpm state and the newly-created test profile inside the stage.
    home = await mkdtemp(join(stage, 'check-'))
    const env = {
      ELECTRON_RUN_AS_NODE: '1', DSH_HOME: join(home, '.dsh'),
      USERPROFILE: home, HOME: home, APPDATA: join(home, 'roaming'), LOCALAPPDATA: join(home, 'local'),
      TEMP: home, TMP: home, CI: 'true', PATH: process.env.PATH,
      WINDIR: process.env.WINDIR, SystemRoot: process.env.SystemRoot, ComSpec: process.env.ComSpec,
      GIT_TERMINAL_PROMPT: '0', npm_config_userconfig: join(home, '.npmrc'),
      npm_config_fetch_retries: '0', npm_config_store_dir: join(home, 'store'),
      PNPM_HOME: join(home, 'pnpm'), XDG_CACHE_HOME: join(home, 'cache'),
    }
    if (registry) env.npm_config_registry = registry
    const profile = 'aura-check-' + home.split('check-').at(-1).toLowerCase()
    await mkdir(env.DSH_HOME)
    const cli = runtime.resolve('@deepseek-ai/dsh-desktop-host').replace(/index\.js$/, 'cli.js')
    await promisify(execFile)(process.execPath, ['--expose-internals', cli, 'plugin', '--profile', profile,
      'add', target.spec, ...(registry ? ['--registry', registry] : [])], { env, cwd: home, windowsHide: true, timeout: 180_000 })
    const dir = join(env.DSH_HOME, 'profiles', profile)
    const installed = JSON.parse(await readFile(join(dir, 'package.json'), 'utf8'))
    assert.ok(installed.dsh.profile.bundles.includes(entry.name))
    directory = join(dir, 'node_modules', entry.name)
    if (publicNpm) {
      const manifest = JSON.parse(await readFile(join(directory, 'package.json'), 'utf8'))
      const expected = splitManifest(await previewManifest(), provenance(source, run))
      for (const [key, value] of Object.entries(expected)) assert.deepEqual(manifest[key], value)
      await verifySources(directory)
      resolveNative(pathToFileURL(join(directory, 'index.js')), 'dsh')
      console.log('Verified installed npm plugin, build and selected native component')
    } else if (published) {
      const { manifest } = await inspectPreview(directory, { source, run })
      assert.equal(manifest.version, latest.version)
      assert.deepEqual(manifest.engines, latest.engines)
      console.log('Verified installed code, preview origin and checksums for both Windows architectures')
    } else if (split) {
      const installedMain = JSON.parse(await readFile(join(directory, 'package.json'), 'utf8'))
      assert.equal(installedMain.name, entry.name)
      assert.equal(installedMain.version, latest.version)
      const bytes = Object.fromEntries(downloads)
      console.log('Cold archive GET bytes', bytes)
      assert.ok(bytes[entry.name] > 0)
      for (const arch of arches) {
        const count = bytes[nativeName(entry.name, arch)]
        if (arch === process.arch) assert.ok(count > 0, 'Expected the native archive to be fetched.')
        else assert.equal(count, 0, 'Unexpected download of another architecture.')
      }
    }
    console.log('Installed the Discover target into an isolated DSH profile')
  }
} finally {
  if (server) {
    server.close()
    await once(server, 'close')
  }
}

const { createHarnessAdapter } = await import(pathToFileURL(join(directory, 'flash.js')))
const plugin = await import(pathToFileURL(join(directory, 'index.js')))
assert.equal(plugin.name, 'aura-translation')

const request = { type: 'translate', text: 'Cat 🐈', instruction: 'Translate into Chinese.\nUse this glossary:\nCat=猫' }
const provider = 'deepseek-account'
const model = 'deepseek-flash'
let calls = 0
let lookups = 0
let catalog = [{ id: model }]
let finish = 'stop'
let statusListener
const fiber = { state: 2 }
fiber.ctx = { fiber }
const options = { id: 'account', name: '@deepseek-ai/dsh-llm-deepseek-account' }
const ctx = {
  sessionData: {},
  loader: { entries: () => [{ options, fiber }] },
  on(name, listener, options) {
    assert.equal(name, 'internal/status')
    assert.deepEqual(options, { global: true })
    assert.equal(statusListener, undefined)
    statusListener = listener
    return () => { statusListener = undefined }
  },
  llm: {
    listProviders: () => [{ id: provider }],
    listConfigurableProviders: () => [{ provider, settingsNs: 'account', settingsPath: [] }],
    async listModels(id) { lookups++; assert.equal(id, provider); return catalog },
    async prepareCall(config) {
      assert.deepEqual(config, { provider, model, reasoningEffort: 'off', maxTokens: 8192 })
      return {
        config,
        async *stream(input) {
          calls++
          assert.equal(input.tools, undefined)
          assert.equal(input.system.startsWith(request.instruction), true)
          assert.deepEqual(input.messages, [{ role: 'user', content: [{ type: 'text', text: request.text }] }])
          yield { type: 'block-start', blockType: 'text', index: 0 }
          yield { type: 'text-delta', text: '猫', index: 0 }
          yield { type: 'block-end', block: { type: 'text', text: '猫🐈' }, index: 0 }
          yield { type: 'usage', usage: { inputTokens: 3, cacheReadTokens: 2, cacheWriteTokens: 1, outputTokens: 2 } }
          yield { type: 'finish', reason: { kind: finish } }
        },
      }
    },
  },
}
if (smoke) {
  const { smokeInstalled } = await import('./smoke-installed.mjs')
  const expectedDir = split ? nativeName('dsh-aura-translation', process.arch) : 'win32-' + process.arch
  await smokeInstalled(plugin, ctx, home, expectedDir)
  assert.equal(calls, 0)
  assert.equal(lookups, 0)
  console.log('Installed plugin: UI ready, idle model calls 0, outstanding child processes 0')
}
const adapter = createHarnessAdapter(ctx)
const signal = new AbortController().signal
await adapter.probe(signal)
assert.equal(calls, 0)
const chunks = []
const { usage } = await adapter.translate(request, signal, value => chunks.push(value))
assert.deepEqual(chunks, ['猫', '🐈'])
assert.deepEqual(usage, { prompt_tokens: 6, completion_tokens: 2, total_tokens: 8 })
assert.equal(calls, 1)
catalog = []
await assert.rejects(adapter.translate(request, signal, assert.fail), { message: 'account' })
catalog = [{ id: 'deepseek-pro' }]
await assert.rejects(adapter.translate(request, signal, assert.fail), { message: 'model' })
catalog = [{ id: model }]
const official = options.name
options.name = 'custom-llm'
await assert.rejects(adapter.translate(request, signal, assert.fail), { message: 'account' })
options.name = official
await assert.rejects(adapter.translate(request, AbortSignal.abort(), assert.fail), { name: 'AbortError' })
const prepare = ctx.llm.prepareCall
for (const code of ['ACCOUNT_SIGN_IN_REQUIRED', 'ACCOUNT_TOKEN_INVALID']) {
  ctx.llm.prepareCall = async () => { throw Object.assign(new Error('private detail'), { code }) }
  await assert.rejects(adapter.translate(request, signal, assert.fail), { message: 'account' })
}
for (const change of [{ provider: 'other' }, { model: 'deepseek-pro' }, { reasoningEffort: 'high' }]) {
  ctx.llm.prepareCall = async config => ({ config: { ...config, ...change }, stream: assert.fail })
  await assert.rejects(adapter.translate(request, signal, assert.fail), { message: 'model' })
}
// A provider can be withdrawn while the host is preparing a call.
ctx.llm.prepareCall = async (config, guard) => {
  fiber.state = 0
  statusListener(fiber, 2)
  guard.throwIfAborted()
  assert.fail('Account withdrawal must abort dispatch.')
}
await assert.rejects(adapter.translate(request, signal, assert.fail), { name: 'AbortError' })
fiber.state = 2
ctx.llm.prepareCall = prepare
assert.equal(calls, 1)
finish = 'max-tokens'
await assert.rejects(adapter.translate(request, signal, () => {}), { message: 'limit' })
assert.equal(statusListener, undefined)
assert.equal(calls, 2)
console.log('DSH in-memory sessions, block assembly, Flash-only dispatch and failure boundaries passed')

if (!published && !split) {
  const { connect } = await import(pathToFileURL(join(directory, 'host.js')))
  finish = 'stop'
  const child = spawn(join(directory, 'native/win32-' + process.arch + '/aura-dsh.exe'),
    ['--aura-companion', '--check-host-pipes'], { windowsHide: true, stdio: ['pipe', 'pipe', 'inherit'], timeout: 25_000 })
  const exit = once(child, 'close')
  const types = []
  const warnings = []
  const close = connect(child, {
    id: adapter.id,
    probe(signal) {
      types.push('probe')
      return adapter.probe(signal)
    },
    translate(message, signal, emit) {
      types.push('translate')
      assert.equal(message.text, 'Hello, world!')
      assert.match(message.instruction, /Chinese/)
      request.text = message.text
      request.instruction = message.instruction
      return adapter.translate(message, signal, emit)
    },
  }, code => warnings.push(code))
  const [exitCode] = await exit
  await close()
  assert.deepEqual(warnings, [])
  assert.equal(exitCode, 0)
  assert.deepEqual(types, ['probe', 'translate'])
  assert.equal(calls, 3)
  console.log('Bundled Windows child -> private pipes -> DSH test adapter -> native sample passed')
}
