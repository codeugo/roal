import { defineConfig, loadEnv } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

// Relative URLs, so a reverse proxy can mount the SPA under a sub-path.
export default defineConfig(({ mode }) => {
  const env = loadEnv(mode, process.cwd(), '');
  // The page's Host is kept: the event stream must see it match the Origin.
  const proxy = { '/api': { target: env.VITE_API_TARGET || 'http://127.0.0.1:8080', ws: true } };

  return {
    base: './',
    plugins: [svelte()],
    build: {
      outDir: 'dist',
      emptyOutDir: true,
      target: 'es2022',
      sourcemap: false,
      assetsInlineLimit: 0,
    },
    server: { proxy },
    preview: { proxy },
    test: {
      include: ['src/**/*.test.ts'],
      environment: 'node',
    },
  };
});
