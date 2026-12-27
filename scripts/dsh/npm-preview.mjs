// Only invoked from dsh-npm.yml. No install, lifecycle scripts, or downloaded
// package code in any job. Git write and npm OIDC live in different jobs.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { appendFile, lstat, mkdir, readFile, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'
import { arches } from '../../packages/host-sdk/native.js'
import { npmRegistry, repository } from './market-index.mjs'
import { filename, missingPackages, publishMissing, releasePackages, sri } from './npm-registry.mjs'
import { packSplit, previewManifest, root, stageVerifiedSplit } from './package.mjs'
import { proposeNpmIndex, publicationHistory } from './publish.mjs'
import { git, main } from './verify-index.mjs'

export async function prepareArchives(stage, directory, origin) {
  await mkdir(stage)
  const main = await stageVerifiedSplit(stage, directory, origin)
  const packed = packSplit(stage)
  const receipt = { ...origin, integrity: Object.fromEntries(packed.map(item => [item.name, item.integrity])) }
  const packages = await releasePackages(receipt, origin)
  assert.equal(packed.length, arches.length + 1)
  for (const pkg of packages) {
    const item = packed.find(entry => entry.name === pkg.name)
    assert.equal(item.version, main.version)
    assert.equal(item.filename, filename(pkg))
    const files = pkg.files.flatMap(file => file === 'locale' ? ['locale/en.json', 'locale/zh.json'] : file)
    assert.deepEqual(item.files.map(file => file.path).sort(), [...files, 'package.json'].sort())
  }
  await writeFile(join(stage, 'receipt.json'), JSON.stringify(receipt, null, 2) + '\n')
  return { packages, receipt }
}

export async function checkArchives(stage, packages, receipt) {
  for (const pkg of packages) {
    const file = join(stage, filename(pkg))
    const stat = await lstat(file)
    assert.ok(stat.isFile() && stat.size <= 64 * 1024 * 1024)
    assert.equal(sri(await readFile(file)), receipt.integrity[pkg.name], 'Unexpected archive ' + pkg.name)
  }
}

async function run(step) {
  const env = process.env
  assert.equal(env.GITHUB_EVENT_NAME, 'workflow_dispatch')
  assert.equal(env.GITHUB_REPOSITORY_ID, '1493949644')
  assert.equal(env.GITHUB_REF, main)
  assert.equal(env.GITHUB_WORKFLOW_REF, 'MapleAllen/Aura-Translation/.github/workflows/dsh-npm.yml@' + main)
  assert.equal(git(root, ['remote', 'get-url', '--push', 'origin']).replace(/\.git$/, ''), repository)
  assert.equal(git(root, ['rev-parse', 'HEAD']), env.GITHUB_SHA)
  const origin = { source: env.GITHUB_SHA, run: env.BUILD_ID }
  const stage = join(root, 'artifacts/dsh/npm')
  if (step === 'prepare') {
    const manifest = await previewManifest()
    publicationHistory(root, manifest.version, origin)
    const { packages, receipt } = await prepareArchives(stage, join(root, 'artifacts/dsh/verified'), origin)
    const missing = await missingPackages(packages, receipt)
    await appendFile(env.GITHUB_OUTPUT, 'receipt=' + JSON.stringify(receipt) + '\n')
    await appendFile(env.GITHUB_STEP_SUMMARY, [
      '### Unsigned npm preview ' + manifest.version, '',
      'Source ' + origin.source + ' · [Build](' + repository + '/actions/runs/' + origin.run + ')', '',
      ...packages.map(pkg => '- ' + pkg.name + (missing.includes(pkg) ? ' (pending)' : ' (identical)') +
        ' `' + receipt.integrity[pkg.name] + '`'), '',
    ].join('\n'))
    return
  }
  assert.equal(env.PREVIEW_ACTION, 'publish-npm-preview')
  const receipt = JSON.parse(env.REVIEWED_RECEIPT)
  const packages = await releasePackages(receipt, origin)
  const manifest = packages.at(-1)
  if (step === 'publish') {
    assert.ok(env.ACTIONS_ID_TOKEN_REQUEST_URL && env.ACTIONS_ID_TOKEN_REQUEST_TOKEN)
    assert.ok(!env.NODE_AUTH_TOKEN && !env.NPM_TOKEN)
    await checkArchives(stage, packages, receipt)
    publicationHistory(root, manifest.version, origin)
    await publishMissing(packages, receipt, pkg => {
      assert.equal(git(root, ['ls-remote', 'origin', main]).split(/\s+/)[0], origin.source, 'Stale main.')
      execFileSync('npm', ['publish', join(stage, filename(pkg)), '--registry', npmRegistry,
        '--access', 'public', '--tag', 'preview', '--ignore-scripts', '--provenance'], { cwd: stage, stdio: 'inherit' })
    })
    return
  }
  assert.equal(step, 'propose')
  const { compare } = await proposeNpmIndex(root, manifest, origin, receipt)
  await appendFile(env.GITHUB_STEP_SUMMARY, '[Review the npm index pull request](' + compare + ')\n')
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) await run(process.argv[2])
