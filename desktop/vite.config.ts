import { defineConfig, type Plugin } from 'vite';
import react from '@vitejs/plugin-react';

/**
 * Guarantee that the emitted index.html references `./app.js` and `./app.css`
 * with explicit relative prefixes. The embedded HTTP server (`organon ui`) and
 * the Tauri webview both resolve relative URLs from the document root, so this
 * works under `http://127.0.0.1:<port>/`, `tauri://localhost/` and
 * `http://tauri.localhost/` alike.
 */
function relativeAssetLinks(): Plugin {
  return {
    name: 'organon-relative-asset-links',
    apply: 'build',
    enforce: 'post',
    transformIndexHtml(html) {
      return html
        .replace(/(href|src)="\.\/(app\.(?:js|css))"/g, '$1="./$2"')
        .replace(/(href|src)="\/?(app\.(?:js|css))"/g, '$1="./$2"');
    },
  };
}

export default defineConfig({
  plugins: [react(), relativeAssetLinks()],
  base: './',
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    assetsDir: '.',
    cssCodeSplit: false,
    sourcemap: false,
    target: 'es2022',
    rollupOptions: {
      output: {
        inlineDynamicImports: true,
        entryFileNames: 'app.js',
        chunkFileNames: 'app.js',
        assetFileNames: (assetInfo) =>
          assetInfo.name?.endsWith('.css') ? 'app.css' : 'asset-[name][extname]',
      },
    },
  },
  server: { port: 1420, strictPort: true },
});
