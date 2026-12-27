// Stage a one-file index proposal before reserving its package version. The
// checkout is authenticated. No downloaded package code is executed.
import assert from 'node:assert/strict'
import { appendFile, mkdtemp, readFile, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'
import { inspectPreview, plugin, root } from './package.mjs'
import { indexPath, indexUrl, marketIndex, npmRegistry, repository } from './market-index.mjs'
import { git, main, newer, proposalPrefix, remoteRefs, tagPrefix, versionsAt } from './verify-index.mjs'

async function commitFiles(cwd, files, parent, message) {
  const tmp = await mkdtemp(join(tmpdir(), 'aura-git-index-'))
  try {
    const env = { ...process.env, GIT_INDEX_FILE: join(tmp, 'index') }
    if (parent) git(cwd, ['read-tree', parent], '', env)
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

function stageRefs(cwd, proposal, indexCommit, tag, commit) {
  // A server may reject a hidden ref before processing an atomic transaction.
  // Create the disposable branch first, then the immutable tag. Empty leases
  // require new refs. Never roll back a branch that someone else has changed.
  const push = (ref, value, expected = '') => git(cwd, ['push', '--no-follow-tags',
    '--force-with-lease=' + ref + ':' + expected, 'origin', value + ':' + ref])
  push(proposal, indexCommit)
  if (!commit) return
  try {
    push(tag, commit)
  } catch (error) {
    // A lost acknowledgement can look like a failed push. Do not discard
    // a valid proposal, or delete anything if the remote cannot be reached.
    const refs = remoteRefs(cwd, 'origin')
    if (refs.get(tag) === commit && refs.get(proposal) === indexCommit) return
    if (refs.get(proposal) === indexCommit) push(proposal, '', indexCommit)
    throw error
  }
}

export function publicationHistory(cwd, version, origin) {
  const refs = remoteRefs(cwd, 'origin')
  assert.equal(refs.get(main), origin.source, 'Refusing a stale build.')
  const history = versionsAt(cwd, origin.source, refs)
  for (const ref of refs.keys()) {
    assert.ok(!ref.startsWith(proposalPrefix), 'Close and remove the pending DSH index branch first.')
  }
  if (history.length) assert.ok(newer(version, history[0].version), 'Refusing a duplicate or older preview.')
  for (const ref of refs.keys()) {
    if (ref.startsWith(tagPrefix)) {
      assert.ok(newer(version, ref.slice(tagPrefix.length)), 'Refusing a duplicate or older preview.')
    }
  }
  return history
}

function reviewNote(origin) {
  return '\n\nUnsigned Windows x64 and ARM64 preview.\nSource ' + origin.source +
    '\nBuild ' + repository + '/actions/runs/' + origin.run
}

async function stageIndex(cwd, manifest, origin, history, target) {
  const { version } = manifest
  const description = manifest.name + '@' + version
  const proposal = proposalPrefix + version
  const { commit, receipt } = target
  const source = receipt ? { registry: npmRegistry } : { commit }
  const index = await marketIndex(plugin, manifest, Math.floor(Date.now() / 1000), source)
  if (receipt) index.plugins[0].versions[0].aura = receipt
  index.plugins[0].versions.push(...history)
  const indexCommit = await commitFiles(cwd, [[indexPath, JSON.stringify(index, null, 2) + '\n']],
    origin.source, 'List ' + description + ' in the DSH index\n\nPackage ' + (commit ?? 'npm') + reviewNote(origin))

  stageRefs(cwd, proposal, indexCommit, tagPrefix + version, commit)
  const compare = repository + '/compare/main...' + proposal.slice('refs/heads/'.length) + '?expand=1'
  return { version, commit, indexCommit, compare, indexUrl }
}

export async function proposeNpmIndex(cwd, manifest, origin, receipt) {
  const history = publicationHistory(cwd, manifest.version, origin)
  return stageIndex(cwd, manifest, origin, history, { receipt })
}

export async function publishPreview(cwd, directory, origin) {
  const { manifest, files } = await inspectPreview(directory, origin)
  const history = publicationHistory(cwd, manifest.version, origin)
  const contents = await Promise.all(files.map(async name => [name, await readFile(join(directory, name))]))
  const commit = await commitFiles(cwd, contents, null, 'Bundle ' + manifest.name + '@' + manifest.version + reviewNote(origin))
  return stageIndex(cwd, manifest, origin, history, { commit })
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
  await appendFile(e.GITHUB_STEP_SUMMARY, [
    '### DSH unsigned preview ' + result.version,
    '', '[Review the index pull request](' + result.compare + ')',
    '', '[Package](' + repository + '/tree/' + result.commit + ') · [Build](' + repository + '/actions/runs/' + e.BUILD_ID + ')',
    '', 'Merge only after the index check passes. Delete the temporary PR branch after merging.',
    '', 'Discover URL after merge — ' + result.indexUrl, '',
  ].join('\n'))
  console.log(JSON.stringify(result))
}
