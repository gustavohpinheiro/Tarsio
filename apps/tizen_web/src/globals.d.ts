/** Configuração do build de teste (`vite build --mode teste`); `null` em todos os outros builds. */
declare const __TN_TEST__: { playlistUrl: string; playlistName: string; tmdbKey: string } | null;
/** Chave do TMDb injetada no build via `TARSIO_TMDB_KEY` (vazia quando não configurada). */
declare const __TN_TMDB_KEY__: string;
