/// <reference types="svelte" />
/// <reference types="vite/client" />

interface ImportMetaEnv {
  /** "1" forces the simulated backend. */
  readonly VITE_MOCK?: string;
  /** Dev proxy target for `/api`. */
  readonly VITE_API_TARGET?: string;
}

interface ImportMeta {
  readonly env: ImportMetaEnv;
}
