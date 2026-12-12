import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { createDefaultAppConfig, defaultDesktop, type DesktopPreferences } from './appConfig';
import {
  applyAppearance,
  DARK_THEME,
  FONT_STACKS,
  LIGHT_THEME,
  SURFACE_UTILITY_REPLACEMENTS,
  toSemanticSurfaceClasses,
} from './theme';

describe('window appearance', () => {
  const root = document.documentElement;
  const value = (name: string) => root.style.getPropertyValue(name);
  const apply = (overrides: Partial<DesktopPreferences>) =>
    applyAppearance({ ...createDefaultAppConfig(), desktop: { ...defaultDesktop(), ...overrides } });

  afterEach(() => apply({}));

  it.each([
    ['serif', 'SimSun'], ['宋体', 'SimSun'],
    ['mono', 'Consolas'], ['monospace', 'Consolas'], ['等宽字体', 'Consolas'],
  ])('uses local fonts for %s across body, titles and keyboard labels', (face, family) => {
    apply({ face });
    for (const token of ['--font-body', '--font-display', '--font-mono']) {
      expect(value(token)).toContain(family);
    }
    if (family === 'SimSun') {
      expect(value('--font-body')).toContain('Songti SC');
      expect(value('--font-body')).toContain('Noto Serif CJK SC');
    }
  });

  it('restores system defaults and rejects arbitrary persisted CSS', () => {
    apply({ face: 'serif', theme: 'dark', reduced: true, font: 26, opacity: 70 });
    expect(value('--font-body')).toContain('SimSun');
    expect(value('--aura-translation-size')).toBe('26px');
    expect(value('--aura-bubble-opacity')).toBe('70%');
    expect(root.classList.contains('reduced-motion')).toBe(true);

    apply({ face: 'system' });
    expect(value('--font-body')).toBe('');
    expect(value('--font-display')).toBe('');
    expect(value('--font-mono')).toBe('');
    expect(root.classList.contains('reduced-motion')).toBe(false);

    apply({ face: 'url(unknown)', theme: 'unknown', font: 0, opacity: 255 });
    expect(value('--font-body')).toBe('');
    expect(root.dataset.theme).toBe('system');
    expect(value('--aura-translation-size')).toBe('13px');
    expect(value('--aura-bubble-opacity')).toBe('100%');

    applyAppearance({ ...createDefaultAppConfig(), desktop: undefined });
    expect(value('--aura-translation-size')).toBe('17px');
    expect(value('--aura-bubble-opacity')).toBe('96%');
  });
});

function readAppCss(): string {
  return readFileSync(resolve(process.cwd(), 'ui/app.css'), 'utf8');
}

describe('theme palette', () => {
  it('defines the same tokens for both appearances', () => {
    // A token present only in the light palette would silently fall back to a light value in
    // dark mode, which is exactly the class of bug this check exists to prevent.
    expect(Object.keys(DARK_THEME).sort()).toEqual(Object.keys(LIGHT_THEME).sort());
  });

  it('never reuses a light value in the dark palette', () => {
    for (const [token, lightValue] of Object.entries(LIGHT_THEME)) {
      const darkValue = DARK_THEME[token as keyof typeof DARK_THEME];
      expect(darkValue, `${token} must differ between appearances`).not.toBe(lightValue);
    }
  });

  it('prefers the system font over bundled or Windows-first families', () => {
    for (const stack of [FONT_STACKS.body, FONT_STACKS.display]) {
      expect(stack.startsWith('-apple-system')).toBe(true);
      // A Microsoft-first stack was the previous default and must not lead any stack.
      expect(stack.indexOf('-apple-system')).toBeLessThan(stack.indexOf('Microsoft YaHei UI'));
    }
  });
});

describe('surface utility rewriting', () => {
  it('maps the longest matching utility before its shorter prefix', () => {
    expect(toSemanticSurfaceClasses('bg-white/68')).toBe('bg-aura-glass-hover');
    expect(toSemanticSurfaceClasses('hover:bg-white/60')).toBe('hover:bg-aura-glass-hover');
    expect(toSemanticSurfaceClasses('bg-white')).toBe('bg-aura-surface-strong');
  });

  it('leaves unrelated classes untouched', () => {
    expect(toSemanticSurfaceClasses('rounded-lg border border-aura-border')).toBe(
      'rounded-lg border border-aura-border',
    );
  });

  it('declares a replacement for every literal it is expected to remove', () => {
    for (const literal of Object.keys(SURFACE_UTILITY_REPLACEMENTS)) {
      expect(literal.startsWith('bg-white')).toBe(true);
    }
  });
});

