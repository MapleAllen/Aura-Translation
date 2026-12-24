import { setInterfaceLanguage } from './i18n.svelte';
import { defaultDesktop, type AppConfig } from './appConfig';
/**
 * Appearance tokens for the Aura shell.
 *
 * The proposal requires system-font priority and light/dark semantic colors. Keeping the palette
 * in one auditable place — rather than scattered literal colors — is what makes "no hardcoded
 * light surface survives a dark appearance" a checkable property.
 */

/** Prefer the local system UI, with explicit CJK fallbacks for user-selected faces. */
export const FONT_STACKS = {
  body: "-apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Segoe UI', 'Helvetica Neue', 'PingFang SC', 'Hiragino Sans GB', 'Microsoft YaHei UI', 'Noto Sans SC', sans-serif",
  display:
    "-apple-system, BlinkMacSystemFont, 'SF Pro Display', 'Segoe UI', 'Helvetica Neue', 'PingFang SC', 'Hiragino Sans GB', 'Microsoft YaHei UI', 'Noto Sans SC', sans-serif",
  serif: "SimSun, '宋体', 'Songti SC', STSong, 'Noto Serif CJK SC', 'Source Han Serif SC', 'Noto Serif SC', serif",
  mono: "ui-monospace, SFMono-Regular, 'SF Mono', Menlo, Consolas, NSimSun, '新宋体', 'Noto Sans Mono CJK SC', monospace",
} as const;

const defaults = defaultDesktop();

function selectedFont(face: string | undefined) {
  if (face === 'serif' || face === '宋体') return FONT_STACKS.serif;
  if (face === 'mono' || face === 'monospace' || face === '等宽字体') return FONT_STACKS.mono;
  return null;
}

function bounded(value: number | undefined, fallback: number, min: number, max: number) {
  return typeof value === 'number' && Number.isFinite(value)
    ? Math.max(min, Math.min(max, Math.round(value))) : fallback;
}

export type ThemeToken =
  | '--color-aura-bg'
  | '--color-aura-glass'
  | '--color-aura-glass-hover'
  | '--color-aura-border'
  | '--color-aura-border-accent'
  | '--color-aura-action'
  | '--color-aura-action-hover'
  | '--color-aura-accent'
  | '--color-aura-accent-soft'
  | '--color-aura-accent-glow'
  | '--color-aura-text'
  | '--color-aura-text-dim'
  | '--color-aura-text-muted'
  | '--color-aura-surface-strong'
  | '--color-aura-surface-soft'
  | '--color-aura-shadow'
  | '--color-aura-focus-ring'
  | '--color-aura-success'
  | '--color-aura-error'
  | '--color-aura-danger-surface'
  | '--color-aura-warning'
  | '--color-aura-warning-surface'
  | '--color-aura-warning-border';

export type ThemePalette = Record<ThemeToken, string>;

export const LIGHT_THEME: ThemePalette = {
  '--color-aura-bg': '#eef3f2',
  '--color-aura-glass': '#fffefa',
  '--color-aura-glass-hover': '#ffffff',
  '--color-aura-border': 'rgba(29, 62, 67, 0.12)',
  '--color-aura-border-accent': 'rgba(8, 121, 132, 0.36)',
  '--color-aura-accent': '#087984',
  '--color-aura-action': '#087984',
  '--color-aura-action-hover': '#06626c',
  '--color-aura-accent-soft': 'rgba(8, 121, 132, 0.1)',
  '--color-aura-accent-glow': 'rgba(8, 121, 132, 0.18)',
  '--color-aura-text': '#173238',
  '--color-aura-text-dim': '#52676b',
  '--color-aura-text-muted': '#576e70',
  '--color-aura-surface-strong': '#ffffff',
  '--color-aura-surface-soft': '#f3f7f5',
  '--color-aura-shadow': 'rgba(26, 61, 65, 0.15)',
  '--color-aura-focus-ring': 'rgba(8, 121, 132, 0.2)',
  '--color-aura-success': '#137564',
  '--color-aura-error': '#b43f4e',
  '--color-aura-danger-surface': '#fff8f9',
  '--color-aura-warning': '#916516',
  '--color-aura-warning-surface': '#fff8e8',
  '--color-aura-warning-border': '#e7cc8f',
};

