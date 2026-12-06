import { defineConfig } from 'vitest/config'
import react from '@vitejs/plugin-react'

// Los tokens y el logo viven en docs/brand/ (fuente única de marca); se permite leer fuera de ui/.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    fs: {
      allow: ['..'],
    },
  },
  build: {
    target: 'es2022',
    outDir: 'dist',
    emptyOutDir: true,
  },
  test: {
    environment: 'node',
    include: ['src/**/*.test.ts'],
  },
})