describe('app.css', () => {
  it('declares dark appearance tokens', () => {
    const css = readAppCss();
    expect(css).toContain('prefers-color-scheme: dark');
    for (const token of Object.keys(DARK_THEME)) {
      expect(css, `${token} must appear in app.css`).toContain(token);
    }
  });

  it('uses the system font stacks', () => {
    const css = readAppCss();
    expect(css).toContain('-apple-system');
  });

  it('honours the reduced-motion preference', () => {
    expect(readAppCss()).toContain('prefers-reduced-motion');
  });
});

describe('component styling', () => {
  const components = [
    'SettingsPanel.svelte',
    'TranslationPopup.svelte',
    'NotificationCenter.svelte',
    'ProfileManager.svelte',
    'HistoryList.svelte',
    'TranslationWindowView.svelte',
    'AuraBubble.svelte',
    'SettingsWindowView.svelte',
    'LanguageSelector.svelte',
    'SkeletonLoader.svelte',
  ];

  it('keeps the dashboard and the two reading surfaces wired to the shared preferences', () => {
    const source = (file: string) => readFileSync(resolve(process.cwd(), 'ui/lib', file), 'utf8');
    const dashboard = source('dashboard.css');
    expect(dashboard).toMatch(/\.dashboard\s*\{[^}]*var\(--font-body\)/);
    expect(dashboard).toMatch(/\.dashboard \.wordmark\s*\{[^}]*var\(--font-display\)/);
    expect(readAppCss()).toMatch(/button,\s*input,\s*select,\s*option,\s*textarea\s*\{[^}]*font:\s*inherit/);
    const popup = source('TranslationPopup.svelte');
    expect(popup).toMatch(/textarea,\s*\.output\s*\{[^}]*font-size:\s*var\(--aura-translation-size/);
    expect(popup).not.toMatch(/textarea,\s*\.output\s*\{[^}]*font-size:\s*\d+px/);
    const bubble = source('AuraBubble.svelte');
    expect(bubble).toMatch(/\.body\s*\{[^}]*font-size:\s*var\(--aura-translation-size/);
    expect(bubble).toContain('var(--aura-bubble-opacity');
    expect(bubble).not.toContain('style:font-');
  });

  it('has no hardcoded light surfaces left in components', () => {
    for (const component of components) {
      const source = readFileSync(resolve(process.cwd(), 'ui/lib', component), 'utf8');
      expect(source, `${component} still uses a literal white surface`).not.toMatch(
        /bg-white(\/\d+)?/,
      );
    }
  });

  it('uses no arbitrary color literals in any component', () => {
    // The previous version of this test checked a hand-maintained list of literals, so a new
    // literal slipped through and shipped a light-only warning background that was unreadable in
    // dark mode. Scan for the whole category instead.
    const arbitraryColor = /(?:bg|text|border|from|to|via|ring|shadow|fill|stroke)-\[#[0-9a-fA-F]{3,8}\]/g;

    for (const component of components) {
      const source = readFileSync(resolve(process.cwd(), 'ui/lib', component), 'utf8');
      const found = source.match(arbitraryColor) ?? [];
      expect(
        found,
        `${component} must use semantic tokens, not arbitrary colors: ${found.join(', ')}`,
      ).toEqual([]);
    }
  });

  it('declares every token that replaces a former literal', () => {
    // The literals this change removed, and the tokens that must exist to stand in for them.
    const replacements = [
      '--color-aura-danger-surface',
      '--color-aura-warning',
      '--color-aura-warning-surface',
      '--color-aura-warning-border',
    ];
    for (const token of replacements) {
      expect(Object.keys(LIGHT_THEME)).toContain(token);
      expect(Object.keys(DARK_THEME)).toContain(token);
    }
  });
});
