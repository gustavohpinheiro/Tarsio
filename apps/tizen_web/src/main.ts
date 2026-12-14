import './ui/styles.css';
import { bootMeasure, bootTime } from './core/boot-metrics';
import { createKV, loadPrefs, Store, type Prefs } from './core/storage';
import { loadCore } from './core/wasm';
import { App } from './ui/app';
import { browserDeviceLang, resolveInitialLangState, setLang, tr, type Lang } from './ui/strings';
import { applyTheme } from './ui/theme';

/** `gap` em flexbox só existe no Chromium 84+; sem ele, o CSS usa margens (classe `no-flexgap`). */
function supportsFlexGap(): boolean {
  const d = document.createElement('div');
  d.style.display = 'flex';
  d.style.flexDirection = 'column';
  d.style.rowGap = '1px';
  d.appendChild(document.createElement('div'));
  d.appendChild(document.createElement('div'));
  document.body.appendChild(d);
  const ok = d.scrollHeight === 1;
  d.remove();
  return ok;
}

function buildStage(): void {
  const app = document.getElementById('app') as HTMLElement;
  app.innerHTML = '<div id="stage"><div id="video-host"></div><div id="ui"></div></div>';
}

if (import.meta.env.DEV || __TN_TEST__) {
  void import('./devtools/snapshot').then((m) => m.installSnapshot());
}

async function boot(): Promise<void> {
  buildStage();
  if (!supportsFlexGap()) document.body.classList.add('no-flexgap');
  const kvStore = new Store(createKV());
  const rawPrefs = kvStore.load<Partial<Prefs>>('prefs', {});
  const savedSettings = kvStore.load<{ language?: Lang } | null>('settings', null);
  const prefs = loadPrefs(kvStore);
  applyTheme(prefs.theme);
  const initLang = resolveInitialLangState(rawPrefs.langMode, savedSettings?.language, savedSettings !== null, browserDeviceLang());
  setLang(initLang.lang);
  App.splash(tr('boot.loading'));
  try {
    const wasmStart = bootTime();
    const core = await loadCore();
    bootMeasure('carregar wasm', wasmStart);
    const app = new App();
    (window as unknown as { __tarsio?: App }).__tarsio = app;
    await app.start(core);
  } catch (e) {
    App.splash(tr('boot.error', e instanceof Error ? e.message : String(e)));
    console.error(e);
  }
}

void boot();
