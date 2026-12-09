/// <reference types="svelte" />
/// <reference types="vite/client" />

interface ImportMetaEnv {
  /** "1" to force the simulated backend (demo builds / screenshots). */
  readonly VITE_MOCK?: string;
  /** Dev proxy target for `/api` (default http://127.0.0.1:8080). Used by vite.config.ts only. */
  readonly VITE_API_TARGET?: string;
}

interface ImportMeta {
  readonly env: ImportMetaEnv;
}
