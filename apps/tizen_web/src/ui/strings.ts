/** Textos da interface (pt-BR, en, es). Avisos e assistente vêm do núcleo Rust (`engine.t`). */

import { diagnosticKey } from '../core/errors';

export type Lang = 'pt-BR' | 'en' | 'es';

type Row = [pt: string, en: string, es: string];

const S: Record<string, Row> = {
  'anonymous.mode': ['Modo anônimo', 'Anonymous mode', 'Modo anónimo'],
  'set.smart_hub_preview': ['Smart Hub Preview (experimental)', 'Smart Hub Preview (experimental)', 'Smart Hub Preview (experimental)'],
  'set.smart_hub_preview_hint': ['Exibe "Continuar assistindo" no ícone do app na TV Samsung (2016–2021). Requer build empacotado com certificado de parceiro Samsung.', 'Shows "Continue watching" on the Samsung TV app tile (2016–2021). Requires a build signed with a Samsung partner certificate.', 'Muestra "Seguir viendo" en el mosaico de la TV Samsung (2016–2021). Requiere compilación firmada con certificado de socio de Samsung.'],
  'anonymous.badge': ['Anônimo', 'Anonymous', 'Anónimo'],
  'anonymous.description': ['O histórico não será salvo nesta sessão. Favoritos e configurações alterados continuam sendo salvos.', 'History will not be saved this session. Changes to favorites and settings are still saved.', 'El historial no se guardará en esta sesión. Los cambios en favoritos y ajustes se seguirán guardando.'],
  'history.confirm_remove': ['Remover do histórico?', 'Remove from history?', '¿Quitar del historial?'],
  'history.options': ['Opções', 'Options', 'Opciones'],
  'history.remove': ['Remover do histórico', 'Remove from history', 'Quitar del historial'],
  'anonymous.not_saved': ['Modo anônimo: não salvo', 'Anonymous mode: not saved', 'Modo anónimo: no guardado'],
  'history.removed_undo': ['Removido · Azul: Desfazer', 'Removed · Blue: Undo', 'Eliminado · Azul: Deshacer'],
  'history.clear': ['Limpar histórico', 'Clear history', 'Borrar historial'],
  'history.clear_confirm': ['Limpar o histórico deste perfil?', 'Clear this profile’s history?', '¿Borrar el historial de este perfil?'],
  'relay.title': ['Aparelhos pareados', 'Paired devices', 'Dispositivos vinculados'],
  'relay.pair': ['Parear celular', 'Pair phone', 'Vincular teléfono'],
  'relay.scan': ['Leia o QR com o celular', 'Scan the QR code with your phone', 'Escanea el QR con el teléfono'],
  'relay.device': ['Celular pareado', 'Paired phone', 'Teléfono vinculado'],
  'relay.revoke': ['Revogar pareamento?', 'Revoke pairing?', '¿Revocar vínculo?'],
  'relay.source': ['Fonte enviada pelo celular', 'Source sent from phone', 'Fuente enviada desde el teléfono'],
  'boot.catalog': ['Catálogo', 'Catalog', 'Catálogo'],
  'boot.ratings': ['Notas', 'Ratings', 'Calificaciones'],
  'boot.epg': ['Programação', 'Programme guide', 'Programación'],
  'boot.movies': ['Filmes', 'Movies', 'Películas'],
  'boot.series': ['Séries', 'Series', 'Series'],
  'boot.live': ['Canais', 'Channels', 'Canales'],
  'boot.kind_progress': ['Carregando {0}… {1}%', 'Loading {0}… {1}%', 'Cargando {0}… {1}%'],
  'search.loading_catalog': ['O catálogo ainda está carregando; a busca pode estar incompleta.', 'The catalog is still loading; search results may be incomplete.', 'El catálogo aún se está cargando; la búsqueda puede estar incompleta.'],
  'boot.reading_bytes': ['Lendo catálogo… {0}%', 'Reading catalog… {0}%', 'Leyendo catálogo… {0}%'],
  'boot.reading_mb': ['Lendo catálogo… {0} MB', 'Reading catalog… {0} MB', 'Leyendo catálogo… {0} MB'],
  'voice.notice': ['O reconhecimento de voz é feito pelo sistema do aparelho e pelo fabricante, não pelo Tarsio. O Tarsio não grava áudio: recebe apenas o texto ou o comando reconhecido.', 'Voice recognition is performed by the device system and its manufacturer, not by Tarsio. Tarsio does not record audio: it only receives the recognized text or command.', 'El reconocimiento de voz lo realizan el sistema del dispositivo y el fabricante, no Tarsio. Tarsio no graba audio: solo recibe el texto o el comando reconocido.'],
  'cast.button': ['Transmitir', 'Cast', 'Transmitir'],
  'cast.stop': ['Parar transmissão', 'Stop casting', 'Detener transmisión'],
  'cast.to': ['Transmitindo para {0}', 'Casting to {0}', 'Transmitiendo a {0}'],
  'cast.access': ['Transmissão encerrada: o acesso a este conteúdo mudou.', 'Casting stopped: access to this content changed.', 'Transmisión detenida: cambió el acceso a este contenido.'],
  'cast.denied': ['Este conteúdo não pode ser transmitido neste perfil.', 'This content cannot be cast on this profile.', 'Este contenido no se puede transmitir en este perfil.'],
  'cast.error': ['Não foi possível transmitir. Tente de novo.', 'Could not cast. Please try again.', 'No se pudo transmitir. Inténtalo de nuevo.'],
  'cast.unavailable': ['Transmissão indisponível neste aparelho.', 'Casting is not available on this device.', 'La transmisión no está disponible en este dispositivo.'],
  'cast.notice': ['Ao transmitir para o Chromecast, o endereço do vídeo (incluindo eventuais credenciais embutidas no link) é enviado ao aparelho receptor e pode ficar visível a outros emissores Cast na mesma rede local.', 'When casting to Chromecast, the video address (including any credentials embedded in the link) is sent to the receiver device and may be visible to other Cast senders on the same local network.', 'Al transmitir a Chromecast, la dirección del video (incluidas posibles credenciales en el enlace) se envía al dispositivo receptor y puede quedar visible para otros emisores Cast en la misma red local.'],
  'voice.speak': ['Falar', 'Speak', 'Hablar'],
  'voice.denied': ['Sem permissão do microfone para a busca por voz.', 'Microphone permission was not granted for voice search.', 'No se concedió permiso de micrófono para la búsqueda por voz.'],
  'voice.unavailable': ['Busca por voz indisponível neste aparelho.', 'Voice search is not available on this device.', 'La búsqueda por voz no está disponible en este dispositivo.'],
  'voice.error': ['Não foi possível entender a fala. Tente de novo.', 'Could not recognize the speech. Please try again.', 'No se pudo reconocer la voz. Inténtalo de nuevo.'],
  'voice.about': ['Voz: o reconhecimento é do sistema do aparelho/fabricante; o Tarsio não grava áudio e só recebe o texto ou comando reconhecido.', 'Voice: recognition is done by the device system/manufacturer; Tarsio does not record audio and only receives the recognized text or command.', 'Voz: el reconocimiento lo hace el sistema del dispositivo o el fabricante; Tarsio no graba audio y solo recibe el texto o comando reconocido.'],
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
  'boot.core_stage': ['Carregando o núcleo…', 'Loading the core…', 'Cargando el núcleo…'],
  'boot.catalog_stage': ['Lendo seu catálogo…', 'Reading your catalog…', 'Leyendo tu catálogo…'],
  'boot.search_stage': ['Montando a busca…', 'Building search…', 'Preparando la búsqueda…'],
  'boot.timeout_error': ['A etapa “{0}” demorou demais. Feche e abra o aplicativo novamente.', 'The “{0}” step took too long. Close and reopen the app.', 'La etapa “{0}” tardó demasiado. Cierra y vuelve a abrir la aplicación.'],
  'boot.stalled': ['A etapa “{0}” está demorando. Você pode continuar enquanto ela termina.', 'The “{0}” step is taking longer than expected. You can continue while it finishes.', 'La etapa “{0}” está tardando. Puedes continuar mientras termina.'],
  'boot.continue_anyway': ['Continuar mesmo assim', 'Continue anyway', 'Continuar de todos modos'],
  'loading.movies': ['Montando filmes…', 'Preparing movies…', 'Preparando películas…'],
  'loading.series': ['Montando séries…', 'Preparing series…', 'Preparando series…'],
  'loading.route': ['Montando {0}…', 'Preparing {0}…', 'Preparando {0}…'],
  'loading.detail': ['Carregando informações…', 'Loading information…', 'Cargando información…'],
  'loading.import': ['Importando configuração…', 'Importing configuration…', 'Importando configuración…'],
  'loading.export': ['Exportando configuração…', 'Exporting configuration…', 'Exportando configuración…'],
  'loading.add_source': ['Adicionando fonte…', 'Adding source…', 'Añadiendo fuente…'],
  'loading.read_file': ['Lendo arquivo da lista…', 'Reading playlist file…', 'Leyendo archivo de lista…'],
  'loading.source': ['Atualizando {0}…', 'Updating {0}…', 'Actualizando {0}…'],
  'loading.source_queued': ['Aguardando atualização de {0}…', 'Waiting to update {0}…', 'Esperando para actualizar {0}…'],
  'common.none': ['Nada por aqui', 'Nothing here', 'Nada aquí'],
  'common.items': ['itens', 'items', 'elementos'],
  'user.corrupt': ['Dados de usuário não puderam ser carregados. O original foi preservado; alterações não serão salvas.', 'User data could not be loaded. The original was preserved; changes will not be saved.', 'No se pudieron cargar los datos. Se conservó el original; los cambios no se guardarán.'],
  'categories.organize': ['Organizar categorias', 'Organize categories', 'Organizar categorías'],
  'categories.show_hidden': ['Mostrar ocultas', 'Show hidden', 'Mostrar ocultas'],
  'categories.hide_hidden': ['Esconder ocultas', 'Hide hidden', 'Esconder ocultas'],
  'categories.hide': ['Ocultar selecionadas', 'Hide selected', 'Ocultar seleccionadas'],
  'categories.show': ['Reexibir selecionadas', 'Show selected', 'Mostrar seleccionadas'],
  'categories.up': ['Mover para cima', 'Move up', 'Subir'],
  'categories.down': ['Mover para baixo', 'Move down', 'Bajar'],
  'categories.top': ['Fixar no topo', 'Move to top', 'Fijar arriba'],
  'source.enable': ['Ligar lista', 'Enable list', 'Activar lista'],
  'source.health.working': ['Funcionando', 'Working', 'Funcionando'],
  'source.health.error': ['Com erro', 'Error', 'Con error'],
  'source.health.stale': ['Desatualizada', 'Out of date', 'Desactualizada'],
  'source.health.disabled': ['Desligada', 'Off', 'Desactivada'],
  'source.off_notice': ['Lista desligada: ligue-a para atualizar.', 'List is off: turn it on to update.', 'Lista desactivada: actívala para actualizar.'],
  'source.fallback': ['Esta fonte falhou. Tentar a próxima ({0})?', 'This source failed. Try the next one ({0})?', 'Esta fuente falló. ¿Probar la siguiente ({0})?'],
  'source.disable': ['Desligar lista', 'Disable list', 'Desactivar lista'],
  'source.only': ['Usar só esta lista', 'Use only this list', 'Usar solo esta lista'],
  'source.enable_all': ['Ligar todas as listas', 'Enable all lists', 'Activar todas las listas'],
  'detail.versions': ['Escolher versão', 'Choose version', 'Elegir versión'],
  'home.source_news': ['Novidades da lista', 'New from your lists', 'Novedades de la lista'],
  'home.continue': ['Continuar assistindo', 'Continue watching', 'Continuar viendo'],
  'home.favorites': ['Favoritos', 'Favorites', 'Favoritos'],
  'home.sources': ['Suas fontes', 'Your sources', 'Tus fuentes'],
  'home.counts': ['{live} canais · {vod} filmes · {series} séries', '{live} channels · {vod} movies · {series} series', '{live} canales · {vod} películas · {series} series'],
  'home.hint': ['OK abre · Vermelho favorita (ou remove de Continuar) · Menu remove canal recente · Azul desfaz', 'OK opens · Red toggles favorite (or removes from Continue) · Menu removes recent channel · Blue undoes', 'OK abre · Rojo cambia favoritos (o elimina de Continuar) · Menú quita canal reciente · Azul deshace'],
  'empty.cta': ['Adicionar fonte', 'Add source', 'Añadir fuente'],
  'live.now': ['Agora', 'Now', 'Ahora'],
  'live.next': ['A seguir', 'Next', 'A continuación'],
  'live.noepg': ['Sem informações de programação', 'No programme information', 'Sin información de programación'],
  'live.press_ok': ['OK para assistir em tela cheia', 'Press OK to watch full screen', 'OK para ver a pantalla completa'],
  'live.no_epg': ['Sem informações de programação', 'No programme information', 'Sin información de programación'],
  'live.select_channel': ['Selecione um canal', 'Select a channel', 'Selecciona un canal'],
  'live.preview_loading': ['Carregando canal…', 'Loading channel…', 'Cargando canal…'],
  'live.preview_unavailable': ['Canal indisponível no momento. Tente em tela cheia.', 'Channel unavailable right now. Try full screen.', 'Canal no disponible en este momento. Prueba a pantalla completa.'],
  'live.favorite': ['Favoritar', 'Favorite', 'Favorito'],
  'live.favorites_cat': ['★ Favoritos', '★ Favorites', '★ Favoritos'],
  'live.locked': ['Categoria bloqueada. Digite o PIN.', 'Locked category. Enter the PIN.', 'Categoría bloqueada. Introduce el PIN.'],
  'player.next_button': ['Próximo episódio', 'Next episode', 'Próximo episodio'],
  'player.channel_up': ['Canal +', 'Channel +', 'Canal +'],
  'player.channel_down': ['Canal −', 'Channel −', 'Canal −'],
  'player.last': ['Último canal', 'Last channel', 'Último canal'],
  'player.tracks': ['Faixas e opções', 'Tracks and options', 'Pistas y opciones'],
  'player.audio': ['Áudio', 'Audio', 'Audio'],
  'player.subtitles': ['Legendas', 'Subtitles', 'Subtítulos'],
  'subtitle.style': ['Estilo da legenda', 'Subtitle style', 'Estilo de subtítulos'],
  'subtitle.tv_limit': ['Na TV, valores negativos são aplicados como zero', 'On TV, negative values are applied as zero', 'En TV, los valores negativos se aplican como cero'],
  'sleep.stopped': ['Temporizador encerrado', 'Sleep timer finished', 'Temporizador finalizado'],
  'subtitle.delay': ['Atraso da legenda', 'Subtitle delay', 'Retraso de subtítulos'],
  'subtitle.default_delay': ['Atraso padrão', 'Default delay', 'Retraso predeterminado'],
  'subtitle.size_s': ['P', 'S', 'P'],
  'subtitle.size_m': ['M', 'M', 'M'],
  'subtitle.size_l': ['G', 'L', 'G'],
  'subtitle.size_xl': ['GG', 'XL', 'XG'],
  'series.skip_hint': ['Pular abertura (verde)', 'Skip intro (green)', 'Saltar introducción (verde)'],
  'subtitle.size': ['Tamanho', 'Size', 'Tamaño'],
  'subtitle.color': ['Cor', 'Color', 'Color'],
  'subtitle.background': ['Fundo', 'Background', 'Fondo'],
  'subtitle.position': ['Posição', 'Position', 'Posición'],
  'subtitle.white': ['Branco', 'White', 'Blanco'],
  'subtitle.yellow': ['Amarelo', 'Yellow', 'Amarillo'],
  'subtitle.cyan': ['Ciano', 'Cyan', 'Cian'],
  'subtitle.none': ['Nenhum', 'None', 'Ninguno'],
  'subtitle.shadow': ['Sombra', 'Shadow', 'Sombra'],
  'subtitle.box': ['Caixa', 'Box', 'Caja'],
  'subtitle.high': ['Mais alta', 'Higher', 'Más alta'],
  'subtitle.normal': ['Normal', 'Normal', 'Normal'],
  'player.subtitles_off': ['Sem legenda', 'No subtitles', 'Sin subtítulos'],
  'player.aspect_auto': ['Automático', 'Automatic', 'Automático'],
  'player.aspect_zoom': ['Zoom', 'Zoom', 'Zoom'],
  'player.aspect_fill': ['Esticar', 'Stretch', 'Estirar'],
  'player.aspect': ['Proporção', 'Aspect ratio', 'Proporción'],
  'player.catchup': ['Reassistir (catch-up)', 'Watch again (catch-up)', 'Ver de nuevo (catch-up)'],
  'player.catchup_none': ['Este canal não oferece catch-up.', 'This channel has no catch-up.', 'Este canal no ofrece catch-up.'],
  'player.catchup_fail': ['Não foi possível abrir o catch-up: {0}', 'Could not open catch-up: {0}', 'No se pudo abrir el catch-up: {0}'],
  'player.error': ['Não foi possível reproduzir.', 'Could not play this stream.', 'No se pudo reproducir.'],
  'player.buffering': ['Carregando…', 'Buffering…', 'Cargando…'],
  'player.last_episode': ['Último episódio', 'Last episode', 'Último episodio'],
  'player.first_episode': ['Primeiro episódio', 'First episode', 'Primer episodio'],
  'player.episodes_unavailable': ['Lista de episódios indisponível', 'Episode list unavailable', 'Lista de episodios no disponible'],
  'player.connecting': ['Conectando…', 'Connecting…', 'Conectando…'],
  'player.resume_from': ['Retomando de {0}', 'Resuming from {0}', 'Reanudando desde {0}'],
  'player.tracks_none': ['Este conteúdo não tem faixas alternativas', 'This content has no alternative tracks', 'Este contenido no tiene pistas alternativas'],
  'guide.title': ['Guia de programação', 'Programme guide', 'Guía de programación'],
  'guide.no_epg': ['Sem EPG carregado. Configure a URL do EPG em Configurações.', 'No EPG loaded. Set the EPG URL in Settings.', 'Sin EPG cargada. Configura la URL en Ajustes.'],
  'guide.no_programme': ['(sem programação)', '(no programme)', '(sin programación)'],
  'detail.watch': ['Assistir', 'Watch', 'Ver'],
  'detail.more': ['Detalhes', 'Details', 'Detalles'],
  'detail.resume': ['Retomar de {0}', 'Resume from {0}', 'Reanudar desde {0}'],
  'detail.favorite': ['Favoritar', 'Favorite', 'Favorito'],
  'detail.unfavorite': ['Remover dos favoritos', 'Remove from favorites', 'Quitar de favoritos'],
  'detail.trailer': ['Ver trailer', 'Watch trailer', 'Ver tráiler'],
  'detail.trailer_no_youtube': ['App do YouTube não encontrado nesta TV.', 'YouTube app not found on this TV.', 'No se encontró la app de YouTube en esta TV.'],
  'detail.trailer_unavailable': ['Trailer indisponível.', 'Trailer unavailable.', 'Tráiler no disponible.'],
  'detail.director': ['Direção', 'Director', 'Dirección'],
  'actor.no_id': ['Este ator não tem identificação TMDb disponível.', 'This actor has no TMDb identifier available.', 'Este actor no tiene identificador de TMDb disponible.'],
  'actor.no_key': ['Configure uma chave TMDb para consultar o elenco.', 'Set a TMDb key to look up cast credits.', 'Configura una clave de TMDb para consultar el reparto.'],
  'actor.network': ['Não foi possível consultar os créditos. Confira a rede e a chave TMDb.', 'Could not load credits. Check the network and TMDb key.', 'No se pudieron consultar los créditos. Revisa la red y la clave de TMDb.'],
  'actor.loading': ['Consultando créditos…', 'Loading credits…', 'Consultando créditos…'],
  'actor.empty': ['Nenhum título deste ator encontrado no catálogo disponível.', 'No titles for this actor were found in the available catalog.', 'No se encontraron títulos de este actor en el catálogo disponible.'],
  'detail.cast': ['Elenco', 'Cast', 'Reparto'],
  'detail.read_more': ['Ver sinopse completa', 'Read full synopsis', 'Ver sinopsis completa'],
  'detail.read_less': ['Recolher sinopse', 'Collapse synopsis', 'Contraer sinopsis'],
  'detail.tmdb_rating': ['TMDb {0}', 'TMDb {0}', 'TMDb {0}'],
  'detail.loading_meta': ['Carregando detalhes…', 'Loading details…', 'Cargando detalles…'],
  'detail.seasons': ['Temporadas', 'Seasons', 'Temporadas'],
  'detail.season': ['Temporada {0}', 'Season {0}', 'Temporada {0}'],
  'detail.episode': ['Episódio {0}', 'Episode {0}', 'Episodio {0}'],
  'detail.loading_eps': ['Carregando episódios…', 'Loading episodes…', 'Cargando episodios…'],
  'search.placeholder': ['Digite para buscar', 'Type to search', 'Escribe para buscar'],
  'search.searching': ['Buscando…', 'Searching…', 'Buscando…'],
  'loading.imdb': ['Atualizando notas IMDb… {0}%', 'Updating IMDb ratings… {0}%', 'Actualizando notas IMDb… {0}%'],
  'search.space': ['espaço', 'space', 'espacio'],
  'search.clear': ['limpar', 'clear', 'borrar'],
  'search.results': ['{0} resultados', '{0} results', '{0} resultados'],
  'search.empty': ['Nenhum resultado', 'No results', 'Sin resultados'],
  'set.sources': ['Fontes', 'Sources', 'Fuentes'],
  'set.epg': ['Guia (EPG)', 'Guide (EPG)', 'Guía (EPG)'],
  'key.up': ["Cima", "Up", "Arriba"],
  'key.down': ["Baixo", "Down", "Abajo"],
  'key.left': ["Esquerda", "Left", "Izquierda"],
  'key.right': ["Direita", "Right", "Derecha"],
  'key.ok': ["Confirmar", "Confirm", "Confirmar"],
  'key.back': ["Voltar", "Back", "Volver"],
  'key.play_pause': ["Reproduzir / pausar", "Play / pause", "Reproducir / pausar"],
  'key.play': ["Reproduzir", "Play", "Reproducir"],
  'key.pause': ["Pausar", "Pause", "Pausar"],
  'key.stop': ["Parar", "Stop", "Detener"],
  'key.ff': ["Avançar", "Fast forward", "Avanzar"],
  'key.rw': ["Retroceder", "Rewind", "Retroceder"],
  'key.ch_up': ["Canal +", "Channel +", "Canal +"],
  'key.ch_down': ["Canal −", "Channel −", "Canal −"],
  'key.red': ["Vermelho", "Red", "Rojo"],
  'key.green': ["Verde", "Green", "Verde"],
  'key.yellow': ["Amarelo", "Yellow", "Amarillo"],
  'key.blue': ["Azul", "Blue", "Azul"],
  'key.info': ["Informações", "Information", "Información"],
  'key.guide': ["Guia", "Guide", "Guía"],
  'key.menu': ["Menu", "Menu", "Menú"],
  'key.0': ["0", "0", "0"],
  'key.1': ["1", "1", "1"],
  'key.2': ["2", "2", "2"],
  'key.3': ["3", "3", "3"],
  'key.4': ["4", "4", "4"],
  'key.5': ["5", "5", "5"],
  'key.6': ["6", "6", "6"],
  'key.7': ["7", "7", "7"],
  'key.8': ["8", "8", "8"],
  'key.9': ["9", "9", "9"],
  'set.shortcuts_conflict': ['Tecla já usada; escolha outra. Voltar cancela.', 'Key already in use; choose another. Back cancels.', 'Tecla ya asignada; elige otra. Volver cancela.'],
  'set.profile_tizen': ['Samsung Tizen', 'Samsung Tizen', 'Samsung Tizen'],
  'set.profile_webos': ['LG webOS', 'LG webOS', 'LG webOS'],
  'set.profile_android': ['Android TV', 'Android TV', 'Android TV'],
  'set.profile_pc': ['Teclado do PC', 'PC keyboard', 'Teclado de PC'],
  'set.shortcuts': ['Atalhos', 'Shortcuts', 'Atajos'],
  'set.shortcuts_reset': ['Restaurar padrão', 'Restore defaults', 'Restaurar valores'],
  'set.shortcuts_pick': ['Pressione a próxima tecla. Voltar cancela.', 'Press the next key. Back cancels.', 'Pulsa la siguiente tecla. Volver cancela.'],
  'set.player': ['Player', 'Player', 'Reproductor'],
  'set.parental': ['Controle parental', 'Parental control', 'Control parental'],
  'profile.title': ['Perfis', 'Profiles', 'Perfiles'],
  'profile.select': ['Trocar perfil', 'Switch profile', 'Cambiar perfil'],
  'profile.add': ['Criar perfil', 'Create profile', 'Crear perfil'],
  'profile.rename': ['Renomear perfil', 'Rename profile', 'Renombrar perfil'],
  'avatar.change': ['Alterar avatar', 'Change avatar', 'Cambiar avatar'],
  'avatar.choose': ['Escolha um avatar', 'Choose an avatar', 'Elige un avatar'],
  'avatar.gallery': ['Galeria', 'Gallery', 'Galería'],
  'avatar.photo': ['Foto de ator ou capa', 'Actor photo or poster', 'Foto de actor o cartel'],
  'avatar.no_key': ['Foto de ator ou capa (configure a chave TMDb)', 'Actor photo or poster (configure a TMDb key)', 'Foto de actor o cartel (configura la clave TMDb)'],
  'avatar.search': ['Buscar ator ou título', 'Search for an actor or title', 'Buscar actor o título'],
  'avatar.query': ['Busca', 'Search', 'Buscar'],
  'avatar.search_button': ['Buscar', 'Search', 'Buscar'],
  'avatar.empty': ['Nenhuma imagem encontrada', 'No images found', 'No se encontraron imágenes'],
  'avatar.pick_image': ['Escolha uma imagem', 'Choose an image', 'Elige una imagen'],
  'avatar.error': ['Não foi possível buscar imagens', 'Could not search for images', 'No se pudieron buscar imágenes'],
  'avatar.pin': ['Entre no perfil para alterar o avatar', 'Enter the profile to change its avatar', 'Entra en el perfil para cambiar su avatar'],
  'profile.remove': ['Apagar perfil', 'Delete profile', 'Eliminar perfil'],
  'profile.name': ['Nome', 'Name', 'Nombre'],
  'profile.ask': ['Perguntar ao abrir', 'Ask on startup', 'Preguntar al iniciar'],
  'profile.error': ['Não foi possível alterar o perfil', 'Could not change profile', 'No se pudo cambiar el perfil'],
  'profile.child_on': ['Ativar modo infantil', 'Enable kids mode', 'Activar modo infantil'],
  'profile.child_off': ['Desativar modo infantil', 'Disable kids mode', 'Desactivar modo infantil'],
  'profile.child_categories': ['Categorias permitidas', 'Allowed categories', 'Categorías permitidas'],
  'profile.child_pin_required': ['PIN parental necessário', 'Parental PIN required', 'Se requiere PIN parental'],
  'profile.pin_set': ['Definir PIN do perfil', 'Set profile PIN', 'Definir PIN del perfil'],
  'profile.pin_change': ['Trocar PIN do perfil', 'Change profile PIN', 'Cambiar PIN del perfil'],
  'profile.pin_remove': ['Remover PIN do perfil', 'Remove profile PIN', 'Eliminar PIN del perfil'],
  'common.yes': ['Sim', 'Yes', 'Sí'],
  'common.no': ['Não', 'No', 'No'],
  'profile.pin_on_open': ['Pedir PIN ao abrir o app?', 'Require PIN when opening the app?', '¿Pedir PIN al abrir la aplicación?'],
  'profile.child_warning': ['Sem PIN parental, qualquer pessoa poderá sair deste perfil.', 'Without a parental PIN, anyone can leave this profile.', 'Sin PIN parental, cualquiera podrá salir de este perfil.'],
  'profile.continue': ['Continuar', 'Continue', 'Continuar'],
  'profile.set_parental_first': ['Defina um PIN parental antes de criar um PIN de perfil.', 'Set a parental PIN before creating a profile PIN.', 'Defina un PIN parental antes de crear un PIN de perfil.'],
  'profile.set_parental': ['Definir PIN parental', 'Set parental PIN', 'Definir PIN parental'],
  'profile.pin_wait': ['Muitas tentativas. Aguarde antes de tentar novamente.', 'Too many attempts. Wait before trying again.', 'Demasiados intentos. Espere antes de volver a intentar.'],
  'set.language': ['Idioma', 'Language', 'Idioma'],
  'set.light': ['Modo leve', 'Light mode', 'Modo ligero'],
  'set.light_hint': ['Menos imagens simultâneas, sem prévia de vídeo e sem animações', 'Fewer simultaneous images, no video preview or animations', 'Menos imágenes simultáneas, sin vista previa ni animaciones'],
  'set.backup': ['Exportar / importar', 'Export / import', 'Exportar / importar'],
  'set.about': ['Sobre', 'About', 'Acerca de'],
  'set.copyright': ['Copyright (C) 2026 gustavohpinheiro · GPL-3.0-or-later', 'Copyright (C) 2026 gustavohpinheiro · GPL-3.0-or-later', 'Copyright (C) 2026 gustavohpinheiro · GPL-3.0-or-later'],
  'set.add_m3u_url': ['Adicionar lista M3U (URL)', 'Add M3U playlist (URL)', 'Añadir lista M3U (URL)'],
  'set.add_m3u_file': ['Arquivo M3U local (dev)', 'Local M3U file (dev)', 'Archivo M3U local (dev)'],
  'set.add_xtream': ['Adicionar Xtream', 'Add Xtream', 'Añadir Xtream'],
  'set.no_sources': ['Nenhuma fonte cadastrada.', 'No sources yet.', 'Aún no hay fuentes.'],
  'set.source_actions': ['{0}: OK abre as opções · Amarelo remove', '{0}: OK opens options · Yellow removes', '{0}: OK abre las opciones · Amarillo elimina'],
  'set.epg_url': ['URL do EPG (XMLTV, .xml ou .gz)', 'EPG URL (XMLTV, .xml or .gz)', 'URL de la EPG (XMLTV, .xml o .gz)'],
  'set.epg_load': ['Baixar EPG agora', 'Download EPG now', 'Descargar EPG ahora'],
  'set.epg_shift': ['Ajuste de horário do EPG (horas)', 'EPG time shift (hours)', 'Ajuste horario de la EPG (horas)'],
  'set.epg_status': ['EPG: {0} canais casados', 'EPG: {0} channels matched', 'EPG: {0} canales emparejados'],
  'buffer.fast': ['Troca rápida de canal', 'Fast channel switching', 'Cambio rápido de canal'],
  'buffer.balanced': ['Equilibrado', 'Balanced', 'Equilibrado'],
  'buffer.unstable': ['Rede instável', 'Unstable network', 'Red inestable'],
  'set.video_position': ['Posição do vídeo na prévia', 'Preview video position', 'Posición del vídeo en la vista previa'],
  'set.video_position_auto': ['Automático', 'Automatic', 'Automático'],
  'set.video_position_normal': ['Normal', 'Normal', 'Normal'],
  'set.video_position_compat': ['Compatível (TV 2020)', 'Compatible (2020 TV)', 'Compatible (TV 2020)'],
  'set.video_position_hint': ['Use se a prévia tocar só o som ou ficar deslocada.', 'Use if the preview plays only sound or is misplaced.', 'Úsalo si la vista previa solo reproduce sonido o está desplazada.'],
  'set.auto_next': ['Próximo episódio automático', 'Play next episode automatically', 'Reproducir siguiente episodio automáticamente'],
  'set.skip_intro_seconds': ['Pular abertura manual', 'Manual intro skip', 'Salto manual de introducción'],
  'set.skip_intro_off': ['Desligado', 'Off', 'Desactivado'],
  'series.skip_intro': ['Pular abertura', 'Skip intro', 'Saltar introducción'],
  'series.skip_intro_manual': ['Pular abertura (+{0} s)', 'Skip intro (+{0} s)', 'Saltar intro (+{0} s)'],
  'series.skipped_manual': ['Avançado +{0} s', 'Skipped +{0} s', 'Adelantado +{0} s'],
  'series.intro_menu': ['Abertura da série', 'Series intro', 'Introducción de la serie'],
  'series.mark_intro': ['Marcar fim da abertura', 'Mark end of intro', 'Marcar fin de introducción'],
  'series.clear_intro': ['Limpar marcação', 'Clear marker', 'Borrar marca'],
  'series.mark_credits': ['Marcar início dos créditos', 'Mark start of credits', 'Marcar inicio de créditos'],
  'series.credits_saved': ['Início dos créditos marcado', 'Credits start saved', 'Inicio de créditos guardado'],
  'series.next_countdown': ['Próximo episódio em {0} s', 'Next episode in {0} s', 'Siguiente episodio en {0} s'],
  'series.play_now': ['Assistir agora', 'Watch now', 'Ver ahora'],
  'sleep.menu': ['Temporizador', 'Sleep timer', 'Temporizador'],
  'sleep.warning': ['A reprodução vai parar em 1 minuto', 'Playback stops in 1 minute', 'La reproducción se detendrá en 1 minuto'],
  'sleep.extend': ['Estender 15 minutos', 'Extend 15 minutes', 'Extender 15 minutos'],
  'sleep.keep': ['Manter temporizador', 'Keep timer', 'Mantener temporizador'],
  'sleep.minutes': ['{0} minutos', '{0} minutes', '{0} minutos'],
  'sleep.end': ['Fim deste episódio ou filme', 'End of this episode or movie', 'Final de este episodio o película'],
  'sleep.off': ['Desligado', 'Off', 'Desactivado'],
  'set.invert_channels': ['Inverter Canal +/−', 'Invert Channel +/−', 'Invertir Canal +/−'],
  'set.close_guide': ['Fechar o guia ao escolher canal', 'Close guide when choosing a channel', 'Cerrar la guía al elegir canal'],
  'set.player_clock': ['Relógio no player', 'Clock in player', 'Reloj en el reproductor'],
  'set.player_clock_always': ['Sempre', 'Always', 'Siempre'],
  'set.player_clock_live': ['Só no ao vivo', 'Live only', 'Solo en vivo'],
  'set.player_clock_never': ['Nunca', 'Never', 'Nunca'],
  'set.buffer': ['Buffer inicial', 'Initial buffer', 'Búfer inicial'],
  'set.passthrough': ['Áudio passthrough', 'Audio passthrough', 'Audio passthrough'],
  'audio.norm': ['Normalização de volume', 'Volume normalization', 'Normalización de volumen'],
  'audio.norm_off': ['Desligada', 'Off', 'Desactivada'],
  'audio.norm_light': ['Leve', 'Light', 'Ligera'],
  'audio.norm_night': ['Noturna', 'Night mode', 'Nocturna'],
  'audio.norm_hint': ['Aproxima o som alto do baixo. Noturna deixa os diálogos claros sem explosões.', 'Evens out loud and quiet sound. Night mode keeps dialogue clear without loud blasts.', 'Acerca el sonido fuerte al bajo. Nocturna mantiene claros los diálogos sin estruendos.'],
  'audio.direct_hint': ['Com o áudio enviado direto ao receiver ou soundbar (AC-3/E-AC-3), os ajustes não se aplicam.', 'When audio is sent straight to a receiver or soundbar (AC-3/E-AC-3), these settings do not apply.', 'Si el audio se envía directo al receptor o soundbar (AC-3/E-AC-3), los ajustes no se aplican.'],
  'audio.eq': ['Equalizador', 'Equalizer', 'Ecualizador'],
  'audio.eq_flat': ['Plano', 'Flat', 'Plano'],
  'audio.eq_voice': ['Voz/Diálogo', 'Voice/Dialogue', 'Voz/Diálogo'],
  'audio.eq_bass': ['Graves', 'Bass', 'Graves'],
  'audio.eq_treble': ['Agudos', 'Treble', 'Agudos'],
  'audio.eq_cinema': ['Cinema', 'Cinema', 'Cine'],
  'audio.gain': ['Amplificação', 'Amplifier', 'Amplificación'],
  'audio.gain_hint': ['Aumenta o volume de 0 a +12 dB. Um limitador evita distorção.', 'Raises the volume from 0 to +12 dB. A limiter prevents distortion.', 'Sube el volumen de 0 a +12 dB. Un limitador evita la distorsión.'],
  'audio.tv_help1': ['Nesta TV Samsung o app não processa o áudio (normalização, equalizador e amplificação).', 'On this Samsung TV the app cannot process the audio (normalization, equalizer and amplifier).', 'En esta TV Samsung la app no procesa el audio (normalización, ecualizador y amplificación).'],
  'audio.tv_help2': ['Para igualar o volume entre canais e filmes, ligue o "Volume automático" no som da TV: Configurações > Som > Configurações especializadas (o nome varia conforme o modelo).', 'To even out the volume between channels and movies, turn on "Auto Volume" in the TV sound settings: Settings > Sound > Expert Settings (the name varies by model).', 'Para igualar el volumen entre canales y películas, activa el "Volumen automático" en el sonido de la TV: Ajustes > Sonido > Ajustes expertos (el nombre varía según el modelo).'],
  'audio.none_help': ['Neste aparelho o app não processa o áudio. Para igualar o volume, use os ajustes de som da TV ou do aparelho (por exemplo, "Volume automático").', 'On this device the app does not process the audio. To even out the volume, use the TV or device sound settings (for example, "Auto Volume").', 'En este dispositivo la app no procesa el audio. Para igualar el volumen, usa los ajustes de sonido de la TV o del dispositivo (por ejemplo, "Volumen automático").'],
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
  'form.refresh': ['Atualizar (1 = ao abrir, 6/12/24/48 h, 0 = manual)', 'Refresh (1 = on open, 6/12/24/48 h, 0 = manual)', 'Actualizar (1 = al abrir, 6/12/24/48 h, 0 = manual)'],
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
  'onb.instructions': ['1. Peça ao seu provedor uma lista M3U (endereço ou arquivo) ou dados Xtream. 2. Em Fontes, informe a lista ou endereço, usuário e senha. 3. Atualize a fonte e escolha o que assistir.', '1. Ask your provider for an M3U playlist (URL or file) or Xtream details. 2. In Sources, enter the playlist or server, username and password. 3. Refresh the source and choose what to watch.', '1. Pide a tu proveedor una lista M3U (URL o archivo) o datos Xtream. 2. En Fuentes, introduce la lista o servidor, usuario y contraseña. 3. Actualiza la fuente y elige qué ver.'],
  'onb.demo': ['Ver lista de demonstração', 'View demo playlist', 'Ver lista de demostración'],
  'onb.disclaimer': ['O Tarsio é apenas um reprodutor: não fornece canais, listas nem conteúdo.', 'Tarsio is only a player: it provides no channels, playlists or content.', 'Tarsio es solo un reproductor: no ofrece canales, listas ni contenido.'],
  'confirm.remove': ['Remover a fonte "{0}"?', 'Remove source "{0}"?', '¿Eliminar la fuente "{0}"?'],
  'confirm.clear': ['Apagar playlists e EPG guardados neste aparelho?', 'Delete playlists and EPG stored on this device?', '¿Borrar listas y EPG guardadas en este equipo?'],
  'toast.fav_on': ['Adicionado aos favoritos', 'Added to favorites', 'Añadido a favoritos'],
  'toast.fav_off': ['Removido dos favoritos', 'Removed from favorites', 'Quitado de favoritos'],
  'toast.secret': ['Fontes Xtream importadas precisam da senha.', 'Imported Xtream sources need the password.', 'Las fuentes Xtream importadas necesitan la contraseña.'],
  'confirm.exit': ['Sair do Tarsio?', 'Exit Tarsio?', '¿Salir de Tarsio?'],
  'player.hints': ['Setas navegam · OK seleciona · Voltar retorna', 'Arrows navigate · OK selects · Back returns', 'Flechas navegan · OK selecciona · Volver regresa'],
  'boot.loading': ['Iniciando…', 'Starting…', 'Iniciando…'],
  'recommend.like': ['Gostei', 'Like', 'Me gusta'],
  'recommend.dislike': ['Não gostei', 'Dislike', 'No me gusta'],
  'recommend.title': ['Recomendados para você', 'Recommended for you', 'Recomendados para ti'],
  'recommend.because': ['Porque você assistiu {0}', 'Because you watched {0}', 'Porque viste {0}'],
  'recommend.clear': ['Limpar curtidas e histórico (favoritos continuam)', 'Clear likes and history (favorites remain)', 'Borrar gustos e historial (conservar favoritos)'],
  'recommend.clear_confirm': ['Limpar curtidas e histórico de recomendações? Favoritos continuarão contando.', 'Clear likes and recommendation history? Favorites will still count.', '¿Borrar gustos e historial de recomendaciones? Los favoritos seguirán contando.'],
  'recommend.cleared': ['Preferências de recomendações apagadas', 'Recommendation preferences cleared', 'Preferencias de recomendaciones borradas'],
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
  'imdb.running_full_head': ['Baixando e casando…', 'Downloading and matching…', 'Descargando y casando…'],
  'imdb.running_download': ['Download: {0} %', 'Download: {0}%', 'Descarga: {0} %'],
  'imdb.running_match': ['Encontrados: {0} de {1} ({2} %)', 'Found: {0} of {1} ({2}%)', 'Encontrados: {0} de {1} ({2} %)'],
  'imdb.running_ratings': ['Atualizando notas… {0} %', 'Updating ratings… {0}%', 'Actualizando notas… {0} %'],
  'imdb.waiting': ['Aguardando momento tranquilo', 'Waiting for a quiet moment', 'Esperando un momento tranquilo'],
  'background.continue': ['Continuar em segundo plano', 'Continue in background', 'Continuar en segundo plano'],
  'background.progress': ['Em segundo plano: {0}%', 'In background: {0}%', 'En segundo plano: {0}%'],
  'background.paused': ['Pausado enquanto assiste', 'Paused while watching', 'Pausado mientras ves'],
  'background.resume_at': ['Retoma após {0}', 'Resumes after {0}', 'Se reanuda después de {0}'],
  'background.stop': ['Parar', 'Stop', 'Detener'],
  'background.stop_hint': ['O progresso salvo será mantido. Com o automático ligado, a tarefa volta sozinha no próximo momento tranquilo.', 'Saved progress will be kept. If automatic updates are enabled, the task will resume at the next quiet moment.', 'Se conservará el progreso guardado. Con la actualización automática activada, la tarea volverá en el próximo momento tranquilo.'],
  'imdb.ready': ['Pronto em {0}', 'Ready on {0}', 'Listo el {0}'],
  'imdb.cancel': ['Cancelar', 'Cancel', 'Cancelar'],
  'imdb.status': ['{0} notas · {1} sem nota ainda', '{0} ratings · {1} without rating yet', '{0} notas · {1} sin nota aún'],
  'imdb.updated': ['Atualizado em {0}', 'Updated on {0}', 'Actualizado el {0}'],
  'imdb.never': ['Ainda não buscou as notas.', 'Ratings not fetched yet.', 'Aún no se buscaron las notas.'],
  'imdb.up_to_date': ['As notas já estão em dia.', 'Ratings are up to date.', 'Las notas ya están al día.'],
  'imdb.done': ['Notas do IMDb atualizadas.', 'IMDb ratings updated.', 'Notas de IMDb actualizadas.'],
  'imdb.auto': ['Atualização diária automática', 'Automatic daily update', 'Actualización diaria automática'],
  'imdb.dev_dir': ['Pasta local das bases IMDb (dev)', 'Local folder with IMDb datasets (dev)', 'Carpeta local de las bases IMDb (dev)'],
  'imdb.pending': ['sem nota ainda', 'no rating yet', 'sin nota aún'],
  'imdb.sort': ['Ordem: {0}', 'Order: {0}', 'Orden: {0}'],
  'imdb.sort.default': ['padrão', 'default', 'predeterminado'],
  'imdb.sort.rating': ['melhor nota', 'best rating', 'mejor nota'],
  'imdb.sort.rating7': ['nota 7+', 'rating 7+', 'nota 7+'],
  'tmdb.title': ['TMDb (opcional)', 'TMDb (optional)', 'TMDb (opcional)'],
  'tmdb.key': ['Chave do TMDb (opcional)', 'TMDb key (optional)', 'Clave de TMDb (opcional)'],
  'tmdb.server_automatic': ['Automático pelo servidor do Tarsio', 'Automatic via the Tarsio server', 'Automático por el servidor de Tarsio'],
  'tmdb.key_embedded': ['Chave embutida ativa (opcional trocar)', 'Embedded key active (optional override)', 'Clave integrada activa (opcional cambiar)'],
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
  'tmdb.about': ['Metadados e conferência de capas usam o servidor do Tarsio ou sua chave pessoal. As notas vêm do IMDb.', 'Metadata and poster checks use the Tarsio server or your personal key. Ratings come from IMDb.', 'Los metadatos y la verificación de carátulas usan el servidor de Tarsio o tu clave personal. Las notas provienen de IMDb.'],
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
  'nav.watched': ['Assistidos', 'Watched', 'Vistos'],
  'nav.back_btn': ['← Voltar', '← Back', '← Volver'],
  'watched.title': ['Assistidos', 'Watched', 'Vistos'],
  'watched.empty': ['Nada assistido ainda. Filmes concluídos e séries com episódios vistos aparecem aqui.', 'Nothing watched yet. Finished movies and series with watched episodes show up here.', 'Aún no hay nada visto. Las películas terminadas y series con episodios vistos aparecen aquí.'],
  'watched.hint': ['OK abre detalhes · Amarelo ou Vermelho desmarca · Azul desfaz', 'OK opens details · Yellow or Red unmarks · Blue undoes', 'OK abre detalles · Amarillo o Rojo desmarca · Azul deshace'],
  'watched.confirm_unmark_movie': ['Desmarcar "{0}" dos assistidos?', 'Remove "{0}" from watched?', '¿Quitar "{0}" de vistos?'],
  'watched.confirm_unmark_series': ['Desmarcar "{0}"? Isso apaga o progresso de todos os episódios desta série.', 'Unmark "{0}"? This erases the progress of all episodes in this series.', '¿Desmarcar "{0}"? Esto borra el progreso de todos los episodios de esta serie.'],
  'watched.unmark_btn': ['Desmarcar', 'Unmark', 'Desmarcar'],
  'favorites.empty': ['Nenhum favorito ainda. Use a tecla Vermelha ou os detalhes para favoritar.', 'No favorites yet. Use the Red key or details to favorite.', 'Aún no hay favoritos. Usa la tecla Roja o los detalles para marcar favoritos.'],
  'favorites.hint': ['OK abre detalhes · Vermelho remove dos favoritos · Amarelo marca assistido', 'OK opens details · Red removes from favorites · Yellow marks watched', 'OK abre detalles · Rojo quita de favoritos · Amarillo marca visto'],
  'favorites.organize': ['Organizar favoritos', 'Organize favorites', 'Organizar favoritos'],
  'favorites.all': ['Todos os favoritos', 'All favorites', 'Todos los favoritos'],
  'favorites.folder_create': ['Criar pasta', 'Create folder', 'Crear carpeta'],
  'favorites.folder_rename': ['Renomear pasta', 'Rename folder', 'Renombrar carpeta'],
  'favorites.folder_delete': ['Apagar pasta', 'Delete folder', 'Eliminar carpeta'],
  'favorites.folder_name': ['Nome da pasta', 'Folder name', 'Nombre de la carpeta'],
  'favorites.folder_choose': ['Abrir pasta', 'Open folder', 'Abrir carpeta'],
  'favorites.copy': ['Copiar seleção', 'Copy selection', 'Copiar selección'],
  'favorites.move': ['Mover seleção', 'Move selection', 'Mover selección'],
  'favorites.remove_selection': ['Remover seleção', 'Remove selection', 'Quitar selección'],
  'favorites.add_selection': ['Favoritar seleção', 'Favorite selection', 'Agregar selección a favoritos'],
  'favorites.select_mode': ['Selecionar: {0}', 'Select: {0}', 'Seleccionar: {0}'],
  'favorites.organize_hint': ['Verde: selecionar · OK: marcar · Azul: organizar', 'Green: select · OK: mark · Blue: organize', 'Verde: seleccionar · OK: marcar · Azul: organizar'],
  'favorites.error': ['Não foi possível organizar os favoritos', 'Could not organize favorites', 'No se pudieron organizar los favoritos'],
  'home.sync_never': ['Ainda não sincronizado', 'Not synced yet', 'Aún sin sincronizar'],
  'home.sync_one': ['Sincronizado em {0}', 'Synced on {0}', 'Sincronizado el {0}'] ,
  'home.sync_multi': ['Sincronização: {0}', 'Synced: {0}', 'Sincronización: {0}'],
  'home.sync_more': ['+{0}', '+{0}', '+{0}'],
  'set.appearance': ['Idioma e aparência', 'Language & appearance', 'Idioma y apariencia'],
  'set.theme': ['Tema', 'Theme', 'Tema'],
  'set.theme_dark': ['Escuro (padrão)', 'Dark (default)', 'Oscuro (predeterminado)'],
  'set.theme_light': ['Claro', 'Light', 'Claro'],
  'set.theme_auto': ['Automático (sistema)', 'Auto (system)', 'Automático (sistema)'],
  'set.lang_auto': ['Automático (idioma da TV)', 'Automatic (TV language)', 'Automático (idioma de la TV)'],
  'set.lang_pt': ['Português (Brasil)', 'Português (Brasil)', 'Português (Brasil)'],
  'set.lang_en': ['English', 'English', 'English'],
  'set.lang_es': ['Español', 'Español', 'Español'],
  'set.kind_m3u_file': ['M3U (arquivo)', 'M3U (file)', 'M3U (archivo)'],
  'set.kind_m3u_url': ['M3U', 'M3U', 'M3U'],
  'set.kind_xtream': ['Xtream', 'Xtream', 'Xtream'],
  'list.pos': ['Item {0} de {1}', 'Item {0} of {1}', 'Elemento {0} de {1}'],
  'home.recent': ['Canais recentes', 'Recent channels', 'Canales recientes'],
  'home.movies': ['Filmes', 'Movies', 'Películas'],
  'home.series': ['Séries', 'Series', 'Series'],
  'home.hero_empty': ['Selecione um item para ver os detalhes', 'Select an item to see details', 'Selecciona un elemento para ver detalles'],
  'cont.title': ['Continuar assistindo', 'Continue watching', 'Continuar viendo'],
  'cont.empty': ['Nada em andamento. Filmes e episódios que você começar a assistir aparecem aqui.', 'Nothing in progress. Movies and episodes you start watching show up here.', 'Nada en curso. Las películas y episodios que empieces aparecen aquí.'],
  'cont.hint': ['OK retoma · Info/Menu detalhes · Vermelho remove · Azul desfaz', 'OK resumes · Info/Menu details · Red removes · Blue undoes', 'OK reanuda · Info/Menu detalles · Rojo elimina · Azul deshace'],
  'cont.removed': ['Removido de "Continuar assistindo"', 'Removed from "Continue watching"', 'Quitado de "Continuar viendo"'],
  'cont.remove': ['Remover da lista', 'Remove from list', 'Quitar de la lista'],
  'cont.details': ['Ver detalhes', 'View details', 'Ver detalles'],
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
  'player.next_ep': ['Próximo episódio', 'Next episode', 'Siguiente episodio'],
  'player.play': ['Reproduzir', 'Play', 'Reproducir'],
  'player.pause': ['Pausar', 'Pause', 'Pausar'],
  'player.seek_options': ['▼ mais opções', '▼ more options', '▼ más opciones'],
  'player.rew': ['−10 s', '−10 s', '−10 s'],
  'player.fwd': ['+10 s', '+10 s', '+10 s'],
  'player.options': ['Faixas', 'Tracks', 'Pistas'],
  'player.back': ['← Voltar', '← Back', '← Volver'],
  'diagnosis.unknown': ['Não foi possível acessar a fonte. Confira os dados e tente novamente; se persistir, consulte o provedor.', 'Could not access the source. Check its details and retry; if it continues, contact the provider.', 'No se pudo acceder a la fuente. Comprueba los datos e inténtalo de nuevo; si persiste, consulta al proveedor.'],
  'diagnosis.offline': ['Este aparelho está sem conexão. Verifique a rede e tente de novo.', 'This device is offline. Check its network and try again.', 'Este dispositivo está sin conexión. Comprueba la red y vuelve a intentarlo.'],
  'diagnosis.dns': ['Não foi possível localizar o servidor. Confira o endereço e o DNS da rede.', 'The server address could not be resolved. Check the address and network DNS.', 'No se pudo encontrar el servidor. Comprueba la dirección y el DNS de la red.'],
  'diagnosis.timeout': ['O servidor demorou para responder. Verifique a internet e tente novamente; se persistir, consulte seu provedor. O Tarsio é apenas o reprodutor.', 'The server took too long to respond. Check your connection and retry; if it continues, contact your provider. Tarsio is only the player.', 'El servidor tardó demasiado en responder. Comprueba la conexión e inténtalo de nuevo; si persiste, consulta a tu proveedor. Tarsio es solo el reproductor.'],
  'diagnosis.forbidden': ['Acesso negado pelo servidor: pode ser bloqueio da conta, da região ou do IP. Fale com o provedor. O Tarsio é apenas o reprodutor.', 'Access denied by the server: the account, region or IP may be blocked. Contact the provider. Tarsio is only the player.', 'Acceso denegado por el servidor: la cuenta, región o IP pueden estar bloqueadas. Habla con el proveedor. Tarsio es solo el reproductor.'],
  'diagnosis.auth': ['O provedor recusou o acesso. Confira usuário, senha e situação da conta com ele. O Tarsio é apenas o reprodutor.', 'The provider refused access. Check your username, password and account with them. Tarsio is only the player.', 'El proveedor rechazó el acceso. Comprueba usuario, contraseña y cuenta con él. Tarsio es solo el reproductor.'],
  'diagnosis.removed': ['O conteúdo não foi encontrado no provedor. Atualize a lista ou consulte-o. O Tarsio é apenas o reprodutor.', 'The content was not found at the provider. Refresh the playlist or contact them. Tarsio is only the player.', 'No se encontró el contenido en el proveedor. Actualiza la lista o consúltale. Tarsio es solo el reproductor.'],
  'diagnosis.rate_limited': ['O servidor limitou os pedidos. Aguarde e tente novamente.', 'The server limited requests. Wait and try again.', 'El servidor limitó las solicitudes. Espera e inténtalo de nuevo.'],
  'diagnosis.provider_down': ['O servidor do provedor está indisponível. Tente novamente ou consulte-o. O Tarsio é apenas o reprodutor.', 'The provider server is unavailable. Retry or contact them. Tarsio is only the player.', 'El servidor del proveedor no está disponible. Inténtalo de nuevo o consúltale. Tarsio es solo el reproductor.'],
  'diagnosis.network': ['Não foi possível conectar. Confira a internet; se ela funcionar, consulte o provedor. O Tarsio é apenas o reprodutor.', 'Could not connect. Check your internet; if it works, contact the provider. Tarsio is only the player.', 'No se pudo conectar. Comprueba internet; si funciona, consulta al proveedor. Tarsio es solo el reproductor.'],
  'diagnosis.unsupported': ['Este aparelho não reconheceu o formato. Tente outro formato ou consulte seu provedor.', 'This device did not recognize the format. Try another format or contact your provider.', 'Este dispositivo no reconoce el formato. Prueba otro formato o consulta a tu proveedor.'],
  'diagnosis.playlist_invalid': ['A lista está vazia ou incompleta. Confira o endereço com seu provedor. O Tarsio é apenas o reprodutor.', 'The playlist is empty or incomplete. Check its address with your provider. Tarsio is only the player.', 'La lista está vacía o incompleta. Comprueba su dirección con tu proveedor. Tarsio es solo el reproductor.'],
  'diagnosis.account_expired': ['Sua conta expirou. Consulte seu provedor. O Tarsio é apenas o reprodutor.', 'Your account has expired. Contact your provider. Tarsio is only the player.', 'Tu cuenta ha caducado. Consulta a tu proveedor. Tarsio es solo el reproductor.'],
  'diagnosis.account_disabled': ['Sua conta está desativada. Consulte seu provedor. O Tarsio é apenas o reprodutor.', 'Your account is disabled. Contact your provider. Tarsio is only the player.', 'Tu cuenta está desactivada. Consulta a tu proveedor. Tarsio es solo el reproductor.'],
  'diagnosis.connections_full': ['Na última consulta, todas as conexões da conta estavam em uso. Feche outra tela ou consulte seu provedor.', 'At the last check, all account connections were in use. Close another screen or contact your provider.', 'En la última consulta, todas las conexiones de la cuenta estaban en uso. Cierra otra pantalla o consulta a tu proveedor.'],
  'diagnosis.connections_refused': ['Na última consulta, todas as conexões da conta estavam em uso ({0} telas permitidas). Feche outra tela ou aguarde.', 'At the last check, all account connections were in use ({0} screens allowed). Close another screen or wait.', 'En la última consulta, todas las conexiones de la cuenta estaban en uso ({0} pantallas permitidas). Cierra otra pantalla o espera.'],
  'player.connection_limit': ['Na última consulta, sua conta permitia {0} telas e todas estavam em uso.', 'At the last check, your account allowed {0} screens and all were in use.', 'En la última consulta, tu cuenta permitía {0} pantallas y todas estaban en uso.'],
  'player.format': ['Trocar formato (TS/HLS)', 'Change format (TS/HLS)', 'Cambiar formato (TS/HLS)'],
  'player.mini_guide': ['Mini guia', 'Mini guide', 'Mini guía'],
  'player.mini_guide_empty': ['Nenhum canal nesta categoria', 'No channels in this category', 'No hay canales en esta categoría'],
  'player.mini_guide_hint': ['OK: trocar · ◀▶: categoria · Voltar: fechar', 'OK: tune · ◀▶: category · Back: close', 'OK: sintonizar · ◀▶: categoría · Atrás: cerrar'],
  'player.stats': ['Estatísticas', 'Statistics', 'Estadísticas'],
  'player.stats_resolution': ['Resolução', 'Resolution', 'Resolución'],
  'player.stats_codec': ['Codec', 'Codec', 'Códec'],
  'player.stats_bitrate': ['Taxa de bits', 'Bitrate', 'Tasa de bits'],
  'player.stats_buffer_detail': ['Buffer', 'Buffer', 'Búfer'],
  'player.stats_dropped': ['Quadros perdidos', 'Dropped frames', 'Fotogramas perdidos'],
  'player.stats_format': ['Formato', 'Format', 'Formato'],
  'player.state_idle': ['Parado', 'Idle', 'Detenido'],
  'player.state_loading': ['Abrindo', 'Opening', 'Abriendo'],
  'player.state_buffering': ['Carregando', 'Buffering', 'Cargando'],
  'player.state_playing': ['Reproduzindo', 'Playing', 'Reproduciendo'],
  'player.state_paused': ['Pausado', 'Paused', 'Pausado'],
  'player.state_ended': ['Concluído', 'Ended', 'Terminado'],
  'player.state_error': ['Erro', 'Error', 'Error'],
  'player.stats_buffer': ['Estado', 'State', 'Estado'],
  'player.stats_open': ['Tempo de abertura', 'Opening time', 'Tiempo de apertura'],
  'player.stats_reconnects': ['Reconexões', 'Reconnections', 'Reconexiones'],
  'player.retry': ['Tentar de novo', 'Try again', 'Intentar de nuevo'],
  'player.paused_badge': ['Pausado', 'Paused', 'En pausa'],
  'player.pause_resume_hint': ['OK para continuar', 'Press OK to continue', 'OK para continuar'],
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
  'set.light_hint2': ['Menos imagens simultâneas, sem transições nem prévia de vídeo.', 'Fewer simultaneous images, no transitions or video preview.', 'Menos imágenes simultáneas, sin transiciones ni vista previa.'],
  'set.source_menu': ['Opções da fonte', 'Source options', 'Opciones de la fuente'],
  'source.shrink': ['A lista {0} encolheu de {1} para {2} itens. Aceitar mesmo assim?', 'List {0} shrank from {1} to {2} items. Accept anyway?', 'La lista {0} pasó de {1} a {2} elementos. ¿Aceptar de todos modos?'],
  'source.invalid': ['Lista inválida.', 'Invalid list.', 'Lista inválida.'],
  'source.truncated': ['Lista truncada: falta a URL da última entrada.', 'Truncated list: the last entry has no URL.', 'Lista truncada: falta la URL de la última entrada.'],
  'source.invalid_ratio': ['Muitas entradas inválidas na lista.', 'Too many invalid entries in the list.', 'Demasiadas entradas inválidas en la lista.'],
  'source.empty': ['Lista vazia.', 'Empty list.', 'Lista vacía.'],
  'source.cache_adocao_falhou': ['Falha ao abrir o catálogo atualizado (cache_adocao_falhou). A atualização será tentada novamente.', 'Could not open the updated catalog (cache_adocao_falhou). The update will be retried.', 'No se pudo abrir el catálogo actualizado (cache_adocao_falhou). Se volverá a intentar.'],
  'source.cache_gravacao_falhou': ['Falha ao salvar o catálogo (cache_gravacao_falhou). A atualização será tentada novamente.', 'Could not save the catalog (cache_gravacao_falhou). The update will be retried.', 'No se pudo guardar el catálogo (cache_gravacao_falhou). Se volverá a intentar.'],
  'source.cache_ausente': ['Catálogo em cache ausente (cache_ausente). A atualização será tentada novamente.', 'Cached catalog missing (cache_ausente). The update will be retried.', 'Falta el catálogo en caché (cache_ausente). Se volverá a intentar.'],
  'source.shrink_rejected': ['Lista anterior mantida.', 'Previous list kept.', 'Se mantuvo la lista anterior.'],
  'source.shrink_accept': ['Aceitar', 'Accept', 'Aceptar'],
  'source.shrink_keep': ['Manter a anterior', 'Keep previous', 'Mantener la anterior'],
  'source.updated': ['Lista {0} atualizada: +{1} filmes, +{2} séries, +{3} canais', 'List {0} updated: +{1} movies, +{2} series, +{3} channels', 'Lista {0} actualizada: +{1} películas, +{2} series, +{3} canales'],
  'source.result': ['+{0} / −{1}', '+{0} / −{1}', '+{0} / −{1}'],
  'set.refresh_all': ['Atualizar todas', 'Refresh all', 'Actualizar todas'],
  'set.refresh_interval': ['Intervalo de atualização', 'Refresh interval', 'Intervalo de actualización'],
  'set.refresh_on_open': ['Ao abrir o app', 'When the app opens', 'Al abrir la app'],
  'set.refresh_manual': ['Só manual', 'Manual only', 'Solo manual'],
  'set.refresh_every': ['A cada {0} h', 'Every {0} h', 'Cada {0} h'],
  'set.refresh_limit': ['Limite durante filmes e séries', 'Limit during movies and series', 'Límite durante películas y series'],
  'set.refresh_limit_value': ['{0} KiB/s', '{0} KiB/s', '{0} KiB/s'],
  'set.refresh_invalid': ['Escolha 0, 1 (ao abrir), 6, 12, 24 ou 48.', 'Choose 0, 1 (on open), 6, 12, 24 or 48.', 'Elige 0, 1 (al abrir), 6, 12, 24 o 48.'],
  'set.last_refresh': ['Última atualização: {0}', 'Last refresh: {0}', 'Última actualización: {0}'],
  'set.refresh_never': ['nunca', 'never', 'nunca'],
  'set.source_error': ['Erro: {0}', 'Error: {0}', 'Error: {0}'],
  'set.refresh_now': ['Atualizar agora', 'Refresh now', 'Actualizar ahora'],
  'set.url_masked': ['A URL tem trechos ocultos (***): deixe como está ou digite a URL completa.', 'The URL has hidden parts (***): leave it as is or type the full URL.', 'La URL tiene partes ocultas (***): déjela igual o escriba la URL completa.'],
  'set.pass_needed': ['Ao trocar o usuário, digite também a senha.', 'When changing the user, also type the password.', 'Al cambiar el usuario, escriba también la contraseña.'],
  'set.edit_source': ['Editar lista…', 'Edit list…', 'Editar lista…'],
  'set.source_saved': ['Lista salva.', 'List saved.', 'Lista guardada.'],
  'form.pass_keep': ['Senha (já guardada: deixe em branco para manter)', 'Password (already saved: leave blank to keep)', 'Contraseña (ya guardada: deje en blanco para mantener)'],
  'altoffer.none': ['Não foi possível atualizar a lista "{0}" ({1}). Se o endereço do indisponível, cadastre um servidor alternativo.', 'Could not update the list "{0}" ({1}). If the indisponível, add an alternative server.', 'No se pudo actualizar la lista "{0}" ({1}). Si la dirección del proveedor está bloqueada, añada un servidor alternativo.'],
  'altoffer.have': ['Não foi possível atualizar a lista "{0}" ({1}), nem pelo servidor alternativo cadastrado. Confira o endereço dele ou remova o alternativo.', 'Could not update the list "{0}" ({1}), not even through the saved alternative server. Check its address or remove the alternative.', 'No se pudo actualizar la lista "{0}" ({1}), ni por el servidor alternativo guardado. Revise su dirección o quite el alternativo.'],
  'altoffer.later': ['Agora não', 'Not now', 'Ahora no'],
  'set.alt_edit': ['Servidor alternativo…', 'Alternative server…', 'Servidor alternativo…'],
  'set.alt_value': ['Alternativo: {0}', 'Alternative: {0}', 'Alternativo: {0}'],
  'set.alt_saved': ['Servidor alternativo salvo. Atualize a fonte para aplicar à lista.', 'Alternative server saved. Refresh the source to apply it to the list.', 'Servidor alternativo guardado. Actualiza la fuente para aplicarlo a la lista.'],
  'set.alt_bad': ['Use host, host:porta ou uma URL http(s).', 'Use host, host:port or an http(s) URL.', 'Usa host, host:puerto o una URL http(s).'],
  'form.alt': ['Servidor alternativo (opcional: host[:porta] ou URL)', 'Alternative server (optional: host[:port] or URL)', 'Servidor alternativo (opcional: host[:puerto] o URL)'],
  'set.reopen_live': ['Oferecer reabrir o último canal ao iniciar', 'Offer to reopen the last channel at startup', 'Ofrecer reabrir el último canal al iniciar'],
  'epg.sources_title': ['Fontes de programação (XMLTV)', 'Guide sources (XMLTV)', 'Fuentes de programación (XMLTV)'],
  'epg.sources_hint': ['A ordem define a prioridade. Fontes automáticas vêm da playlist.', 'Order defines priority. Auto sources come from the playlist.', 'El orden define la prioridad. Las fuentes automáticas vienen de la lista.'],
  'epg.add_source': ['Adicionar fonte XMLTV…', 'Add XMLTV source…', 'Añadir fuente XMLTV…'],
  'epg.add_name': ['Nome da fonte (opcional)', 'Source name (optional)', 'Nombre de la fuente (opcional)'],
  'epg.add_url': ['URL do XMLTV (.xml ou .xml.gz)', 'XMLTV URL (.xml or .xml.gz)', 'URL XMLTV (.xml o .xml.gz)'],
  'epg.bad_url': ['Informe uma URL http(s) válida.', 'Enter a valid http(s) URL.', 'Introduce una URL http(s) válida.'],
  'epg.refresh_all': ['Atualizar todas as fontes', 'Refresh all sources', 'Actualizar todas las fuentes'],
  'epg.auto_badge': ['Auto', 'Auto', 'Auto'],
  'epg.manual_badge': ['Manual', 'Manual', 'Manual'],
  'epg.disabled_badge': ['Desativada', 'Disabled', 'Desactivada'],
  'epg.source_stats': ['{0} canais · {1} programas · Fuso {2}', '{0} channels · {1} programmes · Offset {2}', '{0} canales · {1} programas · Desfase {2}'],
  'epg.matched_count': ['Canais com guia: {0} de {1}', 'Channels with guide: {0} of {1}', 'Canales con guía: {0} de {1}'],
  'epg.last_update': ['Última atualização: {0}', 'Last updated: {0}', 'Última actualización: {0}'],
  'epg.source_empty': ['Nenhuma fonte de programação cadastrada.', 'No guide source configured.', 'Ninguna fuente de programación configurada.'],
  'epg.enable': ['Ativar', 'Enable', 'Activar'],
  'epg.disable': ['Desativar', 'Disable', 'Desactivar'],
  'epg.move_up': ['Subir prioridade', 'Move up', 'Subir prioridad'],
  'epg.move_down': ['Descer prioridade', 'Move down', 'Bajar prioridad'],
  'epg.offset_minus': ['Fuso −30 min', 'Offset −30 min', 'Desfase −30 min'],
  'epg.offset_plus': ['Fuso +30 min', 'Offset +30 min', 'Desfase +30 min'],
  'epg.reload_one': ['Recarregar agora', 'Reload now', 'Recargar ahora'],
  'epg.clear_cache': ['Limpar cache desta fonte', 'Clear source cache', 'Limpiar caché de esta fuente'],
  'epg.remove_source': ['Remover fonte', 'Remove source', 'Eliminar fuente'],
  'epg.wishlist_title': ['Lista de desejos (alertas)', 'Wishlist alerts', 'Lista de deseos (alertas)'],
  'epg.wishlist_hint': ['Avise quando passar um time, programa ou palavra-chave.', 'Alert when a team, show or keyword is airing soon.', 'Avisar cuando emitan un equipo, programa o palabra clave.'],
  'epg.wishlist_add': ['Adicionar alerta…', 'Add alert…', 'Añadir alerta…'],
  'epg.wishlist_prompt': ['Palavra-chave (ex.: Futebol, Jornal)', 'Keyword (e.g. Champions, News)', 'Palabra clave (p. ej. Champions, Noticias)'],
  'epg.wishlist_empty': ['Nenhum alerta na lista de desejos.', 'No wishlist alerts configured.', 'Ningún alerta en la lista de deseos.'],
  'epg.bind_title': ['Programação deste canal', 'Programme guide for this channel', 'Programación de este canal'],
  'epg.bind_btn': ['Escolher programação…', 'Choose guide channel…', 'Elegir programación…'],
  'epg.bind_current': ['Vinculado a: {0} ({1})', 'Matched to: {0} ({1})', 'Vinculado a: {0} ({1})'],
  'epg.bind_none': ['Sem programação vinculada', 'No guide matched', 'Sin programación vinculada'],
  'epg.bind_search': ['Filtrar canal no XMLTV…', 'Filter XMLTV channel…', 'Filtrar canal en XMLTV…'],
  'epg.bind_reset': ['Voltar para automático', 'Reset to automatic', 'Volver a automático'],
  'epg.bind_empty': ['Nenhum candidato encontrado nas fontes carregadas.', 'No candidates found in loaded sources.', 'No se encontraron candidatos en las fuentes cargadas.'],
  'epg.rule_manual': ['manual', 'manual', 'manual'],
  'epg.rule_exact': ['exato', 'exact', 'exacto'],
  'epg.rule_normalized': ['normalizado', 'normalized', 'normalizado'],
  'epg.rule_fuzzy': ['aproximado', 'fuzzy', 'aproximado'],
  'guide.tab_channels': ['Por canal', 'By channel', 'Por canal'],
  'guide.tab_sports': ['Esportes', 'Sports', 'Deportes'],
  'guide.tab_movies': ['Filmes', 'Movies', 'Películas'],
  'guide.tab_series': ['Séries', 'Series', 'Series'],
  'guide.tab_news': ['Notícias', 'News', 'Noticias'],
  'guide.tab_kids': ['Infantil', 'Kids', 'Infantil'],
  'guide.tab_documentaries': ['Documentários', 'Docs', 'Documentales'],
  'guide.mod_all': ['Todas', 'All', 'Todas'],
  'guide.mod_football': ['Futebol', 'Football', 'Fútbol'],
  'guide.mod_basketball': ['Basquete', 'Basketball', 'Baloncesto'],
  'guide.mod_motorsport': ['Automobilismo', 'Motorsport', 'Motor'],
  'guide.mod_tennis': ['Tênis', 'Tennis', 'Tenis'],
  'guide.mod_fighting': ['Lutas', 'Fighting', 'Combate'],
  'guide.mod_volleyball': ['Vôlei', 'Volleyball', 'Voleibol'],
  'guide.mod_american_football': ['Fut. Americano', 'Am. Football', 'Fút. Americano'],
  'guide.mod_baseball': ['Beisebol', 'Baseball', 'Béisbol'],
  'guide.mod_golf': ['Golfe', 'Golf', 'Golf'],
  'guide.mod_cycling': ['Ciclismo', 'Cycling', 'Ciclismo'],
  'guide.mod_esports': ['eSports', 'eSports', 'eSports'],
  'guide.indexing': ['Classificando programação das próximas 6 h…', 'Indexing next 6h programmes…', 'Clasificando programación de las próximas 6 h…'],
  'guide.topic_empty': ['Nenhum programa no ar neste tema agora.', 'No programmes on air for this topic now.', 'No hay programas en emisión en este tema ahora.'],
  'epg.wish_live': ['No ar agora', 'On air now', 'En emisión ahora'],
  'epg.wish_soon': ['Começa em {0} min', 'Starts in {0} min', 'Empieza en {0} min'],
  'epg.wish_watch': ['Verde: Assistir', 'Green: Watch', 'Verde: Ver'],
  'epg.wish_multi_channels': ['{0} canais exibem este programa', '{0} channels airing this', '{0} canales emiten esto'],
  'epg.wish_choose_channel': ['Escolha o canal para assistir', 'Choose channel to watch', 'Elige el canal para ver'],
  'epg.err_invalid_url': ['Informe uma URL http(s) válida para o EPG.', 'Enter a valid http(s) URL for the guide.', 'Introduce una URL http(s) válida para la guía.'],
  'epg.err_unknown_source': ['Fonte de EPG desconhecida.', 'Unknown EPG source.', 'Fuente de EPG desconocida.'],
  'epg.err_unknown_channel': ['Canal não encontrado.', 'Channel not found.', 'Canal no encontrado.'],
  'epg.err_empty_channel_id': ['Identificador do canal de EPG vazio.', 'Empty EPG channel identifier.', 'Identificador del canal de EPG vacío.'],
  'epg.err_unknown_topic': ['Tema de programação desconhecido.', 'Unknown guide topic.', 'Tema de programación desconocido.'],
  'epg.err_unknown_modality': ['Modalidade esportiva desconhecida.', 'Unknown sport modality.', 'Modalidad deportiva desconocida.'],
  'epg.err_empty_keyword': ['Informe uma palavra-chave para o alerta.', 'Enter a keyword for the alert.', 'Introduce una palabra clave para la alerta.'],
  'epg.err_import_not_started': ['Importação do guia não iniciada.', 'Guide import has not started.', 'La importación de la guía no ha comenzado.'],
  'epg.err_import_incomplete': ['Importação do guia ainda está incompleta.', 'Guide import is still incomplete.', 'La importación de la guía aún está incompleta.'],
  'epg.warn_incomplete': ['Guia incompleto: foram importados os dados disponíveis.', 'Incomplete guide: available data was imported.', 'Guía incompleta: se importaron los datos disponibles.'],
  'epg.err_catalog_changed': ['O catálogo mudou durante a importação do guia.', 'The catalogue changed while importing the guide.', 'El catálogo cambió durante la importación de la guía.'],
  'epg.err_invalid_xml': ['O arquivo XMLTV está inválido ou corrompido.', 'The XMLTV guide file is invalid or corrupted.', 'El archivo XMLTV no es válido o está dañado.'],
  'epg.err_too_large': ['O guia descomprimido passa do limite permitido (arquivo malicioso ou corrompido).', 'The decompressed guide exceeds the allowed limit (malicious or corrupted file).', 'La guía descomprimida supera el límite permitido (archivo malicioso o dañado).'],
  'epg.err_io': ['Falha ao ler os dados da guia de programação.', 'Failed to read programme guide data.', 'Error al leer los datos de la guía.'],
  'cloud_backup.title': ['Backup na nuvem', 'Cloud backup', 'Copia en la nube'],
  'cloud_backup.now': ['Fazer backup agora', 'Back up now', 'Hacer copia ahora'],
  'cloud_backup.update': ['Atualizar backup na nuvem', 'Update cloud backup', 'Actualizar copia en la nube'],
  'cloud_backup.view_code': ['Ver código do backup', 'View backup code', 'Ver código de la copia'],
  'cloud_backup.restore': ['Restaurar backup na nuvem', 'Restore from cloud backup', 'Restaurar copia en la nube'],
  'cloud_backup.delete': ['Apagar backup da nuvem', 'Delete cloud backup', 'Eliminar copia de la nube'],
  'cloud_backup.disabled_badge': ['Indisponível', 'Unavailable', 'No disponible'],
  'cloud_backup.no_server': ['Backup na nuvem desativado: endereço do servidor não configurado nesta compilação (VITE_RELAY_URL).', 'Cloud backup disabled: server address is not configured in this build (VITE_RELAY_URL).', 'Copia en la nube desactivada: la dirección del servidor no está configurada en esta compilación (VITE_RELAY_URL).'],
  'cloud_backup.warning': ['Atenção: quem tiver este código pode restaurar tudo, inclusive as listas com usuário e senha do provedor. O backup é cifrado no aparelho e o código não pode ser recuperado.', 'Warning: anyone with this code can restore everything, including playlists with provider username and password. The backup is encrypted on this device and the code cannot be recovered.', 'Atención: quien tenga este código podrá restaurar todo, incluidas las listas con usuario y contraseña del proveedor. La copia se cifra en el dispositivo y el código no se puede recuperar.'],
  'cloud_backup.code_title': ['Código do backup', 'Backup code', 'Código de la copia'],
  'cloud_backup.code_label': ['Código de backup', 'Backup code', 'Código de copia'],
  'cloud_backup.code_saved': ['Backup enviado para a nuvem.', 'Backup uploaded to the cloud.', 'Copia subida a la nube.'],
  'cloud_backup.updated': ['Backup atualizado na nuvem.', 'Cloud backup updated.', 'Copia en la nube actualizada.'],
  'cloud_backup.restore_hint': ['Digite o código com o controle ou pelo celular pareado (os traços são opcionais).', 'Enter the code with the remote or paired phone (dashes are optional).', 'Introduce el código con el mando o el teléfono vinculado (los guiones son opcionales).'],
  'cloud_backup.delete_hint': ['Apaga o backup salvo no servidor. Digite o código se estiver em outro aparelho.', 'Deletes the backup stored on the server. Enter the code if it is on another device.', 'Elimina la copia guardada en el servidor. Introduce el código si está en otro dispositivo.'],
  'cloud_backup.delete_confirm': ['Apagar o backup na nuvem? O código deixará de funcionar.', 'Delete the cloud backup? The code will stop working.', '¿Eliminar la copia en la nube? El código dejará de funcionar.'],
  'cloud_backup.deleted': ['Backup apagado da nuvem.', 'Cloud backup deleted.', 'Copia eliminada de la nube.'],
  'cloud_backup.restored': ['Backup restaurado com sucesso.', 'Backup restored successfully.', 'Copia restaurada correctamente.'],
  'cloud_backup.invalid_code': ['Código inválido. Confira os 24 caracteres e tente de novo.', 'Invalid code. Check the 24 characters and try again.', 'Código inválido. Revisa los 24 caracteres e inténtalo de nuevo.'],
  'cloud_backup.not_found': ['Backup não encontrado ou expirado (180 dias sem acesso).', 'Backup not found or expired (180 days without access).', 'Copia no encontrada o caducada (180 días sin acceso).'],
  'cloud_backup.forbidden': ['O servidor recusou a operação para este código.', 'The server rejected this operation for that code.', 'El servidor rechazó la operación para este código.'],
  'cloud_backup.too_large': ['A configuração passou do limite de 600 KiB para backup na nuvem.', 'Configuration exceeds the 600 KiB limit for cloud backup.', 'La configuración supera el límite de 600 KiB para la copia en la nube.'],
  'cloud_backup.rate_limit': ['Muitas tentativas ou cota diária atingida. Aguarde antes de tentar novamente.', 'Too many attempts or daily quota reached. Wait before trying again.', 'Demasiados intentos o cuota diaria alcanzada. Espera antes de volver a intentarlo.'],
  'cloud_backup.storage_full': ['Espaço de backups na nuvem esgotado no servidor. Tente novamente mais tarde.', 'Server cloud backup storage is full. Please try again later.', 'El almacenamiento de copias en el servidor está lleno. Inténtalo más tarde.'],
  'cloud_backup.bad_blob': ['Código incorreto ou backup adulterado.', 'Wrong code or corrupted backup.', 'Código incorrecto o copia alterada.'],
  'cloud_backup.loading_save': ['Cifrando e enviando backup…', 'Encrypting and uploading backup…', 'Cifrando y subiendo copia…'],
  'cloud_backup.loading_restore': ['Baixando e restaurando backup…', 'Downloading and restoring backup…', 'Descargando y restaurando copia…'],
  'cloud_backup.loading_delete': ['Apagando backup na nuvem…', 'Deleting cloud backup…', 'Eliminando copia en la nube.'],
};

