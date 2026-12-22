// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import { defineConfig, loadEnv } from 'vite';
import { contentSecurityPolicy } from './csp';

export default defineConfig(({ mode }) => ({
  base: './',
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    target: 'es2022',
  },
  plugins: [
    {
      // Só no build: o servidor de desenvolvimento injeta estilos e usa WebSocket próprio.
      name: 'tarsio-csp',
      apply: 'build' as const,
      transformIndexHtml: () => [
        {
          tag: 'meta',
          attrs: {
            'http-equiv': 'Content-Security-Policy',
            content: contentSecurityPolicy(loadEnv(mode, process.cwd(), 'VITE_').VITE_RELAY_URL || ''),
          },
          injectTo: 'head-prepend' as const,
        },
      ],
    },
  ],
}));
