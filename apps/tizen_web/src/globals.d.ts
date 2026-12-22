// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/** Configuração do build de teste (`vite build --mode teste`); `null` em todos os outros builds. */
declare const __TN_TEST__: { playlistUrl: string; playlistName: string; tmdbKey: string } | null;
