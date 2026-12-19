import { readFileSync, readdirSync } from 'node:fs';
import { test } from 'node:test';
import assert from 'node:assert/strict';

const read = name => readFileSync(new URL('../' + name, import.meta.url), 'utf8');
const json = name => JSON.parse(read('src-tauri/' + name));
const config = json('tauri.conf.json');

test('Windows release identity and CSP keep network traffic inside native policy', () => {
  assert.equal(config.identifier, 'com.aura.translation');
  const directives = config.app.security.csp.split(';').map(s => s.trim().split(/\s+/));
  const connect = directives.find(([key]) => key === 'connect-src');
  assert.deepEqual(connect, ['connect-src', "'self'", 'ipc:', 'http://ipc.localhost', 'https://ipc.localhost']);
  for (const key of ['frame-src', 'object-src', 'base-uri', 'form-action']) {
    assert.deepEqual(directives.find(([k]) => k === key), [key, "'none'"]);
  }
});

test('every local window has its own minimal ACL with no raw plugin access', () => {
  const files = readdirSync(new URL('../src-tauri/capabilities/', import.meta.url)).filter(name => name.endsWith('.json'));
  const windows = config.app.windows.map(w => w.label).sort();
  assert.deepEqual(files.sort(), windows.map(label => label + '.json'));
  const rules = json('permissions/surfaces.json').permission;
  const commands = {};
  for (const label of windows) {
    const cap = json('capabilities/' + label + '.json');
    assert.deepEqual(cap.windows, [label]);
    assert.equal(cap.remote, undefined);
    assert.equal(cap.webviews, undefined);
    const rule = rules.find(r => r.identifier === label + '-commands');
    assert.ok(rule && cap.permissions.includes(rule.identifier));
    for (const permission of cap.permissions) {
      assert.ok(permission === rule.identifier || /^core:(window|event):allow-/.test(permission), permission);
      assert.ok(!/emit|allow-(set-|show|destroy|create)/.test(permission), permission);
    }
    commands[label] = rule.commands.allow;
    assert.ok(commands[label].includes('mark_ui_ready') && commands[label].includes('report_frontend_error'));
    assert.ok(!commands[label].includes('load_provider_api_key'));
    if (label !== 'settings') {
      assert.ok(!commands[label].some(c => /backup|diagnostics|folder|update|autostart|recover|save_config|settings_snapshot|delete_|discover_models/.test(c)));
    }
  }
  assert.deepEqual([...commands['selection-icon']].sort(), ['accept_selection', 'bubble_bounds', 'mark_ui_ready', 'report_frontend_error']);
  assert.ok(!commands.aura.some(c => /history|profile|clipboard$|config/.test(c) && c !== 'copy_result_to_clipboard'));
  assert.ok(!commands.settings.includes('translate_text'));
  assert.ok(commands.settings.includes('recover_data_file'));
  assert.ok(commands.translation.includes('translate_text'));
  const handlers = read('src-tauri/src/lib.rs').split('tauri::generate_handler![')[1].split('])')[0]
    .split('\n').filter(line => !line.includes('#[')).map(s => s.trim().replace(/,$/, '')).filter(Boolean);
  const registered = handlers.filter(s => !s.startsWith('guest_trial::')).map(s => s.split('::').at(-1));
  assert.deepEqual([...new Set(Object.values(commands).flat())].sort(), registered.sort());
  const extra = json('permissions/guest/commands.json').permission;
  assert.equal(extra.length, 2);
  for (const [label, id, command] of [
    ['settings', 'guest-status', 'get_guest_trial_status'],
    ['translation', 'guest-translate', 'guest_trial_translate'],
  ]) {
    const cap = json('capabilities/guest/' + label + '.json');
    assert.deepEqual(cap, { identifier: 'guest-' + label, windows: [label], permissions: [id] });
    assert.deepEqual(extra.find(r => r.identifier === id)?.commands, { allow: [command] });
    assert.ok(handlers.includes('guest_trial::' + command));
  }
});

test('official builds exclude the optional guest trial and avoid broadcasting settings', () => {
  const cargo = read('src-tauri/Cargo.toml');
  const lib = read('src-tauri/src/lib.rs');
  assert.match(cargo, /^guest-trial\s*=\s*\[\]/m);
  assert.doesNotMatch(cargo, /^default\s*=.*guest-trial/m);
  for (const item of ['mod guest_trial;', 'mod guest_endpoint;', 'guest_trial::guest_trial_translate,', 'guest_trial::get_guest_trial_status,']) {
    assert.ok(lib.replaceAll(/\s+/g, ' ').includes('#[cfg(feature = "guest-trial")] ' + item), item);
  }
  assert.doesNotMatch(lib, /app\.emit\("config-updated"/);
  assert.doesNotMatch(read('ui/lib/windowTranslation.ts'), /apiKey:|config\.api_key/);
});
