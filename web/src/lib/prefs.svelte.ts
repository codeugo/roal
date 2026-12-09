export type ThemePref = 'dark' | 'light' | 'system';

const STORAGE_KEY = 'mirage.theme';

function readStored(): ThemePref {
  try {
    const v = localStorage.getItem(STORAGE_KEY);
    if (v === 'dark' || v === 'light' || v === 'system') return v;
  } catch {
    // ignore
  }
  return 'dark';
}

class Prefs {
  theme = $state<ThemePref>(readStored());
  #systemLight = $state(false);
  reducedMotion = $state(false);

  /** The theme actually applied (`system` resolved). */
  resolvedTheme = $derived<'dark' | 'light'>(
    this.theme === 'system' ? (this.#systemLight ? 'light' : 'dark') : this.theme,
  );

  /** Wires media queries and keeps `<html data-theme>` in sync. Call once at startup. */
  init(): void {
    const light = window.matchMedia('(prefers-color-scheme: light)');
    const motion = window.matchMedia('(prefers-reduced-motion: reduce)');
    this.#systemLight = light.matches;
    this.reducedMotion = motion.matches;
    light.addEventListener('change', (e) => (this.#systemLight = e.matches));
    motion.addEventListener('change', (e) => (this.reducedMotion = e.matches));
    $effect.root(() => {
      $effect(() => {
        const theme = this.resolvedTheme;
        document.documentElement.dataset.theme = theme;
        document
          .querySelector('meta[name="theme-color"]')
          ?.setAttribute('content', theme === 'light' ? '#F7F5FC' : '#0F0E17');
      });
    });
  }

  setTheme(theme: ThemePref): void {
    this.theme = theme;
    try {
      localStorage.setItem(STORAGE_KEY, theme);
    } catch {
      // ignore
    }
  }
}

export const prefs = new Prefs();
