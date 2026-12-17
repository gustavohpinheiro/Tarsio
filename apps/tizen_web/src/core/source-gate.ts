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
