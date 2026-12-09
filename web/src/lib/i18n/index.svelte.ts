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

/** `auto` follows the browser's languages. */
export type LocaleChoice = Locale | 'auto';

function readStored(): Locale | null {
  try {
    const v = localStorage.getItem(STORAGE_KEY);
    return isLocale(v) ? v : null;
  } catch {
    return null;
  }
}

function browserLocale(): Locale {
  return detectLocale(navigator.languages ?? [navigator.language]);
}

class I18n {
  choice = $state<LocaleChoice>(readStored() ?? 'auto');
  locale = $derived<Locale>(this.choice === 'auto' ? browserLocale() : this.choice);

  set(choice: LocaleChoice): void {
    this.choice = choice;
    try {
      if (choice === 'auto') localStorage.removeItem(STORAGE_KEY);
      else localStorage.setItem(STORAGE_KEY, choice);
    } catch {
      // Private mode: the choice just will not persist.
    }
    document.documentElement.lang = this.locale;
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
