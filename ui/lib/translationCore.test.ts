import { describe, expect, it } from 'vitest';
import { glossaryIssue, languageTag, sameLanguage } from '@aura/translation-core';

describe('shared translation rules', () => {
  it('preserves language comparisons and unknown tag fallbacks', () => {
    expect(sameLanguage(' English ', 'english')).toBe(true);
    expect(languageTag('Chinese')).toBe('zh');
    expect(languageTag('auto')).toBe('');
    expect(languageTag('unsupported')).toBe('');
  });

  it('reports typed errors independent of the UI locale', () => {
    expect(glossaryIssue('cat=猫\nCat → 猫')).toBeUndefined();
    expect(glossaryIssue('cat=猫\nCat → 狗')).toBe('conflict');
    expect(glossaryIssue('cat → ')).toBe('format');
  });
});
