import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const project = fileURLToPath(new URL('../', import.meta.url));

function releaseVersion(value) {
  if (typeof value !== 'string' || !/^(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)(?:-rc\.[1-9]\d*)?$/.test(value)
    || value.split(/\.|-rc\./).some(n => Number(n) > 65535)) {
    throw new Error('Expected X.Y.Z or X.Y.Z-rc.N with Windows-compatible components.');
  }
  return value;
}

export function versions(root = project, { set, tag } = {}) {
  const read = name => readFileSync(join(root, name), 'utf8');
  const files = ['package.json', 'package-lock.json', 'src-tauri/tauri.conf.json',
    'src-tauri/Cargo.toml', 'src-tauri/Cargo.lock'];
  const [pkg, lock, tauri, cargo, cargoLock] = files.map(read);
  const json = [pkg, lock, tauri].map(value => JSON.parse(value));
  const version = releaseVersion(json[0].version);
  const app = /^(\[package\]\r?\nname = "aura-translation"\r?\nversion = ")([^"]+)"/m;
  const entry = /^(\[\[package\]\]\r?\nname = "aura-translation"\r?\nversion = ")([^"]+)"/m;
  const refs = [json[1].version, json[1].packages[''].version, json[2].version,
    app.exec(cargo)?.[2], entry.exec(cargoLock)?.[2]];
  if (refs.some(value => value !== version)) throw new Error('Version mismatch in npm, Tauri or Cargo metadata.');
  if (tag !== undefined && tag !== 'v' + version) throw new Error('Tag must match v' + version);
  if (set === undefined) return version;
  releaseVersion(set);
  const next = [
    pkg.replace(/^  "version": "[^"]+"/m, '  "version": "' + set + '"'),
    lock.replace(/^  "version": "[^"]+"/m, '  "version": "' + set + '"')
      .replace(/^      "version": "[^"]+"/m, '      "version": "' + set + '"'),
    tauri.replace(/^  "version": "[^"]+"/m, '  "version": "' + set + '"'),
    cargo.replace(app, (_, prefix) => prefix + set + '"'),
    cargoLock.replace(entry, (_, prefix) => prefix + set + '"'),
  ];
  if (next.slice(0, 3).some(s => JSON.parse(s).version !== set)
    || JSON.parse(next[1]).packages[''].version !== set) throw new Error('Unexpected package layout.');
  files.forEach((file, i) => writeFileSync(join(root, file), next[i]));
  return versions(root);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [mode, value, ...extra] = process.argv.slice(2);
  if (extra.length || (mode !== undefined && (!['--tag', '--set'].includes(mode) || !value))) {
    throw new Error('Usage: node scripts/version.mjs [--tag vX.Y.Z[-rc.N] | --set X.Y.Z[-rc.N]]');
  }
  console.log(versions(project, mode === '--set' ? { set: value } : { tag: value }));
}
