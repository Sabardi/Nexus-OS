import react from '@vitejs/plugin-react';
import { defineConfig } from 'vite';

export default defineConfig({
  plugins: [react()],
  // During development, `npm run dev` talks to a controller started separately.
  server: { proxy: { '/api': 'http://127.0.0.1:7870' } },
  // The controller's content security policy does not allow inline data: fonts.
  build: { assetsInlineLimit: 0 },
});