let current: Lang = 'pt-BR';

export function setLang(l: Lang): void {
  current = l;
  if (typeof document !== 'undefined' && document.documentElement) {
    document.documentElement.lang = l;
  }
}

export function getLang(): Lang {
  return current;
}

/** Mapeia um código de idioma/localidade (BCP-47 ou POSIX da TV) para `pt-BR`, `es` ou `en`. */
export function mapLocaleToLang(tag: string | null | undefined): Lang {
  const norm = (tag ?? '').trim().toLowerCase().replace(/_/g, '-').split('.')[0].split('@')[0];
  if (norm === 'pt' || norm.startsWith('pt-')) return 'pt-BR';
  if (norm === 'es' || norm.startsWith('es-')) return 'es';
  return 'en';
}

/** Detecta o idioma mais próximo dentre `pt-BR`, `es` e `en` a partir da TV/navegador. */
export function detectDeviceLang(env?: {
  tizenLocale?: string | null;
  language?: string | null;
  languages?: readonly string[] | null;
}): Lang {
  const candidates: string[] = [];
  if (env?.tizenLocale) candidates.push(env.tizenLocale);
  if (env?.language) candidates.push(env.language);
  if (env?.languages) for (const l of env.languages) if (l) candidates.push(l);
  const first = candidates.find((c) => c.trim().length > 0);
  return first ? mapLocaleToLang(first) : 'en';
}

