import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

type CapabilityFile = {
  windows: string[];
  permissions: string[];
};

const read = (name: string) => readFileSync(resolve(process.cwd(), name), 'utf8');
const grants = JSON.parse(read('src-tauri/permissions/surfaces.json')).permission as {
  identifier: string; commands: { allow: string[] };
}[];

const views = {
  settings: ['SettingsPanel.svelte', 'SettingsWindowView.svelte', 'DashboardService.svelte', 'windowPlacement.ts', 'translationHistory.ts', 'buildFeatures.ts'],
  translation: ['TranslationWindowView.svelte', 'TranslationPopup.svelte', 'windowPlacement.ts', 'translationHistory.ts', 'windowTranslation.ts'],
  aura: ['AuraBubble.svelte', 'windowTranslation.ts'],
  'selection-icon': ['SelectionIcon.svelte'],
};

describe('Tauri window capabilities', () => {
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
      expect(grant.commands.allow.slice().sort()).toEqual([...new Set(commands)].sort());
    });
  }
});
