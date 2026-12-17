/** Regras puras de lista ligada/desligada e de troca de fonte do mesmo título (testáveis sem a interface). */

interface EnabledApi { source_enabled?: (id: string) => boolean }

/** Sem a ponte (testes antigos) ou sem a função, a lista conta como ligada. */
export function isListEnabled(raw: EnabledApi | undefined, id: string): boolean {
  return raw?.source_enabled?.(id) !== false;
}

/** Só as listas ligadas: desligada não atualiza, não tem agenda e não fala com o provedor. */
export function enabledOnly<T extends { id: string }>(list: T[], raw: EnabledApi | undefined): T[] {
  return list.filter(s => isListEnabled(raw, s.id));
}

/** Próxima fonte do mesmo título que ainda não falhou nesta reprodução (registra a atual como tentada). */
export function nextVersion<T extends { id: string }>(versions: T[], tried: Set<string>, current: string): T | null {
  tried.add(current);
  if (versions.length < 2) return null;
  return versions.find(v => !tried.has(v.id)) ?? null;
}

/**
 * Aviso "cadastre um servidor alternativo" quando a lista não recarrega: no máximo uma vez por fonte
 * por sessão, e de novo só na próxima falha depois de um sucesso. Atualização que deu certo (inclusive
 * por um servidor alternativo que funciona) nunca avisa e zera a marca.
 */
export class AltOfferGate {
  private offered = new Set<string>();

  /** A atualização da fonte deu certo. */
  ok(id: string): void {
    this.offered.delete(id);
  }

  /** A atualização falhou: `true` se deve avisar agora (marca como avisada). `busy` adia sem marcar. */
  failed(id: string, enabled: boolean, busy: boolean): boolean {
    if (!enabled || busy || this.offered.has(id)) return false;
    this.offered.add(id);
    return true;
  }

  /** A fonte saiu (removida): esquece a marca. */
  forget(id: string): void {
    this.offered.delete(id);
  }
}
