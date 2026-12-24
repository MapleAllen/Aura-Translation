import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

const read = name => readFileSync(new URL('../' + name, import.meta.url), 'utf8');
const workflow = read('.github/workflows/windows.yml');
const config = JSON.parse(read('src-tauri/tauri.conf.json'));
const job = name => {
  const text = workflow.split('\n  ' + name + ':\n')[1];
  assert.ok(text, 'missing job ' + name);
  return text.split(/\n  [\w-]+:\n/)[0];
};

test('upstream protected tags submit exactly two archived batches by ID', () => {
  const submissions = workflow.match(/uses: signpath\/github-action-submit-signing-request@/gi) ?? [];
  assert.equal(submissions.length, 2, 'expected one application request and one installer request');
  for (const [, action] of workflow.matchAll(/uses:\s*([^\s]+)/g)) {
    assert.match(action, /@[a-f0-9]{40}$/, action);
  }
  assert.doesNotMatch(workflow, /PFX|Import-PfxCertificate|signCommand|archive:\s*false|skip-decompress:\s*true/i);
  const signer = job('sign');
  assert.match(signer, /github\.ref_protected/);
  assert.match(signer, /github\.repository == 'MapleAllen\/Aura-Translation'/);
  assert.match(signer, /startsWith\(github\.ref, 'refs\/tags\/v'\)/);
  assert.match(signer, /environment: windows-release/);
  assert.match(signer, /actions: read/);
  assert.doesNotMatch(signer, /contents: write|TAURI_SIGNING_PRIVATE_KEY/);
  assert.match(signer, /github-artifact-id: \$\{\{ needs\.prepare\.outputs\.apps-id \}\}/);
  assert.match(signer, /github-artifact-id: \$\{\{ steps\.installers\.outputs\.artifact-id \}\}/);
  assert.equal(signer.match(/wait-for-completion: true/g)?.length, 2);
  assert.equal(signer.match(/SIGNPATH_EXPECTED_SUBJECT: \$\{\{ vars\.SIGNPATH_EXPECTED_SUBJECT \}\}/g)?.length, 3);
  assert.equal(signer.match(/version: \$\{\{ toJSON\(needs\.prepare\.outputs\.version\) \}\}/g)?.length, 2);
});

test('build inputs stay isolated from signing credentials and release channels stay distinct', () => {
  for (const id of ['check', 'build', 'prepare']) {
    assert.doesNotMatch(job(id), /secrets\.|environment: windows-release|contents: write/);
  }
  assert.match(job('prepare'), /artifact-ids: \$\{\{ steps\.apps\.outputs\.artifact-id \}\}/);
  assert.match(job('prepare'), /test-signpath-pipeline\.ps1 -ApplicationBatch /);
  assert.match(job('prepare'), /test-bundle-signing\.ps1/);
  assert.equal(config.plugins.updater.requireSignedVersion, true);
  assert.equal(config.bundle.windows.signCommand, undefined);
  const draft = job('draft');
  assert.match(draft, /needs: sign/);
  assert.match(draft, /environment: windows-release/);
  assert.match(draft, /--verify-tag --draft/);
  assert.match(draft, /'--prerelease', '--latest=false'/);
  assert.equal(draft.match(/!contains\(github\.ref_name, '-rc\.'\)/g)?.length, 2);
  assert.doesNotMatch(draft, /SIGNPATH_API_TOKEN/);
});
