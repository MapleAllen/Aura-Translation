import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdtempSync, readFileSync, writeFileSync, realpathSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { distribution } from './distribution.mjs';

function fixture(t) {
  const root = mkdtempSync(join(tmpdir(), 'aura-distribution-'));
  t.after(() => {
    const path = realpathSync(root);
    assert.equal(dirname(path), realpathSync(tmpdir()));
    rmSync(path, { recursive: true, force: true });
  });
  const records = [];
  const add = (file, data) => {
    writeFileSync(join(root, file), data);
    records.push(createHash('sha256').update(data).digest('hex') + '  ' + file);
  };
  const platforms = {};
  for (const [arch, platform] of [['x64', 'windows-x86_64'], ['arm64', 'windows-aarch64']]) {
    const stem = 'Aura-Translation_1.0.0_' + arch;
    const file = stem + '-setup.exe';
    const signature = 'test-' + arch;
    add(file, 'setup ' + arch);
    add(file + '.sig', signature);
    add(stem + '-scoop.exe', 'app ' + arch);
    platforms[platform] = { signature, url: 'https://github.com/MapleAllen/Aura-Translation/releases/download/v1.0.0/' + file };
  }
  add('latest.json', JSON.stringify({ version: '1.0.0', platforms }));
  writeFileSync(join(root, 'SHA256SUMS.txt'), records.join('\r\n') + '\r\n');
  return root;
}

test('maps each Windows installer and standalone app to its own architecture and digest', (t) => {
  const root = fixture(t);
  const { winget, scoop } = distribution(root, join(root, 'out'), '1.0.0');
  const installer = readFileSync(join(winget, 'MapleAllen.AuraTranslation.installer.yaml'), 'utf8');
  const manifest = JSON.parse(readFileSync(scoop, 'utf8'));
  for (const [arch, scoopArch] of [['x64', '64bit'], ['arm64', 'arm64']]) {
    const hash = name => createHash('sha256').update(name + ' ' + arch).digest('hex');
    assert.ok(installer.includes('Architecture: ' + arch));
    assert.ok(installer.includes('InstallerSha256: ' + hash('setup').toUpperCase()));
    assert.equal(manifest.architecture[scoopArch].hash, hash('app'));
    assert.ok(manifest.architecture[scoopArch].url.endsWith(arch + '-scoop.exe#/aura-translation-scoop.exe'));
  }
});

test('aborts on missing files, mixed versions, modified files or unsafe output names', (t) => {
  const root = fixture(t);
  const generate = version => distribution(root, join(root, 'out'), version);
  assert.throws(() => generate('1.0.0-rc.1'), /Invalid version/);
  assert.throws(() => generate('1.2.0'));
  assert.throws(() => generate('../outside'));
  writeFileSync(join(root, 'Aura-Translation_1.0.0_x64-setup.exe'), 'changed');
  assert.throws(() => generate('1.0.0'), /digest/i);
  rmSync(join(root, 'Aura-Translation_1.0.0_x64-setup.exe'));
  assert.throws(() => generate('1.0.0'));
});
