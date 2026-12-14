import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react-swc';

// ax-admin has its own design system (src/styles, src/ui); it shares no code
// with the Command Center.
export default defineConfig({
  plugins: [react()],
  build: {
    outDir: 'dist',
    assetsDir: 'assets',
    sourcemap: false,
  },
  server: {
    proxy: {
      // ax-admin answers only requests that name its own address. The proxy
      // presents itself as that address and drops the dev server's Origin.
      '/api': {
        target: process.env.AX_ADMIN_DEV_TARGET ?? 'http://127.0.0.1:7080',
        changeOrigin: true,
        configure: (proxy) => {
          proxy.on('proxyReq', (request) => request.removeHeader('origin'));
        },
      },
    },
  },
});
