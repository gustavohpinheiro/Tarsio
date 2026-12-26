// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

/**
 * Hábitos de computador da interface: barra de título própria, mouse (hover só realça, um clique abre),
 * anel de foco só com teclado, Tab, voltar, e os controles do player que o controle remoto não tem.
 * Só roda quando a casca do computador marca a página.
 */

import { isDesktopUi, shellCall } from './desktopmode';
import { fmtDuration, overrideStrings, tr } from './strings';

const BACK_HINT = ['Esc volta', 'Esc goes back', 'Esc vuelve'];

/** Textos que falam em controle remoto ou em TV, na versão de computador. */
export const DESKTOP_STRINGS: Record<string, [string, string, string]> = {
  'live.press_ok': ['Clique num canal para assistir', 'Click a channel to watch', 'Haz clic en un canal para verlo'],
  'live.preview_unavailable': ['Canal indisponível no momento', 'Channel unavailable right now', 'Canal no disponible en este momento'],
  'player.hints': ['', '', ''],
  'player.pause_resume_hint': ['Continuar', 'Continue', 'Continuar'],
  'player.mini_guide_hint': ['Clique para trocar · ← →: categoria · Esc: fechar', 'Click to tune · ← →: category · Esc: close', 'Clic para sintonizar · ← →: categoría · Esc: cerrar'],
  'home.hint': ['Clique num título para abrir', 'Click a title to open it', 'Haz clic en un título para abrirlo'],
  'watched.hint': ['Clique abre os detalhes · F1 ou F3 desmarca · F4 desfaz', 'Click opens details · F1 or F3 unmarks · F4 undoes', 'Clic abre los detalles · F1 o F3 desmarca · F4 deshace'],
  'favorites.hint': ['Clique abre os detalhes · F1 remove dos favoritos · F3 marca assistido', 'Click opens details · F1 removes from favorites · F3 marks watched', 'Clic abre los detalles · F1 quita de favoritos · F3 marca visto'],
  'favorites.organize_hint': ['F2: selecionar · Enter: marcar · F4: organizar', 'F2: select · Enter: mark · F4: organize', 'F2: seleccionar · Enter: marcar · F4: organizar'],
  'cont.hint': ['Clique retoma · I: detalhes · F1 remove · F4 desfaz', 'Click resumes · I: details · F1 removes · F4 undoes', 'Clic reanuda · I: detalles · F1 elimina · F4 deshace'],
  'rec.hint': ['Clique abre as opções · F1 ou F3 apaga', 'Click opens options · F1 or F3 deletes', 'Clic abre opciones · F1 o F3 elimina'],
  'favorites.empty': ['Abra os detalhes de um título para favoritar.', 'Open a title to add it to favorites.', 'Abre los detalles de un título para marcarlo.'],
  'detail.trailer_no_youtube': ['YouTube não encontrado neste computador.', 'YouTube not found on this computer.', 'No se encontró YouTube en este equipo.'],
  'audio.none_help': ['Neste computador o app não processa o áudio. Para igualar o volume, use os ajustes de som do sistema.', 'On this computer the app does not process audio. To even out the volume, use the system sound settings.', 'En este equipo la app no procesa el audio. Para igualar el volumen, usa los ajustes de sonido del sistema.'],
  'onb.lang_hint': ['Clique no idioma.', 'Click a language.', 'Haz clic en un idioma.'],
  'series.skip_hint': ['Pular abertura', 'Skip intro', 'Saltar intro'],
  'epg.wish_watch': ['Assistir', 'Watch', 'Ver'],
  'rec.mini_guide_hint': ['', '', ''],
  'cloud_backup.restore_hint': ['Digite o código ou envie pelo celular pareado (os traços são opcionais).', 'Type the code or send it from the paired phone (dashes are optional).', 'Escribe el código o envíalo desde el móvil vinculado (los guiones son opcionales).'],
  'account.conflict_discarded': ['Atenção: havia mudanças locais não enviadas, mas uma alteração mais recente do painel ou de outro aparelho venceu o conflito e substituirá o que foi mudado aqui.', 'Attention: there were unsent local changes, but a newer change from the panel or another device won the conflict and will replace what was changed here.', 'Atención: había cambios locales sin enviar, pero un cambio más reciente del panel o de otro dispositivo ganó el conflicto y reemplazará lo cambiado aquí.'],
  'history.removed_undo': ['Removido · Desfazer', 'Removed · Undo', 'Eliminado · Deshacer'],
  'set.add_m3u_file': ['Arquivo M3U local', 'Local M3U file', 'Archivo M3U local'],
  'set.dns_tv_help1': ['Neste computador, a escolha em Rede e DNS vale para listas, guia e vídeos.', 'On this computer, the choice in Network and DNS applies to playlists, guide and videos.', 'En este equipo, la elección en Red y DNS se aplica a listas, guía y vídeos.'],
  'set.dns_tv_help2': ['Se preferir, altere o DNS do sistema operacional ou defina um servidor alternativo na lista.', 'If you prefer, change the operating system DNS or set an alternative server on the playlist.', 'Si lo prefieres, cambia el DNS del sistema operativo o define un servidor alternativo en la lista.'],
  'set.source_actions': ['{0}: clique para abrir as opções', '{0}: click to open options', '{0}: haz clic para abrir las opciones'],
  'set.shortcuts_conflict': ['Tecla já usada; escolha outra. ' + BACK_HINT[0] + '.', 'Key already in use; choose another. ' + BACK_HINT[1] + '.', 'Tecla ya asignada; elige otra. ' + BACK_HINT[2] + '.'],
  'set.shortcuts_pick': ['Pressione a próxima tecla. Esc cancela.', 'Press the next key. Esc cancels.', 'Pulsa la siguiente tecla. Esc cancela.'],
  'set.lang_auto': ['Automático (idioma do computador)', 'Automatic (computer language)', 'Automático (idioma del equipo)'],
  'form.hint': ['Enter confirma o campo · Esc fecha', 'Enter confirms the field · Esc closes', 'Enter confirma el campo · Esc cierra'],
  'first.subtitle': ['Traga a sua lista e assista no computador', 'Bring your playlist and watch it on your computer', 'Trae tu lista y mírala en el ordenador'],
  'pin.hint': ['Digite os números no teclado ou clique neles', 'Type the numbers or click them', 'Escribe los números o haz clic en ellos'],
  'imdb.waiting': ['Começa quando o app estiver parado', 'Starts when the app is idle', 'Empieza cuando la app esté inactiva'],
  'background.stop_hint': ['O progresso salvo será mantido. Com o automático ligado, a tarefa volta sozinha na próxima vez que o app estiver parado.', 'Saved progress will be kept. If automatic updates are enabled, the task will resume the next time the app is idle.', 'Se conservará el progreso guardado. Con la actualización automática activada, la tarea volverá la próxima vez que la app esté inactiva.'],
  'err.dns_tv': ['Não foi possível acessar o servidor (DNS). Configure outro DNS neste computador ou defina um servidor alternativo na lista.', 'Could not reach the server (DNS). Set another DNS on this computer or set an alternative server on the playlist.', 'No se pudo acceder al servidor (DNS). Configura otro DNS en este equipo o define un servidor alternativo en la lista.'],
  'set.dns_tv_help3': ['Ou use "Servidor alternativo" na lista (Listas > clique na lista).', 'Or use "Alternative server" on the playlist (Playlists > click the playlist).', 'O usa "Servidor alternativo" en la lista (Listas > clic en la lista).'],
  'first.type': ['Adicionar a lista', 'Add the playlist', 'Añadir la lista'],
  'first.step3': ['Pronto: a lista chega ao computador e começa a carregar.', 'Done: the playlist arrives on the computer and starts loading.', 'Listo: la lista llega al equipo y empieza a cargar.'],
  'first.failed_hint': ['Confira a internet e tente de novo, ou digite o endereço.', 'Check the internet connection and try again, or type the address.', 'Revisa la conexión e inténtalo de nuevo, o escribe la dirección.'],
  'account.choose_device': ['Qual aparelho representa este computador?', 'Which device is this computer?', '¿Qué dispositivo es este equipo?'],
  'account.applied': ['Mudanças aplicadas neste computador.', 'Changes applied to this computer.', 'Cambios aplicados en este equipo.'],
  'account.arriving': ['Conteúdo preparado para este computador. Listas que vão chegar: {0}. Perfis: {1}.', 'Content prepared for this computer. Playlists arriving: {0}. Profiles: {1}.', 'Contenido preparado para este equipo. Listas que llegarán: {0}. Perfiles: {1}.'],
  'account.del_intro': ['Serão apagados deste computador: {0}.', 'Will be deleted from this computer: {0}.', 'Se eliminarán de este equipo: {0}.'],
  'account.del_keep': ['Manter neste computador', 'Keep on this computer', 'Conservar en este equipo'],
  'account.del_blocked_keeps': ['Não pode ser apagado e continua neste computador: {0} (perfil principal ou último perfil adulto).', 'Cannot be deleted and stays on this computer: {0} (main profile or last adult profile).', 'No se puede eliminar y sigue en este equipo: {0} (perfil principal o último perfil adulto).'],
  'account.password_changed': ['A senha da conta pode ter mudado. Saia da conta e entre de novo; suas listas continuam no computador.', 'The account password may have changed. Sign out of the account and sign in again; your playlists stay on the computer.', 'Puede que la contraseña haya cambiado. Sal de la cuenta y vuelve a entrar; tus listas siguen en el equipo.'],
  'account.phone_received': ['Pedido recebido do celular. Conclua no computador.', 'Request received from phone. Complete it on the computer.', 'Solicitud recibida del móvil. Complétala en el equipo.'],
};

