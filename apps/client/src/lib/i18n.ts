export type LanguagePref = 'auto' | 'ru' | 'en';
export type Lang = 'ru' | 'en';

export function detectSystemLang(): Lang {
  if (typeof navigator !== 'undefined') {
    const raw = (navigator.language || (navigator.languages && navigator.languages[0]) || 'en').toLowerCase();
    if (raw.startsWith('ru')) return 'ru';
  }
  return 'en';
}

export function resolveLang(pref?: string | null): Lang {
  if (pref === 'ru' || pref === 'en') return pref;
  return detectSystemLang();
}

export function tr(lang: Lang, ru: string, en: string): string {
  return lang === 'ru' ? ru : en;
}
