import { load, save } from './storage';

const STORAGE_KEY = 'roal.theme';

export type ThemeChoice = 'auto' | 'light' | 'dark';

export function parseTheme(value: string | null): ThemeChoice {
  return value === 'light' || value === 'dark' ? value : 'auto';
}

class Theme {
  choice = $state<ThemeChoice>(parseTheme(load(STORAGE_KEY)));

  set(choice: ThemeChoice): void {
    this.choice = choice;
    save(STORAGE_KEY, choice === 'auto' ? null : choice);
    this.apply();
  }

  /** `auto` falls back to the stylesheet's `light dark`. */
  apply(): void {
    document.documentElement.style.colorScheme = this.choice === 'auto' ? '' : this.choice;
  }
}

export const theme = new Theme();
