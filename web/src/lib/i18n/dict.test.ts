import { describe, expect, it } from 'vitest';
import { en } from './en';
import { fr } from './fr';
import { detectLocale, interpolate, translate, translatePlural } from './dict';

describe('dictionaries', () => {
  it('French covers every English key with the same placeholders', () => {
    const placeholders = (s: string) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();
    for (const key of Object.keys(en) as (keyof typeof en)[]) {
      expect(fr[key], key).toBeTruthy();
      expect(placeholders(fr[key]), key).toEqual(placeholders(en[key]));
    }
    expect(Object.keys(fr).sort()).toEqual(Object.keys(en).sort());
  });
});

describe('translate', () => {
  it('interpolates params and keeps unknown placeholders', () => {
    expect(interpolate('Hello {name}', { name: 'Ada' })).toBe('Hello Ada');
    expect(interpolate('Hello {name}', {})).toBe('Hello {name}');
    expect(translate('fr', 'add.notTorrent', { name: 'x.txt' })).toBe('x.txt n’est pas un fichier .torrent.');
  });

  it('picks plural forms per locale', () => {
    expect(translatePlural('en', 'bar.count', 1)).toBe('1 torrent');
    expect(translatePlural('en', 'bar.count', 0)).toBe('0 torrents');
    // French treats 0 and 1 as singular.
    expect(translatePlural('fr', 'add.done', 0)).toBe('0 torrent ajouté');
    expect(translatePlural('fr', 'add.done', 3)).toBe('3 torrents ajoutés');
  });
});

describe('detectLocale', () => {
  it('uses the first supported browser language', () => {
    expect(detectLocale(['fr-CA', 'en-US'])).toBe('fr');
    expect(detectLocale(['de-DE', 'en-GB'])).toBe('en');
    expect(detectLocale(['de-DE'])).toBe('en');
    expect(detectLocale([])).toBe('en');
  });
});