/**
 * Dark appearance keeps the same teal identity on deep mineral surfaces, with independently
 * chosen text and border contrast rather than inverting the light palette.
 */
export const DARK_THEME: ThemePalette = {
  '--color-aura-bg': '#172427',
  '--color-aura-glass': '#1d2b2e',
  '--color-aura-glass-hover': '#293a3e',
  '--color-aura-border': 'rgba(203, 232, 228, 0.15)',
  '--color-aura-border-accent': 'rgba(81, 208, 207, 0.46)',
  '--color-aura-accent': '#49c9c7',
  '--color-aura-action': '#096e77',
  '--color-aura-action-hover': '#087b81',
  '--color-aura-accent-soft': 'rgba(73, 201, 199, 0.15)',
  '--color-aura-accent-glow': 'rgba(73, 201, 199, 0.24)',
  '--color-aura-text': '#eef7f3',
  '--color-aura-text-dim': '#bdcfcd',
  '--color-aura-text-muted': '#90aaa8',
  '--color-aura-surface-strong': '#263639',
  '--color-aura-surface-soft': '#203034',
  '--color-aura-shadow': 'rgba(0, 0, 0, 0.45)',
  '--color-aura-focus-ring': 'rgba(73, 201, 199, 0.3)',
  '--color-aura-success': '#60d4ae',
  '--color-aura-error': '#ff8a95',
  '--color-aura-danger-surface': '#3a2529',
  '--color-aura-warning': '#e8bd72',
  '--color-aura-warning-surface': '#3a3122',
  '--color-aura-warning-border': '#6b5730',
};

/**
 * Tailwind's `bg-white/<opacity>` utilities are literal light surfaces: they render as white
 * regardless of appearance. Each is mapped to the semantic token that carries the same role so
 * the dark palette can actually take effect.
 */
export const SURFACE_UTILITY_REPLACEMENTS: Record<string, string> = {
  'bg-white': 'bg-aura-surface-strong',
  'bg-white/95': 'bg-aura-glass',
  'bg-white/82': 'bg-aura-glass',
  'bg-white/80': 'bg-aura-glass',
  'bg-white/78': 'bg-aura-glass',
  'bg-white/75': 'bg-aura-glass',
  'bg-white/72': 'bg-aura-glass',
  'bg-white/70': 'bg-aura-glass',
  'bg-white/68': 'bg-aura-glass-hover',
  'bg-white/60': 'bg-aura-glass-hover',
};

/** Rewrites hardcoded light-surface utilities in a class string to semantic tokens. */
export function toSemanticSurfaceClasses(classNames: string): string {
  // Longest literal first, otherwise the `bg-white` rule matches the prefix of `bg-white/75`
  // before its own rule can apply.
  const ordered = Object.entries(SURFACE_UTILITY_REPLACEMENTS).sort(
    ([a], [b]) => b.length - a.length,
  );
  return ordered.reduce(
    (acc, [literal, token]) => acc.split(literal).join(token),
    classNames,
  );
}

export function applyAppearance(config: AppConfig): void {
  if (typeof document === 'undefined') return;
  const root = document.documentElement;
  const prefs = config.desktop;
  setInterfaceLanguage(prefs?.language);
  const family = selectedFont(prefs?.face);
  for (const token of ['--font-body', '--font-display', '--font-mono']) {
    if (family) root.style.setProperty(token, family);
    else root.style.removeProperty(token);
  }
  root.style.setProperty('--aura-translation-size', bounded(prefs?.font, defaults.font, 13, 26) + 'px');
  root.style.setProperty('--aura-bubble-opacity', bounded(prefs?.opacity, defaults.opacity, 70, 100) + '%');

  const theme = prefs?.theme === 'light' || prefs?.theme === 'dark' ? prefs.theme : 'system';
  root.dataset.theme = theme;
  root.classList.toggle('reduced-motion', prefs?.reduced === true);
  root.style.colorScheme = theme === 'system' ? 'light dark' : theme;
  const palette = theme === 'dark' ? DARK_THEME : LIGHT_THEME;
  for (const [name, value] of Object.entries(palette)) {
    if (theme === 'system') root.style.removeProperty(name);
    else root.style.setProperty(name, value);
  }
}
