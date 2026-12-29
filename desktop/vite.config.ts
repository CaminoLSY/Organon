import { defineConfig, type Plugin } from 'vite';
import react from '@vitejs/plugin-react';

async function sha12(text: string): Promise<string> {
  const digest = await globalThis.crypto.subtle.digest('SHA-256', new TextEncoder().encode(text));
  return Array.from(new Uint8Array(digest))
    .slice(0, 6)
    .map((b) => b.toString(16).padStart(2, '0'))
    .join('');
}

/**
 * Guarantee explicit `./app.js` and `./app.css` relative paths plus a
 * content-hash `?v=` query for cache busting.
 *
 * WebView2 caches custom-protocol assets (`http://tauri.localhost/app.js`) on
 * disk by full URL. Without a query version, upgrading the desktop binary could
 * keep serving an older cached `app.js` after restart. Both Tauri's asset
 * protocol and `organon ui`'s web server ignore query strings when resolving
 * files, while browsers include the query in the HTTP cache key — so embedding
 * the content hash in `?v=` guarantees fresh assets per build with no localStorage
 * reset and still only 3 files in `dist/`.
 */
function relativeAssetLinks(): Plugin {
  return {
    name: 'organon-relative-asset-links',
    apply: 'build',
    enforce: 'post',
    transformIndexHtml(html) {
      return html
        .replace(/(href|src)="\.\/(app\.(?:js|css))(?:\?[^"]*)?"/g, '$1="./$2"')
        .replace(/(href|src)="\/?(app\.(?:js|css))(?:\?[^"]*)?"/g, '$1="./$2"');
    },
    async generateBundle(_, bundle) {
      const htmlKey = Object.keys(bundle).find((k) => k.endsWith('index.html'));
      const jsAsset = Object.values(bundle).find((b) => b.fileName === 'app.js');
      const cssAsset = Object.values(bundle).find((b) => b.fileName === 'app.css');
      if (!htmlKey || !jsAsset || !cssAsset) return;
      const htmlEntry = bundle[htmlKey];
      if (htmlEntry.type !== 'asset' || cssAsset.type !== 'asset') return;
      const jsSource = jsAsset.type === 'chunk' ? jsAsset.code : String(jsAsset.source);
      const cssSource = String(cssAsset.source);
      const jsHash = await sha12(jsSource);
      const cssHash = await sha12(cssSource);
      const html = String(htmlEntry.source)
        .replace(/\.\/app\.js/g, `./app.js?v=${jsHash}`)
        .replace(/\.\/app\.css/g, `./app.css?v=${cssHash}`);
      htmlEntry.source = html;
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
