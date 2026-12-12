import { describe, expect, it } from 'vitest';
import { en } from './en';
import { es } from './es';
import { fr } from './fr';
import { ru } from './ru';
import { zh } from './zh';
import { detectLocale, interpolate, LOCALES, translate, translatePlural, type PluralKey } from './dict';

const others = { es, fr, ru, zh };
const placeholders = (s: string) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();
const PLURAL = /^(.+)\.(zero|one|two|few|many|other)$/;
const pluralBases = Object.keys(en).flatMap((key) => {
  const base = PLURAL.exec(key)?.[1];
  return base && key === `${base}.other` ? [base as PluralKey] : [];
});

describe('dictionaries', () => {
  it.each(Object.entries(others))('%s covers every English message with the same placeholders', (_, dict) => {
    const messages: Record<string, string> = dict;
    const english: Record<string, string> = en;
    for (const [key, text] of Object.entries(messages)) {
      expect(text, key).toBeTruthy();
      // A plural form has the placeholders of the English `other` form.
      const base = PLURAL.exec(key)?.[1];
      const reference = base && `${base}.other` in english ? english[`${base}.other`] : english[key];
      expect(reference, `${key} is not an English message`).toBeDefined();
      expect(placeholders(text), key).toEqual(placeholders(reference ?? ''));
    }
    for (const key of Object.keys(en)) {
      const base = PLURAL.exec(key)?.[1];
      const plural = base !== undefined && pluralBases.includes(base as PluralKey);
      if (!plural) expect(messages[key], key).toBeDefined();
    }
  });

  it('give every whole count a form of its own plural category', () => {
    for (const { code } of LOCALES) {
      for (const base of pluralBases) {
        for (let count = 0; count <= 1000; count += 1) {
          const text = translatePlural(code, base, count);
          expect(text, `${code} ${base} ${count}`).not.toContain(base);
          expect(text).toContain(String(count));
        }
        // Spanish and French `many` (exact millions) takes the `other` form.
        expect(translatePlural(code, base, 1_000_000)).not.toContain(base);
      }
    }
  });
});

describe('translate', () => {
  it('interpolates params and keeps unknown placeholders', () => {
    expect(interpolate('Hello {name}', { name: 'Ada' })).toBe('Hello Ada');
    expect(interpolate('Hello {name}', {})).toBe('Hello {name}');
    expect(translate('fr', 'add.notTorrent', { name: 'x.txt' })).toBe('x.txt n’est pas un fichier .torrent.');
    expect(translate('zh', 'remove.title', { name: 'a.iso' })).toBe('删除“a.iso”？');
  });

  it('picks plural forms per locale', () => {
    expect(translatePlural('en', 'bar.count', 1)).toBe('1 torrent');
    expect(translatePlural('en', 'bar.count', 0)).toBe('0 torrents');
    // French treats 0 and 1 as singular.
    expect(translatePlural('fr', 'add.done', 0)).toBe('0 torrent ajouté');
    expect(translatePlural('fr', 'add.done', 3)).toBe('3 torrents ajoutés');
    expect(translatePlural('es', 'bar.count', 0)).toBe('0 torrents');
    expect(translatePlural('es', 'add.done', 1)).toBe('1 torrent añadido');
    // Russian: one (1, 21, 101), few (2–4, 22–24), many (0, 5–20, 11–14, 25–30, 111…).
    const ruCount = (n: number) => translatePlural('ru', 'bar.count', n);
    expect([1, 21, 101].map(ruCount)).toEqual(['1 торрент', '21 торрент', '101 торрент']);
    expect([2, 4, 22, 104].map(ruCount)).toEqual(['2 торрента', '4 торрента', '22 торрента', '104 торрента']);
    expect([0, 5, 11, 12, 14, 25, 111].map(ruCount)).toEqual([
      '0 торрентов',
      '5 торрентов',
      '11 торрентов',
      '12 торрентов',
      '14 торрентов',
      '25 торрентов',
      '111 торрентов',
    ]);
    expect(translatePlural('ru', 'remove.titleMany', 21)).toBe('Удалить 21 торрент?');
    // Chinese has a single form.
    expect(translatePlural('zh', 'bar.count', 1)).toBe('1 个 Torrent');
    expect(translatePlural('zh', 'remove.done', 3)).toBe('已删除 3 个 Torrent');
  });
});

describe('detectLocale', () => {
  it('uses the first supported browser language', () => {
    expect(detectLocale(['fr-CA', 'en-US'])).toBe('fr');
    expect(detectLocale(['de-DE', 'en-GB'])).toBe('en');
    expect(detectLocale(['de-DE'])).toBe('en');
    expect(detectLocale([])).toBe('en');
    expect(detectLocale(['es-419'])).toBe('es');
    expect(detectLocale(['ES'])).toBe('es');
    expect(detectLocale(['de-CH', 'ru-RU'])).toBe('ru');
    expect(detectLocale(['zh-CN'])).toBe('zh');
    expect(detectLocale(['zh-TW'])).toBe('zh');
    expect(detectLocale(['zh-Hant-HK'])).toBe('zh');
    expect(detectLocale(['zh'])).toBe('zh');
  });

  it('lists the languages by native name', () => {
    expect(LOCALES.map((l) => l.label)).toEqual(['English', 'Español', 'Français', 'Русский', '简体中文']);
  });
});
