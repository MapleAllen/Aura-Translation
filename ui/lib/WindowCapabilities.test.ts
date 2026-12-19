import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

type CapabilityFile = {
  windows: string[];
  permissions: string[];
};

const read = (name: string) => readFileSync(resolve(process.cwd(), name), 'utf8');
const permissions = (name: string) => JSON.parse(read('src-tauri/permissions/' + name)).permission as {
  identifier: string; commands: { allow: string[] };
}[];
const grants = permissions('surfaces.json');
const guestGrants = permissions('guest/commands.json');

const views = {
  settings: ['SettingsPanel.svelte', 'SettingsWindowView.svelte', 'DashboardService.svelte', 'windowPlacement.ts', 'translationHistory.ts', 'buildFeatures.ts'],
  translation: ['TranslationWindowView.svelte', 'TranslationPopup.svelte', 'windowPlacement.ts', 'translationHistory.ts', 'windowTranslation.ts'],
  aura: ['AuraBubble.svelte', 'windowTranslation.ts'],
  'selection-icon': ['SelectionIcon.svelte'],
};

describe('Tauri window capabilities', () => {
  it('keeps both guest commands out of the default permissions', () => {
    const allowed = grants.flatMap(item => item.commands.allow);
    expect(allowed).not.toContain('get_guest_trial_status');
    expect(allowed).not.toContain('guest_trial_translate');
    expect(allowed).toContain('trial_translate');
  });

  for (const [label, files] of Object.entries(views)) {
    it(`permits only the commands used by the ${label} window`, () => {
      const cap = JSON.parse(read(`src-tauri/capabilities/${label}.json`)) as CapabilityFile;
      expect(cap.windows).toEqual([label]);
      expect(cap.permissions.includes('core:window:allow-close')).toBe(label === 'settings');
      expect(cap.permissions.includes('core:window:allow-start-resize-dragging')).toBe(label === 'translation');
      expect(cap.permissions.includes('core:window:allow-hide')).toBe(label === 'aura' || label === 'selection-icon');
      const grant = grants.find(item => cap.permissions.includes(item.identifier))!;
      const components = [...files.map(file => read('ui/lib/' + file)), read('ui/routes/+layout.svelte')];
      const commands = components.flatMap(code =>
        [...code.matchAll(/\binvoke(?:<[^;()]+?>)?\(\s*['"]([a-z_]+)['"]/g)].map(match => match[1]),
      );
      const allowed = grant.commands.allow.slice();
      if (label === 'settings' || label === 'translation') {
        const guest = JSON.parse(read(`src-tauri/capabilities/guest/${label}.json`)) as CapabilityFile;
        expect(guest.windows).toEqual([label]);
        expect(guest.permissions).toEqual([label === 'settings' ? 'guest-status' : 'guest-translate']);
        const extra = guestGrants.find(item => guest.permissions.includes(item.identifier))!;
        allowed.push(...extra.commands.allow);
      }
      expect(allowed.sort()).toEqual([...new Set(commands)].sort());
    });
  }
});
