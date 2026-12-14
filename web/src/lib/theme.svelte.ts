const STORAGE_KEY = 'roal.theme';

/** `auto` follows the browser's (and so the OS's) light / dark scheme. */
export type ThemeChoice = 'auto' | 'light' | 'dark';

/** A stored value, or `auto` when it is absent or unknown. */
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

  /** Forces the scheme on the root element; `auto` falls back to the stylesheet's `light dark`. */
  apply(): void {
    document.documentElement.style.colorScheme = this.choice === 'auto' ? '' : this.choice;
  }
}

export const theme = new Theme();
