export const LANGUAGES = [
  { code: 'auto', label: '自动检测', tag: '' },
  { code: 'Chinese', label: '中文', tag: 'zh' },
  { code: 'English', label: '英语', tag: 'en' },
  { code: 'Japanese', label: '日语', tag: 'ja' },
  { code: 'Korean', label: '韩语', tag: 'ko' },
  { code: 'French', label: '法语', tag: 'fr' },
  { code: 'German', label: '德语', tag: 'de' },
  { code: 'Spanish', label: '西班牙语', tag: 'es' },
  { code: 'Russian', label: '俄语', tag: 'ru' },
  { code: 'Arabic', label: '阿拉伯语', tag: 'ar' },
  { code: 'Portuguese', label: '葡萄牙语', tag: 'pt' },
] as const;

export function sameLanguage(source: string, target: string): boolean {
  return source.trim().toLowerCase() === target.trim().toLowerCase();
}

export function languageTag(code: string | undefined): string {
  return LANGUAGES.find((language) => language.code === code)?.tag ?? '';
}

export function glossaryIssue(terms: string): 'format' | 'conflict' | undefined {
  const seen = new Map<string, string>();
  for (const line of terms.split('\n')) {
    if (!line.trim()) continue;
    const i = line.includes('=') ? line.indexOf('=') : line.indexOf('→');
    const key = line.slice(0, i).trim().toLowerCase();
    const value = line.slice(i + 1).trim();
    if (i < 1 || !key || !value) return 'format';
    if (seen.has(key) && seen.get(key) !== value) return 'conflict';
    seen.set(key, value);
  }
}
