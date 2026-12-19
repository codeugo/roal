import { en, type Dictionary, type MessageKey, type PluralKey } from './en';
import { es } from './es';
import { fr } from './fr';
import { ru } from './ru';
import { zh } from './zh';
import type { Locale } from '../format';

export type { MessageKey, PluralKey };
export type Params = Record<string, string | number>;

export const LOCALES: { code: Locale; label: string }[] = [
  { code: 'en', label: 'English' },
  { code: 'es', label: 'Español' },
  { code: 'fr', label: 'Français' },
  { code: 'ru', label: 'Русский' },
  { code: 'zh', label: '简体中文' },
];

/** Spanish and French `many` (exact millions) falls back to `other`. */
interface PluralForms {
  en: 'one' | 'other';
  es: 'one' | 'other';
  fr: 'one' | 'other';
  ru: 'one' | 'few' | 'many';
  zh: 'other';
}

const dictionaries: { [L in Locale]: Dictionary<PluralForms[L]> } = { en, es, fr, ru, zh };

export function isLocale(value: unknown): value is Locale {
  return LOCALES.some((l) => l.code === value);
}

export function detectLocale(languages: readonly string[]): Locale {
  for (const lang of languages) {
    const base = lang.toLowerCase().split('-')[0];
    if (isLocale(base)) return base;
  }
  return 'en';
}

export function interpolate(template: string, params?: Params): string {
  if (!params) return template;
  return template.replace(/\{(\w+)\}/g, (match, name: string) =>
    name in params ? String(params[name]) : match,
  );
}

export function translate(locale: Locale, key: MessageKey, params?: Params): string {
  return interpolate(dictionaries[locale][key], params);
}

const pluralRules = new Map<Locale, Intl.PluralRules>();

/** Falls back to the `other` form; sets `{count}`. */
export function translatePlural(locale: Locale, base: PluralKey, count: number, params?: Params): string {
  let rules = pluralRules.get(locale);
  if (!rules) {
    rules = new Intl.PluralRules(locale);
    pluralRules.set(locale, rules);
  }
  const messages: Partial<Record<string, string>> = dictionaries[locale];
  const key = `${base}.${rules.select(count)}`;
  return interpolate(messages[key] ?? messages[`${base}.other`] ?? key, { count, ...params });
}
