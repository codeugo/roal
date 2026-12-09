import type { Locale } from '../format';
import {
  detectLocale,
  isLocale,
  translate,
  translatePlural,
  type MessageKey,
  type Params,
  type PluralKey,
} from './dict';

export { LOCALES, type MessageKey } from './dict';

const STORAGE_KEY = 'mirage.locale';

function readStored(): Locale | null {
  try {
    const v = localStorage.getItem(STORAGE_KEY);
    return isLocale(v) ? v : null;
  } catch {
    return null;
  }
}

class I18n {
  locale = $state<Locale>(readStored() ?? detectLocale(navigator.languages ?? [navigator.language]));

  set(locale: Locale): void {
    this.locale = locale;
    try {
      localStorage.setItem(STORAGE_KEY, locale);
    } catch {
      // Private mode: the choice just will not persist.
    }
    document.documentElement.lang = locale;
  }
}

export const i18n = new I18n();

/** Reactive translation: reading `i18n.locale` makes templates re-render on language change. */
export function t(key: MessageKey, params?: Params): string {
  return translate(i18n.locale, key, params);
}

export function tn(base: PluralKey, count: number, params?: Params): string {
  return translatePlural(i18n.locale, base, count, params);
}
