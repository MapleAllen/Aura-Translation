import { test } from 'node:test';
import assert from 'node:assert/strict';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { tmpdir } from 'node:os';
import { versions } from './version.mjs';

test('version sync changes only Aura, checks both lock entries and rejects mismatched tags', t => {
  const root = mkdtempSync(join(tmpdir(), 'aura-version-'));
  t.after(() => {
    const path = realpathSync(root);
    assert.equal(dirname(path), realpathSync(tmpdir()));
    rmSync(path, { recursive: true, force: true });
  });
  mkdirSync(join(root, 'src-tauri'));
  const files = ['package.json', 'package-lock.json', 'src-tauri/Cargo.toml',
    'src-tauri/Cargo.lock', 'src-tauri/tauri.conf.json'];
  for (const file of files) copyFileSync(new URL('../' + file, import.meta.url), join(root, file));
  const originals = () => files.map(file => readFileSync(join(root, file), 'utf8'));
  const before = originals();
  const original = versions(root);
  versions(root, { set: '1.0.0-rc.1' });
  assert.equal(versions(root, { tag: 'v1.0.0-rc.1' }), '1.0.0-rc.1');
  assert.throws(() => versions(root, { tag: 'v1.0.0' }), /Tag/);
  versions(root, { set: '1.0.0-rc.2' });
  assert.equal(versions(root, { tag: 'v1.0.0-rc.2' }), '1.0.0-rc.2');
  versions(root, { set: '1.2.3' });
  assert.equal(versions(root, { tag: 'v1.2.3' }), '1.2.3');
  for (const tag of ['v1.2.4', '1.2.3', 'v1.2.3-rc.1']) assert.throws(() => versions(root, { tag }));
  for (const set of ['01.2.3', '1.2', '1.2.3.4', '1.0.65536', '3.1.2-rc', '1.0.0-rc.0', '1.0.0-rc.01',
    '1.0.0-rc.65536', '1.0.0-beta.1', '1.0.0-rc.1+build', '1.0.0-rc.1\n']) assert.throws(() => versions(root, { set }));
  versions(root, { set: original });
  assert.deepEqual(originals(), before);
  const lock = join(root, 'package-lock.json');
  const data = JSON.parse(readFileSync(lock));
  data.packages[''].version = 'wrong';
  writeFileSync(lock, JSON.stringify(data));
  assert.throws(() => versions(root), /mismatch/);
});