/** Teclas de navegação: a partir delas o anel de foco aparece; o mouse o esconde. */
const NAV_KEYS = ['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Tab', 'Enter', 'PageUp', 'PageDown'];

const TAB_STOPS = '.focusable, .pbtn, .menu-item, button, input, select, a[href]';

interface WindowStateReply {
  maximized: boolean;
  fullscreen: boolean;
}

export function installDesktop(back: () => void): void {
  if (!isDesktopUi()) return;
  overrideStrings(DESKTOP_STRINGS);
  const root = document.documentElement;

  // o hover não move o foco: um clique abre, e o teclado continua de onde estava
  for (const type of ['mouseenter', 'mouseover', 'mouseleave']) window.addEventListener(type, (e) => e.stopPropagation(), true);

  let tabbed: HTMLElement | null = null;
  const untab = () => {
    tabbed?.classList.remove('tab-focus');
    tabbed = null;
  };
  const keyboard = (on: boolean) => {
    root.classList.toggle('by-key', on);
    if (!on) untab();
  };

  window.addEventListener('mousemove', () => keyboard(false), { passive: true });
  window.addEventListener('mousedown', (e) => {
    keyboard(false);
    // botão "voltar" do mouse
    if (e.button === 3) {
      e.preventDefault();
      back();
    }
  }, true);
  window.addEventListener('mouseup', (e) => { if (e.button === 3 || e.button === 4) e.preventDefault(); }, true);

  window.addEventListener('keydown', (e) => {
    if (e.altKey && e.key === 'ArrowLeft') {
      e.preventDefault();
      e.stopImmediatePropagation();
      back();
      return;
    }
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    if (NAV_KEYS.includes(e.key)) keyboard(true);
    if (e.key === 'Tab') {
      e.preventDefault();
      e.stopImmediatePropagation();
      const next = nextStop(tabbed ?? (document.activeElement as HTMLElement | null), e.shiftKey);
      untab();
      if (!next) return;
      (document.activeElement as HTMLElement | null)?.blur?.();
      tabbed = next;
      next.classList.add('tab-focus');
      if (next.tagName === 'INPUT' || next.tagName === 'SELECT') next.focus();
      next.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    } else if (
      tabbed && tabbed.isConnected
      && tabbed.tagName !== 'INPUT' && tabbed.tagName !== 'SELECT' && tabbed.tagName !== 'TEXTAREA'
      && (e.key === 'Enter' || (e.key === ' ' && (!document.body.classList.contains('in-player') || !!tabbed.closest('.modal-bg'))))
    ) {
      e.preventDefault();
      e.stopImmediatePropagation();
      const target = tabbed;
      untab();
      target.click();
    } else if (NAV_KEYS.includes(e.key)) untab();
  }, true);

  titleBar();
}

