import { tr } from './i18n.svelte';
import { LANGUAGES } from '@aura/translation-core';
export { LANGUAGES, sameLanguage, languageTag } from '@aura/translation-core';

export function languageLabel(code: string, fallback = code): string {
  const language = LANGUAGES.find((item) => item.code === code);
  return language ? tr(language.label) : fallback;
}
