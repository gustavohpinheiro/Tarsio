// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

import initModern, { Engine as EngineModern, Packer as PackerModern, Unpacker as UnpackerModern, blob_unpack as blobUnpackModern, parse_quality as parseQualityModern, tmdb_session as tmdbSessionModern } from '../wasm/iptv_wasm.js';
import modernUrl from '../wasm/iptv_wasm_bg.wasm?url';
import compilerWorkerUrl from './wasm-compile-worker.ts?worker&url';
import { Core } from './engine';
import type { BlobCodec } from './blobs';
import { setQualityParser, type RawQualityParser } from './quality';
import { detectWasmFlavor, missingWasmFeatures } from './wasmfeatures';
import type { EngineApi, TmdbSessionApi, XtreamApiUrl } from '../types';
import { BOOT_STAGE_TIMEOUT_MS, BootTimeoutError } from './boot-watchdog';
import { scheduleRecommendationWarmup, type WarmupEngine } from './recommendation-warmup';

/** Lê o .wasm por XMLHttpRequest (funciona em file:// do widget Tizen, onde fetch() falha). */
function readBinary(url: string): Promise<ArrayBuffer> {
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    xhr.open('GET', url, true);
    xhr.responseType = 'arraybuffer';
    xhr.timeout = BOOT_STAGE_TIMEOUT_MS;
    xhr.onload = () => {
      // file:// responde status 0 em caso de sucesso
      if ((xhr.status === 200 || xhr.status === 0) && xhr.response) resolve(xhr.response as ArrayBuffer);
      else reject(new Error(`falha ao ler o wasm (${xhr.status})`));
    };
    xhr.onerror = () => reject(new Error('falha de rede ao ler o wasm'));
    xhr.ontimeout = () => reject(new BootTimeoutError());
    xhr.onabort = () => reject(new Error('leitura do wasm cancelada'));
    xhr.send();
  });
}

/** Compila fora da UI quando a plataforma permite clonar WebAssembly.Module entre Workers. */
async function compileLegacy(bytes: ArrayBuffer): Promise<ArrayBuffer | WebAssembly.Module> {
  if (typeof window === 'undefined' || typeof Worker === 'undefined') return bytes;
  return new Promise(resolve => {
    let worker: Worker | undefined;
    let finished = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const finish = (result: ArrayBuffer | WebAssembly.Module) => {
      if (finished) return;
      finished = true;
      if (timer !== undefined) clearTimeout(timer);
      worker?.terminate();
      resolve(result);
    };
    try {
      worker = import.meta.env.DEV ? new Worker(compilerWorkerUrl, { type: 'module' }) : new Worker(compilerWorkerUrl);
      worker.onmessage = (event: MessageEvent<{ module?: WebAssembly.Module }>) => finish(event.data.module instanceof WebAssembly.Module ? event.data.module : bytes);
      worker.onerror = () => finish(bytes);
      worker.onmessageerror = () => finish(bytes);
      timer = setTimeout(() => finish(bytes), 15000);
      // Mantém bytes para o fallback se o navegador não puder clonar o módulo compilado.
      worker.postMessage(bytes);
    } catch { finish(bytes); }
  });
}

interface WasmGlue {
  default: (o: { module_or_path: ArrayBuffer | WebAssembly.Module }) => Promise<unknown>;
  Engine: { new (): unknown; xtream_api_url(base: string, u: string, p: string, a: string | undefined, extra: string): string };
  Packer: new (level: number) => { push(c: Uint8Array): Uint8Array; finish(): Uint8Array; free?(): void };
  blob_unpack(b: Uint8Array): Uint8Array;
  Unpacker?: new (b: Uint8Array) => { next(limit: number): Uint8Array; free?(): void };
  /** Ausente em pacotes legados antigos (sem a confirmação pela capa). */
  tmdb_session?: (itemJson: string) => TmdbSessionApi;
  parse_quality?: RawQualityParser;
}

// Build "legado" (wasm MVP, `npm run build:legacy`): opcional; só entra no pacote se existir.
const legacyGlue = import.meta.glob('../wasm-legacy/iptv_wasm.js');
const legacyUrls = import.meta.glob('../wasm-legacy/iptv_wasm_bg.wasm', { query: '?url', import: 'default' });

export class WasmUnsupportedError extends Error {}

async function loadLegacy(): Promise<WasmGlue> {
  const [jsKey] = Object.keys(legacyGlue);
  const [urlKey] = Object.keys(legacyUrls);
  if (!jsKey || !urlKey) {
    const faltam = missingWasmFeatures().join(', ');
    throw new WasmUnsupportedError(
      `Esta TV é antiga: o motor WebAssembly dela não suporta ${faltam}. ` +
        'Gere o pacote com o núcleo legado (`npm run build:legacy` e depois `npm run build`) ou use uma TV Tizen 6.5+ (2022).',
    );
  }
  const glue = (await legacyGlue[jsKey]()) as WasmGlue;
  const url = (await legacyUrls[urlKey]()) as string;
  const bytes = await readBinary(url);
  await glue.default({ module_or_path: await compileLegacy(bytes) });
  return glue;
}

export interface LoadCoreOptions {
  /** Agenda o pré-aquecimento das recomendações; só o núcleo que calcula recomendações deve pedir. */
  warmup?: boolean;
}

/** Carrega o módulo wasm adequado ao motor da TV e cria o núcleo. */
export async function loadCore(forceLegacy = false, options: LoadCoreOptions = {}): Promise<Core> {
  const flavor = forceLegacy ? 'legacy' : detectWasmFlavor();
  if (flavor === 'none') {
    throw new WasmUnsupportedError('Esta TV não tem WebAssembly (Tizen anterior a 5.0). O Tarsio precisa de uma TV de 2019 ou mais nova.');
  }
  let glue: WasmGlue;
  if (flavor === 'modern') {
    await initModern({ module_or_path: await readBinary(modernUrl) });
    glue = { Engine: EngineModern, Packer: PackerModern, Unpacker: UnpackerModern, blob_unpack: blobUnpackModern, tmdb_session: tmdbSessionModern, parse_quality: parseQualityModern } as unknown as WasmGlue;
  } else {
    glue = await loadLegacy();
  }
  setQualityParser(glue.parse_quality ?? null);
  const Engine = glue.Engine;
  const engine = new Engine() as unknown as EngineApi;
  // A primeira chamada de recomendações em catálogo grande é a mais lenta; um motor descartável
  // aquece o caminho em tempo ocioso, longe da tela Início (o motor real não é tocado). Só quem
  // calcula recomendações pede: leitores e workers de apoio não pagam por isso.
  scheduleRecommendationWarmup(() => new Engine() as unknown as WarmupEngine, options.warmup === true);
  const xtreamUrl: XtreamApiUrl = (base, user, pass, action, extra) =>
    Engine.xtream_api_url(base, user, pass, action ?? undefined, JSON.stringify(extra));
  const codec: BlobCodec = {
    packer: (level) => new glue.Packer(level),
    unpack: (b) => glue.blob_unpack(b),
    unpacker: glue.Unpacker ? (b) => new glue.Unpacker!(b) : undefined,
  };
  const session = glue.tmdb_session;
  return new Core(engine, xtreamUrl, codec, session ? (j) => session(j) : undefined);
}