/** Indica se o elemento pode receber foco pelo Tab no computador. */
export function isTabStop(el: HTMLElement): boolean {
  if (el.getClientRects().length === 0) return false;
  if (el.closest('.tn-titlebar')) return false;
  if (el.getAttribute('tabindex') === '-1' || el.tabIndex < 0) return false;
  if (el.classList.contains('disabled') || el.getAttribute('aria-disabled') === 'true') return false;
  if (el.classList.contains('search-field') && el.querySelector('.sf-input')) return false;
  return getComputedStyle(el).visibility !== 'hidden';
}

/** Próximo elemento da ordem do Tab, dentro do diálogo aberto quando há um. */
function nextStop(current: HTMLElement | null, reverse: boolean): HTMLElement | null {
  const modals = document.querySelectorAll('.modal-bg');
  const scope: ParentNode = modals.length ? modals[modals.length - 1] : document;
  const stops = Array.from(scope.querySelectorAll<HTMLElement>(TAB_STOPS)).filter(isTabStop);
  if (!stops.length) return null;
  const at = current ? stops.indexOf(current) : -1;
  return stops[at < 0 ? (reverse ? stops.length - 1 : 0) : (at + (reverse ? -1 : 1) + stops.length) % stops.length];
}

const ICON = (path: string) => `<svg viewBox="0 0 12 12" width="12" height="12" fill="none" stroke="currentColor" stroke-width="1">${path}</svg>`;
const MINIMIZE = ICON('<path d="M1 6.5h10"/>');
const MAXIMIZE = ICON('<rect x="1.5" y="1.5" width="9" height="9" rx="1"/>');
const RESTORE = ICON('<rect x="1.5" y="3.5" width="7" height="7" rx="1"/><path d="M3.5 3.5v-1a1 1 0 0 1 1-1h5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1h-1"/>');
const CLOSE = ICON('<path d="M1.5 1.5l9 9M10.5 1.5l-9 9"/>');

