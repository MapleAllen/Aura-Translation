import { createHash } from 'node:crypto';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { versions } from './version.mjs';

const repo = 'https://github.com/MapleAllen/Aura-Translation';
const id = 'MapleAllen.AuraTranslation';
const schemaVersion = '1.10.0';
const binary = 'aura-translation-scoop.exe';

export function distribution(source, output, version) {
  if (!/^(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)$/.test(version)
      || version.split('.').some(n => Number(n) > 65535)) throw new Error('Invalid version.');
  const sums = readFileSync(join(source, 'SHA256SUMS.txt'), 'utf8').trim().split(/\r?\n/);
  const digest = name => {
    const bytes = readFileSync(join(source, name));
    const hash = createHash('sha256').update(bytes).digest('hex');
    if (!bytes.length || sums.filter(line => line.endsWith('  ' + name)).length !== 1
      || !sums.includes(hash + '  ' + name)) throw new Error('Missing or incorrect digest for ' + name);
    return hash;
  };
  digest('latest.json');
  const feed = JSON.parse(readFileSync(join(source, 'latest.json'), 'utf8'));
  if (feed.version !== version) throw new Error('Release version mismatch.');
  const base = repo + '/releases/download/v' + version + '/';
  const installers = [];
  const architecture = {};
  for (const [arch, platform, scoopArch] of [
    ['x64', 'windows-x86_64', '64bit'], ['arm64', 'windows-aarch64', 'arm64'],
  ]) {
    const stem = 'Aura-Translation_' + version + '_' + arch;
    const name = stem + '-setup.exe';
    const app = stem + '-scoop.exe';
    const item = feed.platforms[platform];
    digest(name + '.sig');
    if (item?.url !== base + name || !item.signature
        || item.signature !== readFileSync(join(source, name + '.sig'), 'utf8').trim()) {
      throw new Error('Unexpected release URL or signature for ' + platform);
    }
    installers.push('  - Architecture: ' + arch, '    InstallerUrl: ' + item.url,
      '    InstallerSha256: ' + digest(name).toUpperCase());
    architecture[scoopArch] = { url: base + app + '#/' + binary, hash: digest(app) };
  }
  const winget = join(output, 'winget', 'manifests', 'm', 'MapleAllen', 'AuraTranslation', version);
  const bucket = join(output, 'scoop', 'bucket');
  mkdirSync(winget, { recursive: true });
  mkdirSync(bucket, { recursive: true });
  const yaml = (suffix, type, lines) => {
    const header = '# yaml-language-server: $schema=https://aka.ms/winget-manifest.' + type + '.' + schemaVersion + '.schema.json';
    const data = [header, '', 'PackageIdentifier: ' + id, 'PackageVersion: ' + version, ...lines,
      'ManifestType: ' + type, 'ManifestVersion: ' + schemaVersion, ''];
    writeFileSync(join(winget, id + suffix + '.yaml'), data.join('\n'));
  };
  yaml('', 'version', ['DefaultLocale: zh-CN']);
  yaml('.installer', 'installer', [
    'InstallerType: nullsoft', 'Scope: user', 'UpgradeBehavior: install',
    'InstallerSwitches:', '  Silent: /S', '  SilentWithProgress: /P', '  Upgrade: /UPDATE',
    'AppsAndFeaturesEntries:', '  - DisplayName: Aura Translation', '    Publisher: aura',
    'Installers:', ...installers,
  ]);
  yaml('.locale.zh-CN', 'defaultLocale', [
    'PackageLocale: zh-CN', 'Publisher: MapleAllen', 'PublisherUrl: https://github.com/MapleAllen',
    'PublisherSupportUrl: ' + repo + '/issues', 'PackageName: Aura Translation',
    'PackageUrl: ' + repo, 'License: MIT', 'LicenseUrl: ' + repo + '/blob/v' + version + '/LICENSE',
    'ShortDescription: 支持划词、剪贴板和全局快捷键的本地优先桌面翻译工具。',
    'Moniker: aura-translation', 'ReleaseNotesUrl: ' + repo + '/releases/tag/v' + version,
  ]);
  yaml('.locale.en-US', 'locale', [
    'PackageLocale: en-US', 'Publisher: MapleAllen', 'PackageName: Aura Translation', 'License: MIT',
    'ShortDescription: A local-first desktop translator for selected or copied text and global shortcuts.',
  ]);
  const scoop = join(bucket, 'aura-translation.json');
  const url = repo + '/releases/download/v$version/Aura-Translation_$version_';
  const manifest = {
    version, description: 'Local-first desktop translator for Windows.', homepage: repo, license: 'MIT',
    notes: 'Requires the Microsoft Edge WebView2 Runtime. Exit Aura before updating via Scoop.',
    architecture, bin: [[binary, 'aura-translation']], shortcuts: [[binary, 'Aura Translation']],
    checkver: { github: repo },
    autoupdate: {
      architecture: {
        '64bit': { url: url + 'x64-scoop.exe#/' + binary },
        arm64: { url: url + 'arm64-scoop.exe#/' + binary },
      },
      hash: { url: repo + '/releases/download/v$version/SHA256SUMS.txt' },
    },
  };
  writeFileSync(scoop, JSON.stringify(manifest, null, 4) + '\n');
  return { winget, scoop };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const root = fileURLToPath(new URL('../artifacts/', import.meta.url));
  const version = versions();
  const tag = 'v' + version;
  console.log(JSON.stringify(distribution(join(root, tag), join(root, 'distribution', tag), version)));
}
