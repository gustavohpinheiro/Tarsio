import './ui/styles.css';
import { loadCore } from './core/wasm';
import { App } from './ui/app';
import { setLang, tr } from './ui/strings';

function buildStage(): void {
  const app = document.getElementById('app') as HTMLElement;
  app.innerHTML = '<div id="stage"><div id="video-host"></div><div id="ui"></div></div>';
}

async function boot(): Promise<void> {
  buildStage();
  const nav = (navigator.language || 'pt-BR').toLowerCase();
  setLang(nav.startsWith('es') ? 'es' : nav.startsWith('en') ? 'en' : 'pt-BR');
  App.splash(tr('boot.loading'));
  try {
    const core = await loadCore();
    const app = new App();
    (window as unknown as { __tarsio?: App }).__tarsio = app;
    await app.start(core);
  } catch (e) {
    App.splash(tr('boot.error', e instanceof Error ? e.message : String(e)));
    console.error(e);
  }
}

void boot();
