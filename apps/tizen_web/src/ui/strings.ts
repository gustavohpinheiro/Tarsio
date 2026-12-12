/** Textos da interface (pt-BR, en, es). Avisos e assistente vêm do núcleo Rust (`engine.t`). */

export type Lang = 'pt-BR' | 'en' | 'es';

type Row = [pt: string, en: string, es: string];

const S: Record<string, Row> = {
  'app.name': ['Tarsio', 'Tarsio', 'Tarsio'],
  'nav.home': ['Início', 'Home', 'Inicio'],
  'nav.live': ['Ao vivo', 'Live', 'En vivo'],
  'nav.movies': ['Filmes', 'Movies', 'Películas'],
  'nav.series': ['Séries', 'Series', 'Series'],
  'nav.guide': ['Guia', 'Guide', 'Guía'],
  'nav.favorites': ['Favoritos', 'Favorites', 'Favoritos'],
  'nav.search': ['Busca', 'Search', 'Búsqueda'],
  'nav.settings': ['Configurações', 'Settings', 'Ajustes'],
  'common.all': ['Todos', 'All', 'Todos'],
  'common.back': ['Voltar', 'Back', 'Volver'],
  'common.ok': ['OK', 'OK', 'OK'],
  'common.cancel': ['Cancelar', 'Cancel', 'Cancelar'],
  'common.save': ['Salvar', 'Save', 'Guardar'],
  'common.remove': ['Remover', 'Remove', 'Eliminar'],
  'common.refresh': ['Atualizar', 'Refresh', 'Actualizar'],
  'common.on': ['Ligado', 'On', 'Activado'],
  'common.off': ['Desligado', 'Off', 'Desactivado'],
  'common.loading': ['Carregando…', 'Loading…', 'Cargando…'],
  'common.none': ['Nada por aqui', 'Nothing here', 'Nada aquí'],
  'common.items': ['itens', 'items', 'elementos'],
  'home.continue': ['Continuar assistindo', 'Continue watching', 'Continuar viendo'],
  'home.favorites': ['Favoritos', 'Favorites', 'Favoritos'],
  'home.sources': ['Suas fontes', 'Your sources', 'Tus fuentes'],
  'home.counts': ['{live} canais · {vod} filmes · {series} séries', '{live} channels · {vod} movies · {series} series', '{live} canales · {vod} películas · {series} series'],
  'home.hint': ['Use as setas para navegar. OK abre. Voltar retorna.', 'Use the arrows to navigate. OK opens. Back returns.', 'Usa las flechas para navegar. OK abre. Volver regresa.'],
  'empty.cta': ['Adicionar fonte', 'Add source', 'Añadir fuente'],
  'live.now': ['Agora', 'Now', 'Ahora'],
  'live.next': ['A seguir', 'Next', 'A continuación'],
  'live.noepg': ['Sem informações de programação', 'No programme information', 'Sin información de programación'],
  'live.press_ok': ['OK para assistir em tela cheia', 'Press OK to watch full screen', 'OK para ver a pantalla completa'],
  'live.favorite': ['Favoritar', 'Favorite', 'Favorito'],
  'live.favorites_cat': ['★ Favoritos', '★ Favorites', '★ Favoritos'],
  'live.locked': ['Categoria bloqueada. Digite o PIN.', 'Locked category. Enter the PIN.', 'Categoría bloqueada. Introduce el PIN.'],
  'player.tracks': ['Faixas e opções', 'Tracks and options', 'Pistas y opciones'],
  'player.audio': ['Áudio', 'Audio', 'Audio'],
  'player.subtitles': ['Legendas', 'Subtitles', 'Subtítulos'],
  'player.subtitles_off': ['Sem legenda', 'No subtitles', 'Sin subtítulos'],
  'player.aspect': ['Proporção', 'Aspect ratio', 'Proporción'],
  'player.catchup': ['Reassistir (catch-up)', 'Watch again (catch-up)', 'Ver de nuevo (catch-up)'],
  'player.catchup_none': ['Este canal não oferece catch-up.', 'This channel has no catch-up.', 'Este canal no ofrece catch-up.'],
  'player.catchup_fail': ['Não foi possível abrir o catch-up: {0}', 'Could not open catch-up: {0}', 'No se pudo abrir el catch-up: {0}'],
  'player.error': ['Não foi possível reproduzir.', 'Could not play this stream.', 'No se pudo reproducir.'],
  'player.buffering': ['Carregando…', 'Buffering…', 'Cargando…'],
  'player.resume_from': ['Retomando de {0}', 'Resuming from {0}', 'Reanudando desde {0}'],
  'player.tracks_none': ['Nenhuma faixa extra disponível', 'No extra tracks available', 'No hay pistas adicionales'],
  'guide.title': ['Guia de programação', 'Programme guide', 'Guía de programación'],
  'guide.no_epg': ['Sem EPG carregado. Configure a URL do EPG em Configurações.', 'No EPG loaded. Set the EPG URL in Settings.', 'Sin EPG cargada. Configura la URL en Ajustes.'],
  'guide.no_programme': ['(sem programação)', '(no programme)', '(sin programación)'],
  'detail.watch': ['Assistir', 'Watch', 'Ver'],
  'detail.resume': ['Retomar de {0}', 'Resume from {0}', 'Reanudar desde {0}'],
  'detail.favorite': ['Favoritar', 'Favorite', 'Favorito'],
  'detail.unfavorite': ['Remover dos favoritos', 'Remove from favorites', 'Quitar de favoritos'],
  'detail.seasons': ['Temporadas', 'Seasons', 'Temporadas'],
  'detail.season': ['Temporada {0}', 'Season {0}', 'Temporada {0}'],
  'detail.episode': ['Episódio {0}', 'Episode {0}', 'Episodio {0}'],
  'detail.loading_eps': ['Carregando episódios…', 'Loading episodes…', 'Cargando episodios…'],
  'search.placeholder': ['Digite para buscar', 'Type to search', 'Escribe para buscar'],
  'search.space': ['espaço', 'space', 'espacio'],
  'search.clear': ['limpar', 'clear', 'borrar'],
  'search.results': ['{0} resultados', '{0} results', '{0} resultados'],
  'search.empty': ['Nenhum resultado', 'No results', 'Sin resultados'],
  'set.sources': ['Fontes', 'Sources', 'Fuentes'],
  'set.epg': ['Guia (EPG)', 'Guide (EPG)', 'Guía (EPG)'],
  'set.player': ['Player', 'Player', 'Reproductor'],
  'set.parental': ['Controle parental', 'Parental control', 'Control parental'],
  'set.language': ['Idioma', 'Language', 'Idioma'],
  'set.light': ['Modo leve', 'Light mode', 'Modo ligero'],
  'set.light_hint': ['Sem logos, sem prévia de vídeo e sem animações', 'No logos, no video preview, no animations', 'Sin logos, sin vista previa ni animaciones'],
  'set.backup': ['Exportar / importar', 'Export / import', 'Exportar / importar'],
  'set.about': ['Sobre', 'About', 'Acerca de'],
  'set.add_m3u_url': ['Adicionar lista M3U (URL)', 'Add M3U playlist (URL)', 'Añadir lista M3U (URL)'],
  'set.add_m3u_file': ['Arquivo M3U local (dev)', 'Local M3U file (dev)', 'Archivo M3U local (dev)'],
  'set.add_xtream': ['Adicionar Xtream', 'Add Xtream', 'Añadir Xtream'],
  'set.no_sources': ['Nenhuma fonte cadastrada.', 'No sources yet.', 'Aún no hay fuentes.'],
  'set.source_actions': ['{0}: OK atualiza · Amarelo remove', '{0}: OK refreshes · Yellow removes', '{0}: OK actualiza · Amarillo elimina'],
  'set.epg_url': ['URL do EPG (XMLTV, .xml ou .gz)', 'EPG URL (XMLTV, .xml or .gz)', 'URL de la EPG (XMLTV, .xml o .gz)'],
  'set.epg_load': ['Baixar EPG agora', 'Download EPG now', 'Descargar EPG ahora'],
  'set.epg_shift': ['Ajuste de horário do EPG (horas)', 'EPG time shift (hours)', 'Ajuste horario de la EPG (horas)'],
  'set.epg_status': ['EPG: {0} canais casados', 'EPG: {0} channels matched', 'EPG: {0} canales emparejados'],
  'set.buffer': ['Buffer inicial', 'Initial buffer', 'Búfer inicial'],
  'set.passthrough': ['Áudio passthrough', 'Audio passthrough', 'Audio passthrough'],
  'set.user_agent': ['User-Agent global (opcional)', 'Global User-Agent (optional)', 'User-Agent global (opcional)'],
  'set.pin_set': ['Definir PIN', 'Set PIN', 'Definir PIN'],
  'set.pin_change': ['Alterar PIN', 'Change PIN', 'Cambiar PIN'],
  'set.pin_remove': ['Remover PIN e bloqueios', 'Remove PIN and locks', 'Quitar PIN y bloqueos'],
  'set.pin_lock': ['Bloquear agora', 'Lock now', 'Bloquear ahora'],
  'set.pin_unlock': ['Desbloquear com PIN', 'Unlock with PIN', 'Desbloquear con PIN'],
  'set.pin_cats': ['Categorias bloqueadas', 'Locked categories', 'Categorías bloqueadas'],
  'set.pin_wrong': ['PIN incorreto', 'Wrong PIN', 'PIN incorrecto'],
  'set.pin_new': ['Novo PIN (4 a 8 dígitos)', 'New PIN (4 to 8 digits)', 'Nuevo PIN (4 a 8 dígitos)'],
  'set.export': ['Exportar configuração (JSON)', 'Export configuration (JSON)', 'Exportar configuración (JSON)'],
  'set.import_url': ['Importar de uma URL', 'Import from a URL', 'Importar desde una URL'],
  'set.import_last': ['Importar último backup deste aparelho', 'Import last backup on this device', 'Importar la última copia de este equipo'],
  'set.backup_note': ['A configuração exportada não inclui senhas.', 'Exported configuration never includes passwords.', 'La configuración exportada no incluye contraseñas.'],
  'set.exported': ['Backup salvo neste aparelho.', 'Backup saved on this device.', 'Copia guardada en este equipo.'],
  'set.imported': ['Configuração importada.', 'Configuration imported.', 'Configuración importada.'],
  'set.import_secret': ['Fontes Xtream importadas precisam da senha: edite-as.', 'Imported Xtream sources need the password: edit them.', 'Las fuentes Xtream importadas necesitan la contraseña: edítalas.'],
  'set.clear_cache': ['Limpar dados em cache', 'Clear cached data', 'Borrar datos en caché'],
  'set.version': ['Versão {0}. Este aplicativo não fornece conteúdo.', 'Version {0}. This app provides no content.', 'Versión {0}. Esta aplicación no ofrece contenido.'],
  'form.name': ['Nome', 'Name', 'Nombre'],
  'form.url': ['URL da lista', 'Playlist URL', 'URL de la lista'],
  'form.path': ['Caminho do arquivo no computador', 'File path on the computer', 'Ruta del archivo en el equipo'],
  'form.server': ['Servidor (http://host:porta)', 'Server (http://host:port)', 'Servidor (http://host:puerto)'],
  'form.user': ['Usuário', 'Username', 'Usuario'],
  'form.pass': ['Senha', 'Password', 'Contraseña'],
  'form.ua': ['User-Agent (opcional)', 'User-Agent (optional)', 'User-Agent (opcional)'],
  'form.refresh': ['Atualizar a cada (horas, 0 = manual)', 'Refresh every (hours, 0 = manual)', 'Actualizar cada (horas, 0 = manual)'],
  'form.submit': ['Adicionar', 'Add', 'Añadir'],
  'form.hint': ['OK edita o campo. Voltar fecha o teclado.', 'OK edits the field. Back closes the keyboard.', 'OK edita el campo. Volver cierra el teclado.'],
  'form.required': ['Preencha os campos obrigatórios.', 'Fill in the required fields.', 'Rellena los campos obligatorios.'],
  'form.cleartext': ['Atenção: este endereço usa HTTP sem criptografia.', 'Warning: this address uses unencrypted HTTP.', 'Atención: esta dirección usa HTTP sin cifrar.'],
  'status.downloading': ['Baixando {0}…', 'Downloading {0}…', 'Descargando {0}…'],
  'status.parsing': ['Processando {0}…', 'Processing {0}…', 'Procesando {0}…'],
  'status.epg': ['Atualizando o guia (EPG)…', 'Updating the guide (EPG)…', 'Actualizando la guía (EPG)…'],
  'status.done': ['Fonte atualizada: {0}', 'Source updated: {0}', 'Fuente actualizada: {0}'],
  'status.error': ['Falha em {0}: {1}', 'Failed on {0}: {1}', 'Error en {0}: {1}'],
  'onb.lang_hint': ['Escolha com as setas e OK.', 'Pick with the arrows and OK.', 'Elige con las flechas y OK.'],
  'onb.disclaimer': ['O Tarsio é apenas um reprodutor: não fornece canais, listas nem conteúdo.', 'Tarsio is only a player: it provides no channels, playlists or content.', 'Tarsio es solo un reproductor: no ofrece canales, listas ni contenido.'],
  'confirm.remove': ['Remover a fonte "{0}"?', 'Remove source "{0}"?', '¿Eliminar la fuente "{0}"?'],
  'confirm.clear': ['Apagar playlists e EPG guardados neste aparelho?', 'Delete playlists and EPG stored on this device?', '¿Borrar listas y EPG guardadas en este equipo?'],
  'toast.fav_on': ['Adicionado aos favoritos', 'Added to favorites', 'Añadido a favoritos'],
  'toast.fav_off': ['Removido dos favoritos', 'Removed from favorites', 'Quitado de favoritos'],
  'toast.secret': ['Fontes Xtream importadas precisam da senha.', 'Imported Xtream sources need the password.', 'Las fuentes Xtream importadas necesitan la contraseña.'],
  'confirm.exit': ['Sair do Tarsio?', 'Exit Tarsio?', '¿Salir de Tarsio?'],
  'player.hints': ['Vermelho ★ · Verde catch-up · Azul faixas · Amarelo último canal', 'Red ★ · Green catch-up · Blue tracks · Yellow last channel', 'Rojo ★ · Verde catch-up · Azul pistas · Amarillo último canal'],
  'boot.loading': ['Iniciando…', 'Starting…', 'Iniciando…'],
  'boot.error': ['Não foi possível iniciar o núcleo: {0}', 'Could not start the core: {0}', 'No se pudo iniciar el núcleo: {0}'],
};