export function browserDeviceLang(tizenLocale?: string | null): Lang {
  const nav = typeof navigator !== 'undefined' ? navigator : undefined;
  return detectDeviceLang({
    tizenLocale,
    language: nav?.language,
    languages: nav?.languages,
  });
}

/**
 * Resolve o idioma inicial preservando a escolha já existente no núcleo caso o usuário
 * ainda não tenha `langMode` gravado (migração sem sobrescrever pelo idioma do aparelho).
 */
export function resolveInitialLangState(
  rawLangMode: 'auto' | Lang | undefined,
  coreLang: Lang | null | undefined,
  hasSavedSettings: boolean,
  deviceLang: Lang,
): { lang: Lang; mode: 'auto' | Lang; persistLangMode?: Lang } {
  if (rawLangMode === undefined) {
    if (hasSavedSettings && coreLang) {
      return { lang: coreLang, mode: coreLang, persistLangMode: coreLang };
    }
    return { lang: deviceLang, mode: 'auto' };
  }
  if (rawLangMode === 'auto') return { lang: deviceLang, mode: 'auto' };
  return { lang: rawLangMode, mode: rawLangMode };
}

/** Lê `tizen.systeminfo` LOCALE assincronamente quando disponível na TV Samsung. */
export function readTizenLocale(cb: (locale: string | null) => void): void {
  try {
    const w = typeof window !== 'undefined' ? (window as unknown as {
      tizen?: {
        systeminfo?: {
          getPropertyValue?: (
            prop: string,
            onOk: (v: { language?: string; locale?: string }) => void,
            onErr?: () => void,
          ) => void;
        };
      };
    }) : undefined;
    const getProp = w?.tizen?.systeminfo?.getPropertyValue;
    if (typeof getProp !== 'function') {
      cb(null);
      return;
    }
    getProp(
      'LOCALE',
      (v) => cb(v?.language || v?.locale || null),
      () => cb(null),
    );
  } catch {
    cb(null);
  }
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

/** Formata data e hora curta (ex.: `13/12 16:20`) para resumos de sincronização. */
export function fmtDateTime(sec: number, lang: Lang = current): string {
  const d = new Date(sec * 1000);
  const p = (n: number) => (n < 10 ? '0' + n : String(n));
  try {
    if (typeof Intl !== 'undefined' && Intl.DateTimeFormat) {
      return new Intl.DateTimeFormat(lang, {
        day: '2-digit',
        month: '2-digit',
        hour: '2-digit',
        minute: '2-digit',
        hour12: false,
      }).format(d);
    }
  } catch {
    /* fallback manual */
  }
  return `${p(d.getDate())}/${p(d.getMonth() + 1)} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

const numFormatters = new Map<Lang, Intl.NumberFormat>();

/** Formata um inteiro segundo o idioma ativo (ex.: `2.480` em pt-BR/es, `2,480` em en). */
export function fmtNumber(n: number, lang: Lang = current): string {
  const v = Math.round(n);
  try {
    if (typeof Intl !== 'undefined' && Intl.NumberFormat) {
      let nf = numFormatters.get(lang);
      if (!nf) {
        nf = new Intl.NumberFormat(lang);
        numFormatters.set(lang, nf);
      }
      return nf.format(v);
    }
  } catch {
    /* fallback */
  }
  return String(v);
}

export function sourceErrorText(error: string): string {
  const keys: Record<string, string> = {
    source_invalid: 'source.invalid', source_truncated: 'source.truncated',
    source_invalid_ratio: 'source.invalid_ratio', source_empty: 'source.empty',
    cache_adocao_falhou: 'source.cache_adocao_falhou', cache_gravacao_falhou: 'source.cache_gravacao_falhou', cache_ausente: 'source.cache_ausente',
    source_shrink_rejected: 'source.shrink_rejected', account_expired: 'diagnosis.account_expired',
    account_disabled: 'diagnosis.account_disabled', account_auth: 'diagnosis.auth',
  };
  return keys[error] ? tr(keys[error]) : tr('diagnosis.unknown');
}

export function sourceFailureText(name: string, error: string, diagnostic: string | null): string {
  const key = diagnostic && /^[a-z_]+$/.test(diagnostic) ? diagnostic : 'unknown';
  const code = /^(source_invalid|source_truncated|source_invalid_ratio|source_empty|source_shrink_rejected|account_expired|account_disabled|account_auth)$/.test(error) ? error : key;
  const message = error === 'source_shrink_rejected' ? sourceErrorText(error) : tr('status.error', name, key !== 'unknown' ? tr('diagnosis.' + key) : sourceErrorText(error));
  return `${message} [${code}]`;
}

export function epgErrorText(error: string, raw?: { diagnostic_key?(json: string): string }): string {
  const code = error.trim().split(/[:\s]/)[0];
  const map: Record<string, string> = {
    epg_invalid_url: 'epg.err_invalid_url',
    epg_unknown_source: 'epg.err_unknown_source',
    epg_unknown_channel: 'epg.err_unknown_channel',
    epg_empty_channel_id: 'epg.err_empty_channel_id',
    epg_unknown_topic: 'epg.err_unknown_topic',
    epg_unknown_modality: 'epg.err_unknown_modality',
    epg_empty_keyword: 'epg.err_empty_keyword',
    epg_import_not_started: 'epg.err_import_not_started',
    epg_import_incomplete: 'epg.err_import_incomplete',
    epg_incomplete: 'epg.warn_incomplete',
    epg_catalog_changed: 'epg.err_catalog_changed',
    epg_invalid_xml: 'epg.err_invalid_xml',
    epg_io_error: 'epg.err_io',
    epg_too_large: 'epg.err_too_large',
  };
  if (map[code]) return `${tr(map[code])} [${code}]`;
  const key = diagnosticKey(raw, error) ?? 'unknown';
  return `${tr('diagnosis.' + key)} [${key}]`;
}


/** Nome legível dos códigos de áudio e legenda mais comuns. */
export function trackLanguage(code: string): string {
  const key = code.trim().toLowerCase().split(/[-_]/)[0];
  const names: Record<string, [string, string, string]> = {
    pt: ['Português', 'Portuguese', 'Portugués'], por: ['Português', 'Portuguese', 'Portugués'],
    en: ['Inglês', 'English', 'Inglés'], eng: ['Inglês', 'English', 'Inglés'],
    es: ['Espanhol', 'Spanish', 'Español'], spa: ['Espanhol', 'Spanish', 'Español'],
    fr: ['Francês', 'French', 'Francés'], fra: ['Francês', 'French', 'Francés'], fre: ['Francês', 'French', 'Francés'],
    de: ['Alemão', 'German', 'Alemán'], deu: ['Alemão', 'German', 'Alemán'], ger: ['Alemão', 'German', 'Alemán'],
    it: ['Italiano', 'Italian', 'Italiano'], ita: ['Italiano', 'Italian', 'Italiano'],
    ja: ['Japonês', 'Japanese', 'Japonés'], jpn: ['Japonês', 'Japanese', 'Japonés'],
    ko: ['Coreano', 'Korean', 'Coreano'], kor: ['Coreano', 'Korean', 'Coreano'],
    zh: ['Chinês', 'Chinese', 'Chino'], zho: ['Chinês', 'Chinese', 'Chino'], chi: ['Chinês', 'Chinese', 'Chino'],
    ru: ['Russo', 'Russian', 'Ruso'], rus: ['Russo', 'Russian', 'Ruso'],
    ar: ['Árabe', 'Arabic', 'Árabe'], ara: ['Árabe', 'Arabic', 'Árabe'],
  };
  const value = names[key];
  return value ? value[current === 'pt-BR' ? 0 : current === 'en' ? 1 : 2] : code.toUpperCase();
}