function titleBar(): void {
  const mac = /Macintosh|Mac OS X/.test(navigator.userAgent);
  document.documentElement.classList.toggle('mac', mac);
  const bar = document.createElement('div');
  bar.className = 'tn-titlebar';
  // arrastar move a janela; duplo clique maximiza
  bar.addEventListener('mousedown', (e) => {
    if (e.button !== 0 || (e.target as HTMLElement).closest('button')) return;
    e.preventDefault();
    shellCall(e.detail === 2 ? 'toggleMaximize' : 'dragWindow');
    if (e.detail === 2) sync();
  });
  bar.addEventListener('dblclick', (e) => e.stopPropagation());
  bar.addEventListener('click', (e) => e.stopPropagation());
  let maximize: HTMLButtonElement | null = null;
  if (!mac) {
    const make = (cls: string, icon: string, label: string, method: string) => {
      const button = document.createElement('button');
      button.type = 'button';
      button.className = cls;
      button.tabIndex = -1;
      button.innerHTML = icon;
      button.setAttribute('aria-label', label);
      button.addEventListener('click', () => {
        shellCall(method);
        sync();
      });
      bar.appendChild(button);
      return button;
    };
    make('tn-min', MINIMIZE, tr('desktop.minimize'), 'minimizeWindow');
    maximize = make('tn-max', MAXIMIZE, tr('desktop.maximize'), 'toggleMaximize');
    make('tn-close', CLOSE, tr('desktop.close'), 'exitApp');
  }
  document.body.appendChild(bar);

  let timer: ReturnType<typeof setTimeout> | undefined;
  function sync(): void {
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => {
      const state = shellCall('windowState') as WindowStateReply | null;
      if (!state) return;
      document.documentElement.classList.toggle('fullscreen', state.fullscreen);
      if (maximize) {
        maximize.innerHTML = state.maximized ? RESTORE : MAXIMIZE;
        maximize.setAttribute('aria-label', tr(state.maximized ? 'desktop.restore' : 'desktop.maximize'));
      }
    }, 120);
  }
  window.addEventListener('resize', sync);
  sync();
}

