import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

// In development the screens talk to the host through the bridge (`truefill-dev`), proxied here so the browser
// never makes a cross-site call. In the app they talk to it through Tauri and this proxy does not exist.
const bridge = process.env.TRUEFILL_BRIDGE || 'http://127.0.0.1:4710';

export default defineConfig({
  plugins: [react()],
  base: './',
  clearScreen: false,
  server: { port: Number(process.env.PORT) || 5310, strictPort: true, host: '127.0.0.1', proxy: { '/rpc': bridge } },
  build: { target: 'safari15', outDir: 'dist', chunkSizeWarningLimit: 1200 },
});
