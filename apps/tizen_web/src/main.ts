import './ui/styles.css';
import { loadCore } from './core/wasm';
import { App } from './ui/app';
import { setLang, tr } from './ui/strings';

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

async function boot(): Promise<void> {
  buildStage();
  if (!supportsFlexGap()) document.body.classList.add('no-flexgap');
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