let current: Lang = 'pt-BR';

export function setLang(l: Lang): void {
  current = l;
}

export function getLang(): Lang {
  return current;
}

const IDX: Record<Lang, 0 | 1 | 2> = { 'pt-BR': 0, en: 1, es: 2 };

/** Traduz uma chave; `{0}`, `{1}` ou `{nome}` recebem os parâmetros. */
export function tr(key: string, ...params: (string | number)[]): string;
export function tr(key: string, params: Record<string, string | number>): string;
export function tr(key: string, ...rest: unknown[]): string {
  const row = S[key];
  let s = row ? row[IDX[current]] || row[1] : key;
  const first = rest[0];
  if (first && typeof first === 'object') {
    const o = first as Record<string, string | number>;
    s = s.replace(/\{(\w+)\}/g, (_m, k: string) => (k in o ? String(o[k]) : `{${k}}`));
  } else {
    s = s.replace(/\{(\d+)\}/g, (_m, i: string) => (rest[Number(i)] !== undefined ? String(rest[Number(i)]) : ''));
  }
  return s;
}

export function hasKey(key: string): boolean {
  return key in S;
}

/** Chaves de todas as linhas (para o teste de completude). */
export function allKeys(): string[] {
  return Object.keys(S);
}

export function rowOf(key: string): Row | undefined {
  return S[key];
}

/** Formata segundos como h:mm:ss ou m:ss. */
export function fmtDuration(totalSec: number): string {
  const s = Math.max(0, Math.floor(totalSec));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = s % 60;
  const p = (n: number) => (n < 10 ? '0' + n : String(n));
  return h > 0 ? `${h}:${p(m)}:${p(ss)}` : `${m}:${p(ss)}`;
}

export function fmtClock(sec: number): string {
  const d = new Date(sec * 1000);
  const p = (n: number) => (n < 10 ? '0' + n : String(n));
  return `${p(d.getHours())}:${p(d.getMinutes())}`;
}
