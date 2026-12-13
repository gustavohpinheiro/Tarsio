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
  'set.source_actions': ['{0}: OK abre as opções · Amarelo remove', '{0}: OK opens options · Yellow removes', '{0}: OK abre las opciones · Amarillo elimina'],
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
  'watched.badge': ['Assistido', 'Watched', 'Visto'],
  'watched.mark': ['Marcar como assistido', 'Mark as watched', 'Marcar como visto'],
  'watched.unmark': ['Desmarcar assistido', 'Unmark watched', 'Desmarcar visto'],
  'imdb.title': ['Notas do IMDb', 'IMDb ratings', 'Notas de IMDb'],
  'imdb.attribution': ['Informações cortesia do IMDb (https://www.imdb.com). Usado com permissão.', 'Information courtesy of IMDb (https://www.imdb.com). Used with permission.', 'Información cortesía de IMDb (https://www.imdb.com). Usado con permiso.'],
  'imdb.noncommercial': ['Dados das bases públicas do IMDb, só para uso pessoal e não comercial.', 'Data from the public IMDb datasets, for personal and non-commercial use only.', 'Datos de las bases públicas de IMDb, solo para uso personal y no comercial.'],
  'imdb.fetch': ['Buscar notas do IMDb', 'Fetch IMDb ratings', 'Buscar notas de IMDb'],
  'imdb.update': ['Atualizar notas do IMDb', 'Update IMDb ratings', 'Actualizar notas de IMDb'],
  'imdb.redo': ['Refazer casamento', 'Redo matching', 'Rehacer coincidencias'],
  'imdb.redo_hint': ['Apaga as notas guardadas e refaz tudo (~770 MB).', 'Erases stored ratings and redoes everything (~770 MB).', 'Borra las notas guardadas y rehace todo (~770 MB).'],
  'imdb.estimate_full': ['~770 MB de download, não fica guardado', '~770 MB download, not stored', '~770 MB de descarga, no se guarda'],
  'imdb.estimate_ratings': ['~9 MB de download (só as notas)', '~9 MB download (ratings only)', '~9 MB de descarga (solo las notas)'],
  'imdb.estimate_none': ['Nada a baixar', 'Nothing to download', 'Nada que descargar'],
  'imdb.running_full': ['Baixando e casando… {0} %', 'Downloading and matching… {0}%', 'Descargando y casando… {0} %'],
  'imdb.running_ratings': ['Atualizando notas… {0} %', 'Updating ratings… {0}%', 'Actualizando notas… {0} %'],
  'imdb.cancel': ['Cancelar', 'Cancel', 'Cancelar'],
  'imdb.status': ['{0} notas · {1} sem nota ainda', '{0} ratings · {1} without rating yet', '{0} notas · {1} sin nota aún'],
  'imdb.updated': ['Atualizado em {0}', 'Updated on {0}', 'Actualizado el {0}'],
  'imdb.never': ['Ainda não buscou as notas.', 'Ratings not fetched yet.', 'Aún no se buscaron las notas.'],
  'imdb.up_to_date': ['As notas já estão em dia.', 'Ratings are up to date.', 'Las notas ya están al día.'],
  'imdb.done': ['Notas do IMDb atualizadas.', 'IMDb ratings updated.', 'Notas de IMDb actualizadas.'],
  'imdb.auto': ['Atualização semanal automática', 'Automatic weekly update', 'Actualización semanal automática'],
  'imdb.dev_dir': ['Pasta local das bases IMDb (dev)', 'Local folder with IMDb datasets (dev)', 'Carpeta local de las bases IMDb (dev)'],
  'imdb.pending': ['sem nota ainda', 'no rating yet', 'sin nota aún'],
  'imdb.sort': ['Ordem: {0}', 'Order: {0}', 'Orden: {0}'],
  'imdb.sort.default': ['padrão', 'default', 'predeterminado'],
  'imdb.sort.rating': ['melhor nota', 'best rating', 'mejor nota'],
  'imdb.sort.rating7': ['nota 7+', 'rating 7+', 'nota 7+'],
  'tmdb.title': ['TMDb (opcional)', 'TMDb (optional)', 'TMDb (opcional)'],
  'tmdb.key': ['Chave do TMDb (opcional)', 'TMDb key (optional)', 'Clave de TMDb (opcional)'],
  'tmdb.key_set': ['Informar a chave do TMDb', 'Enter the TMDb key', 'Introducir la clave de TMDb'],
  'tmdb.key_replace': ['Trocar a chave do TMDb', 'Replace the TMDb key', 'Cambiar la clave de TMDb'],
  'tmdb.key_field': ['Chave (API v3) ou token (v4)', 'Key (API v3) or token (v4)', 'Clave (API v3) o token (v4)'],
  'tmdb.key_saved': ['Chave do TMDb guardada.', 'TMDb key saved.', 'Clave de TMDb guardada.'],
  'tmdb.key_remove': ['Remover a chave do TMDb', 'Remove the TMDb key', 'Eliminar la clave de TMDb'],
  'tmdb.key_removed': ['Chave do TMDb removida.', 'TMDb key removed.', 'Clave de TMDb eliminada.'],
  'tmdb.key_empty': ['Informe a chave.', 'Enter the key.', 'Introduce la clave.'],
  'tmdb.key_rejected': ['Chave do TMDb recusada. Confira a chave em Configurações > TMDb.', 'TMDb key rejected. Check the key in Settings > TMDb.', 'Clave de TMDb rechazada. Revisa la clave en Ajustes > TMDb.'],
  'tmdb.net_error': ['Não foi possível falar com o TMDb. Tente de novo mais tarde.', 'Could not reach TMDb. Try again later.', 'No se pudo contactar con TMDb. Inténtalo más tarde.'],
  'tmdb.test': ['Testar chave', 'Test key', 'Probar clave'],
  'tmdb.test_ok': ['Chave válida.', 'Key is valid.', 'Clave válida.'],
  'tmdb.test_fail': ['Teste da chave: {0}', 'Key test: {0}', 'Prueba de la clave: {0}'],
  'tmdb.testing': ['Testando…', 'Testing…', 'Probando…'],
  'tmdb.confirmed': ['Confirmados pela capa: {0}', 'Confirmed by poster: {0}', 'Confirmados por la carátula: {0}'],
  'tmdb.run': ['Conferir capas agora', 'Check posters now', 'Comprobar carátulas ahora'],
  'tmdb.redo': ['Conferir de novo', 'Check again', 'Comprobar de nuevo'],
  'tmdb.redo_hint': ['Esquece as conferências guardadas e confere tudo outra vez.', 'Forgets stored checks and checks everything again.', 'Olvida las comprobaciones guardadas y comprueba todo de nuevo.'],
  'tmdb.auto': ['Conferir automaticamente após atualizar as notas', 'Check automatically after updating ratings', 'Comprobar automáticamente tras actualizar las notas'],
  'tmdb.all': ['Verificar todos pela capa', 'Verify all by poster', 'Verificar todos por la carátula'],
  'tmdb.all_hint': ['Inclui também os casamentos que já pareciam certos (ano/único). Demora mais.', 'Also includes matches that already looked right (year/unique). Takes longer.', 'Incluye también las coincidencias que ya parecían correctas (año/único). Tarda más.'],
  'tmdb.estimate': ['Primeira conferência: ~{0} itens, cerca de {1} min', 'First check: ~{0} items, about {1} min', 'Primera comprobación: ~{0} elementos, unos {1} min'],
  'tmdb.estimate_none': ['Nenhum item a conferir agora.', 'Nothing to check right now.', 'Nada que comprobar ahora.'],
  'tmdb.running_checking': ['Conferindo capas… {0} de {1}', 'Checking posters… {0} of {1}', 'Comprobando carátulas… {0} de {1}'],
  'tmdb.running_ratings': ['Buscando as notas dos itens confirmados…', 'Fetching ratings of confirmed items…', 'Buscando las notas de los elementos confirmados…'],
  'tmdb.done': ['Conferência pelas capas concluída.', 'Poster check finished.', 'Comprobación por carátulas terminada.'],
  'tmdb.cancel': ['Cancelar', 'Cancel', 'Cancelar'],
  'tmdb.about': ['Usado só para confirmar filmes e séries pela capa e acertar as notas do IMDb. Sem chave, nada muda.', 'Used only to confirm movies and series by poster so IMDb ratings match better. Without a key nothing changes.', 'Se usa solo para confirmar películas y series por la carátula y acertar las notas de IMDb. Sin clave, nada cambia.'],
  'tmdb.attribution': ['Este produto usa a API do TMDB, mas não é endossado nem certificado pelo TMDB.', 'This product uses the TMDB API but is not endorsed or certified by TMDB.', 'Este producto usa la API de TMDB, pero no está respaldado ni certificado por TMDB.'],
  'tmdb.link': ['TMDb', 'TMDb', 'TMDb'],
  'tmdb.link_hint': ['https://www.themoviedb.org', 'https://www.themoviedb.org', 'https://www.themoviedb.org'],
  'tmdb.unsupported': ['Esta versão do núcleo não tem a conferência pelas capas.', 'This core version has no poster check.', 'Esta versión del núcleo no tiene la comprobación por carátulas.'],
  'imdb.tizen_note': ['Na TV a busca usa fetch direto aos servidores do IMDb (não verificado em todas as TVs).', 'On the TV the fetch goes straight to IMDb servers (not verified on every TV).', 'En la TV la descarga va directa a los servidores de IMDb (no verificado en todas las TV).'],
  'watched.n_of': ['{0}/{1} assistidos', '{0}/{1} watched', '{0}/{1} vistos'],
  'watched.n': ['{0} assistidos', '{0} watched', '{0} vistos'],
  'watched.marked': ['Marcado como assistido', 'Marked as watched', 'Marcado como visto'],
  'watched.unmarked': ['Desmarcado', 'Unmarked', 'Desmarcado'],
  'filter.all': ['Todos', 'All', 'Todos'],
  'filter.unwatched': ['Não assistidos', 'Unwatched', 'No vistos'],
  'filter.watched': ['Assistidos', 'Watched', 'Vistos'],
  'detail.season_eps': ['{0} episódios', '{0} episodes', '{0} episodios'],
  'detail.season_seen': ['{0} de {1} vistos', '{0} of {1} watched', '{0} de {1} vistos'],
  'detail.season_done': ['✓ Vista', '✓ Watched', '✓ Vista'],
  'boot.error': ['Não foi possível iniciar o núcleo: {0}', 'Could not start the core: {0}', 'No se pudo iniciar el núcleo: {0}'],
  'nav.continue': ['Continuar', 'Continue', 'Continuar'],
  'nav.back_btn': ['← Voltar', '← Back', '← Volver'],
  'home.recent': ['Canais recentes', 'Recent channels', 'Canales recientes'],
  'home.movies': ['Filmes', 'Movies', 'Películas'],
  'home.series': ['Séries', 'Series', 'Series'],
  'home.hero_empty': ['Selecione um item para ver os detalhes', 'Select an item to see details', 'Selecciona un elemento para ver detalles'],
  'cont.title': ['Continuar assistindo', 'Continue watching', 'Continuar viendo'],
  'cont.empty': ['Nada em andamento. Filmes e episódios que você começar a assistir aparecem aqui.', 'Nothing in progress. Movies and episodes you start watching show up here.', 'Nada en curso. Las películas y episodios que empieces aparecen aquí.'],
  'cont.hint': ['OK retoma · Vermelho remove da lista', 'OK resumes · Red removes from the list', 'OK reanuda · Rojo quita de la lista'],
  'cont.removed': ['Removido de "Continuar assistindo"', 'Removed from "Continue watching"', 'Quitado de "Continuar viendo"'],
  'cont.remove': ['Remover da lista', 'Remove from list', 'Quitar de la lista'],
  'search.in_cat': ['Buscar nesta categoria', 'Search in this category', 'Buscar en esta categoría'],
  'search.all_cats': ['Todas as categorias', 'All categories', 'Todas las categorías'],
  'search.this_cat': ['Só esta categoria', 'This category only', 'Solo esta categoría'],
  'search.kbd': ['Teclado', 'Keyboard', 'Teclado'],
  'search.type_hint': ['Digite para buscar em todo o catálogo', 'Type to search the whole catalog', 'Escribe para buscar en todo el catálogo'],
  'search.filter_count': ['{0} de {1}', '{0} of {1}', '{0} de {1}'],
  'detail.continue_from': ['Continuar de {0}', 'Continue from {0}', 'Continuar desde {0}'],
  'detail.from_start': ['Do início', 'From the start', 'Desde el inicio'],
  'resume.title': ['Retomar reprodução', 'Resume playback', 'Reanudar reproducción'],
  'resume.continue': ['Continuar de {0}', 'Continue from {0}', 'Continuar desde {0}'],
  'resume.start': ['Do início', 'From the start', 'Desde el inicio'],
  'resume.reopen_live': ['Reabrir o último canal: {0}?', 'Reopen the last channel: {0}?', '¿Reabrir el último canal: {0}?'],
  'resume.open': ['Abrir', 'Open', 'Abrir'],
  'player.reconnecting': ['Reconectando… ({0}/{1})', 'Reconnecting… ({0}/{1})', 'Reconectando… ({0}/{1})'],
  'player.next_ep': ['Próximo episódio: {0}. Reproduzir agora?', 'Next episode: {0}. Play now?', 'Siguiente episodio: {0}. ¿Reproducir ahora?'],
  'player.play': ['Reproduzir', 'Play', 'Reproducir'],
  'player.pause': ['Pausar', 'Pause', 'Pausar'],
  'player.rew': ['−10 s', '−10 s', '−10 s'],
  'player.fwd': ['+10 s', '+10 s', '+10 s'],
  'player.options': ['Faixas', 'Tracks', 'Pistas'],
  'player.back': ['← Voltar', '← Back', '← Volver'],
  'err.dns': ['Não foi possível acessar o servidor (DNS). Tente outro DNS em Configurações.', 'Could not reach the server (DNS). Try another DNS in Settings.', 'No se pudo acceder al servidor (DNS). Prueba otro DNS en Ajustes.'],
  'err.dns_tv': ['Não foi possível acessar o servidor (DNS). Configure o DNS manual da TV (Rede > Configurações de IP > DNS 8.8.8.8) ou defina um servidor alternativo na fonte.', 'Could not reach the server (DNS). Set a manual DNS on the TV (Network > IP settings > DNS 8.8.8.8) or set an alternative server on the source.', 'No se pudo acceder al servidor (DNS). Configura el DNS manual de la TV (Red > Ajustes de IP > DNS 8.8.8.8) o define un servidor alternativo en la fuente.'],
  'err.unsupported': ['Não foi possível abrir este vídeo: formato não suportado ou servidor inacessível. Se acontece em tudo, tente outro DNS em Configurações.', 'Could not open this video: unsupported format or unreachable server. If it happens everywhere, try another DNS in Settings.', 'No se pudo abrir este vídeo: formato no compatible o servidor inaccesible. Si ocurre en todo, prueba otro DNS en Ajustes.'],
  'err.network': ['Falha de rede durante a reprodução. Verifique a conexão com a internet.', 'Network failure during playback. Check your internet connection.', 'Fallo de red durante la reproducción. Comprueba tu conexión a internet.'],
  'err.decode': ['Este vídeo está corrompido ou usa um formato que este aparelho não decodifica.', 'This video is corrupted or uses a format this device cannot decode.', 'Este vídeo está dañado o usa un formato que este equipo no decodifica.'],
  'err.aborted': ['Reprodução interrompida.', 'Playback interrupted.', 'Reproducción interrumpida.'],
  'err.unknown': ['Não foi possível reproduzir.', 'Could not play this stream.', 'No se pudo reproducir.'],
  'set.network': ['Rede e DNS', 'Network and DNS', 'Red y DNS'],
  'set.dns': ['DNS', 'DNS', 'DNS'],
  'set.dns_system': ['Sistema (padrão)', 'System (default)', 'Sistema (predeterminado)'],
  'set.dns_google': ['Google (DoH)', 'Google (DoH)', 'Google (DoH)'],
  'set.dns_cloudflare': ['Cloudflare (DoH)', 'Cloudflare (DoH)', 'Cloudflare (DoH)'],
  'set.dns_custom': ['Personalizado', 'Custom', 'Personalizado'],
  'set.dns_custom_value': ['DNS personalizado (IPv4 do resolvedor ou URL DoH)', 'Custom DNS (resolver IPv4 or DoH URL)', 'DNS personalizado (IPv4 del resolvedor o URL DoH)'],
  'set.dns_custom_bad': ['Informe um IPv4 (ex.: 8.8.8.8) ou uma URL https de DoH.', 'Enter an IPv4 (e.g. 8.8.8.8) or an https DoH URL.', 'Introduce una IPv4 (p. ej. 8.8.8.8) o una URL https de DoH.'],
  'set.dns_dev_help': ['O DNS escolhido vale para listas, EPG e vídeos que passam pelo proxy de desenvolvimento.', 'The chosen DNS applies to playlists, EPG and videos that go through the development proxy.', 'El DNS elegido se aplica a listas, EPG y vídeos que pasan por el proxy de desarrollo.'],
  'set.dns_tv_help1': ['Em TVs Samsung o app não troca o DNS do vídeo. Configure na TV:', 'On Samsung TVs the app cannot change the video DNS. Set it on the TV:', 'En TV Samsung la app no cambia el DNS del vídeo. Configúralo en la TV:'],
  'set.dns_tv_help2': ['Configurações > Geral > Rede > Status da rede > Configurações de IP > DNS manual: 8.8.8.8', 'Settings > General > Network > Network status > IP settings > DNS manual: 8.8.8.8', 'Ajustes > General > Red > Estado de la red > Ajustes de IP > DNS manual: 8.8.8.8'],
  'set.dns_tv_help3': ['Ou use "Servidor alternativo" na fonte (Fontes > OK na fonte).', 'Or use "Alternative server" on the source (Sources > OK on the source).', 'O usa "Servidor alternativo" en la fuente (Fuentes > OK en la fuente).'],
  'set.light_hint2': ['Sem transições, sombras, logos nas listas nem prévia. Liga sozinho em TVs antigas.', 'No transitions, shadows, list logos or preview. Turns on automatically on old TVs.', 'Sin transiciones, sombras, logos en listas ni vista previa. Se activa solo en TV antiguas.'],
  'set.source_menu': ['Opções da fonte', 'Source options', 'Opciones de la fuente'],
  'set.refresh_now': ['Atualizar agora', 'Refresh now', 'Actualizar ahora'],
  'set.alt_edit': ['Servidor alternativo…', 'Alternative server…', 'Servidor alternativo…'],
  'set.alt_value': ['Alternativo: {0}', 'Alternative: {0}', 'Alternativo: {0}'],
  'set.alt_saved': ['Servidor alternativo salvo. Atualize a fonte para aplicar à lista.', 'Alternative server saved. Refresh the source to apply it to the list.', 'Servidor alternativo guardado. Actualiza la fuente para aplicarlo a la lista.'],
  'set.alt_bad': ['Use host, host:porta ou uma URL http(s).', 'Use host, host:port or an http(s) URL.', 'Usa host, host:puerto o una URL http(s).'],
  'form.alt': ['Servidor alternativo (opcional: host[:porta] ou URL)', 'Alternative server (optional: host[:port] or URL)', 'Servidor alternativo (opcional: host[:puerto] o URL)'],
  'set.reopen_live': ['Oferecer reabrir o último canal ao iniciar', 'Offer to reopen the last channel at startup', 'Ofrecer reabrir el último canal al iniciar'],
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
