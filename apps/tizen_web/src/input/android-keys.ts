/**
 * Teclas do controle no casco Android (WebView). O D-pad, o OK e os dígitos o WebView já entrega como
 * `keydown` normal; as demais (Voltar, mídia, cores, canal, info, guia, menu) o Android não passa
 * à página, então o casco as repassa por `window.__tnKey(código)` com o código que o perfil
 * `android` de `keys.ts` (e o mapa geral) já conhece. Devolve `true` se a UI tratou a tecla
 * (`preventDefault`); `false` no Voltar da raiz faz o casco fechar a Activity.
 */

export function dispatchLogicalCode(code: number): boolean {
  const e = new KeyboardEvent('keydown', { bubbles: true, cancelable: true });
  Object.defineProperty(e, 'keyCode', { get: () => code });
  Object.defineProperty(e, 'which', { get: () => code });
  window.dispatchEvent(e);
  return e.defaultPrevented;
}

export function installAndroidKeys(): void {
  const w = window as unknown as { TarsioNative?: unknown; __tnKey?: (code: number) => boolean };
  if (!w.TarsioNative) return;
  w.__tnKey = dispatchLogicalCode;
}
