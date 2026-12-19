const STORAGE_KEY = 'roal.theme';

export type ThemeChoice = 'auto' | 'light' | 'dark';

export function parseTheme(value: string | null): ThemeChoice {
  return value === 'light' || value === 'dark' ? value : 'auto';
}

function readStored(): ThemeChoice {
  try {
    return parseTheme(localStorage.getItem(STORAGE_KEY));
  } catch {
    return 'auto';
  }
}

class Theme {
  choice = $state<ThemeChoice>(readStored());

  set(choice: ThemeChoice): void {
    this.choice = choice;
    try {
      if (choice === 'auto') localStorage.removeItem(STORAGE_KEY);
      else localStorage.setItem(STORAGE_KEY, choice);
    } catch {
      // Private mode: the choice just will not persist.
    }
    this.apply();
  }

  /** `auto` falls back to the stylesheet's `light dark`. */
  apply(): void {
    document.documentElement.style.colorScheme = this.choice === 'auto' ? '' : this.choice;
  }
}

export const theme = new Theme();