const SPEAKER = '<svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 9h4l5-4v14l-5-4H4z"/><path d="M16.5 8.5a5 5 0 0 1 0 7"/></svg>';
const EXPAND = '<svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5"/></svg>';

export interface PlayerControls {
  controls: HTMLElement;
  bar: HTMLElement;
  fill: HTMLElement;
  seekable(): boolean;
  duration(): number;
  seek(fraction: number): void;
  keepVisible(): void;
}

/** O controle não fica com o foco depois do mouse: as teclas voltam a ser do player. */
export function releaseAfterUse(control: Pick<HTMLElement, 'addEventListener' | 'blur'>): void {
  for (const type of ['pointerup', 'pointercancel', 'change']) control.addEventListener(type, () => control.blur());
}

/** Volume, tela cheia e barra de tempo arrastável (a busca só sai ao soltar). */
export function decoratePlayer(p: PlayerControls): void {
  const volume = document.createElement('label');
  volume.className = 'tn-volume';
  volume.innerHTML = `${SPEAKER}<input type="range" min="0" max="130" step="1" value="100">`;
  const slider = volume.querySelector('input') as HTMLInputElement;
  slider.setAttribute('aria-label', tr('desktop.volume'));
  const current = () => (shellCall('volumeState') as { volume: number | null } | null)?.volume ?? null;
  slider.addEventListener('input', () => {
    const from = current();
    if (from !== null) shellCall('changeVolume', Number(slider.value) - from);
    p.keepVisible();
  });
  volume.addEventListener('pointerenter', () => {
    const now = current();
    if (now !== null) slider.value = String(Math.round(now));
  });
  releaseAfterUse(slider);
  volume.addEventListener('click', (e) => e.stopPropagation());
  const full = document.createElement('button');
  full.type = 'button';
  full.className = 'pbtn tn-full';
  full.innerHTML = EXPAND;
  full.setAttribute('aria-label', tr('desktop.fullscreen'));
  full.addEventListener('click', (e) => {
    e.stopPropagation();
    shellCall('toggleFullscreen');
  });
  p.controls.appendChild(volume);
  p.controls.appendChild(full);

  const tip = document.createElement('div');
  tip.className = 'tn-seek-tip';
  p.bar.parentElement?.insertBefore(tip, p.bar);
  let dragging = false;
  const fraction = (e: PointerEvent) => {
    const box = p.bar.getBoundingClientRect();
    return box.width > 0 ? Math.max(0, Math.min(1, (e.clientX - box.left) / box.width)) : 0;
  };
  const showTip = (e: PointerEvent) => {
    const total = p.duration();
    if (!p.seekable() || total <= 0) return;
    const at = fraction(e);
    tip.textContent = fmtDuration(Math.round((total * at) / 1000));
    tip.style.left = `${p.bar.offsetLeft + p.bar.offsetWidth * at}px`;
    tip.style.top = `${p.bar.offsetTop - 30}px`;
    tip.classList.add('on');
    if (dragging) p.fill.style.width = `${at * 100}%`;
  };
  p.bar.addEventListener('pointerdown', (e) => {
    if (!p.seekable() || e.button !== 0) return;
    dragging = true;
    p.bar.classList.add('dragging');
    p.bar.setPointerCapture(e.pointerId);
    showTip(e);
  });
  p.bar.addEventListener('pointermove', (e) => {
    showTip(e);
    p.keepVisible();
  });
  p.bar.addEventListener('pointerup', (e) => {
    if (!dragging) return;
    dragging = false;
    p.bar.classList.remove('dragging');
    p.seek(fraction(e));
  });
  p.bar.addEventListener('lostpointercapture', () => {
    dragging = false;
    p.bar.classList.remove('dragging');
  });
  p.bar.addEventListener('pointerleave', () => tip.classList.remove('on'));
}
