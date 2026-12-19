/**
 * Comandos de voz independentes de plataforma. Cada plataforma traduz o que o sistema entrega (Samsung
 * VoiceInteraction, tecla de voz do controle do Android) para estes comandos; o roteamento é um só.
 */

export type VoiceCommand = 'play' | 'pause' | 'forward' | 'rewind' | 'search';

/** Passo dos comandos "avançar"/"voltar" por voz. */
export const VOICE_SEEK_MS = 30_000;

export interface VoiceRouteDeps {
  /** Abre a Busca (por voz, onde houver microfone). */
  openSearch(): void;
  /** Estado do player: `playing`, `paused` ou outro (carregando, parado...). */
  playerState(): string;
  togglePause(): void;
  seekBy(ms: number): void;
}

/** Executa o comando; devolve `true` se algo foi feito (o player ignora play com vídeo já tocando, etc.). */
export function routeVoiceCommand(cmd: VoiceCommand, d: VoiceRouteDeps): boolean {
  switch (cmd) {
    case 'search':
      d.openSearch();
      return true;
    case 'play':
      if (d.playerState() !== 'paused') return false;
      d.togglePause();
      return true;
    case 'pause':
      if (d.playerState() !== 'playing') return false;
      d.togglePause();
      return true;
    case 'forward':
      d.seekBy(VOICE_SEEK_MS);
      return true;
    case 'rewind':
      d.seekBy(-VOICE_SEEK_MS);
      return true;
    default:
      return false;
  }
}
