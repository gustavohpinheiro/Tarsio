import initWasm, { Engine } from '../wasm/iptv_wasm.js';
import wasmUrl from '../wasm/iptv_wasm_bg.wasm?url';
import { Core } from './engine';
import type { EngineApi, XtreamApiUrl } from '../types';

/** Lê o .wasm por XMLHttpRequest (funciona em file:// do widget Tizen, onde fetch() falha). */
function readBinary(url: string): Promise<ArrayBuffer> {
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    xhr.open('GET', url, true);
    xhr.responseType = 'arraybuffer';
    xhr.onload = () => {
      // file:// responde status 0 em caso de sucesso
      if ((xhr.status === 200 || xhr.status === 0) && xhr.response) resolve(xhr.response as ArrayBuffer);
      else reject(new Error(`falha ao ler o wasm (${xhr.status})`));
    };
    xhr.onerror = () => reject(new Error('falha de rede ao ler o wasm'));
    xhr.send();
  });
}

/** Carrega o módulo wasm e cria o núcleo. */
export async function loadCore(): Promise<Core> {
  const bytes = await readBinary(wasmUrl);
  await initWasm({ module_or_path: bytes });
  const engine = new Engine() as unknown as EngineApi;
  const xtreamUrl: XtreamApiUrl = (base, user, pass, action, extra) =>
    Engine.xtream_api_url(base, user, pass, action, JSON.stringify(extra));
  return new Core(engine, xtreamUrl);
}
