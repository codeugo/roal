import type { Locale } from '../format';
import { load, save } from '../storage';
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

const STORAGE_KEY = 'roal.locale';

export type LocaleChoice = Locale | 'auto';

function readStored(): LocaleChoice {
  const v = load(STORAGE_KEY);
  return isLocale(v) ? v : 'auto';
}

function browserLocale(): Locale {
  return detectLocale(navigator.languages ?? [navigator.language]);
}

class I18n {
  choice = $state<LocaleChoice>(readStored());
  locale = $derived<Locale>(this.choice === 'auto' ? browserLocale() : this.choice);

  set(choice: LocaleChoice): void {
    this.choice = choice;
    save(STORAGE_KEY, choice === 'auto' ? null : choice);
    document.documentElement.lang = this.locale;
  }
}

export const i18n = new I18n();

/** Reactive: reading `i18n.locale` re-renders templates on language change. */
export function t(key: MessageKey, params?: Params): string {
  return translate(i18n.locale, key, params);
}

export function tn(base: PluralKey, count: number, params?: Params): string {
  return translatePlural(i18n.locale, base, count, params);
}
