// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

export type Lang = 'pt' | 'en' | 'es';

export const TEXTS: Record<string, [string, string, string]> = {
  'app.title': ['Tarsio — Sua conta', 'Tarsio — Your account', 'Tarsio — Tu cuenta'],
  'app.tagline': ['Painel da conta', 'Account dashboard', 'Panel de cuenta'],
  'app.no_relay': ['Este painel foi publicado sem o endereço do servidor. Não é possível entrar por aqui.', 'This dashboard was published without a server address, so signing in is not possible.', 'Este panel se publicó sin la dirección del servidor y no permite entrar.'],
  'app.loading': ['Abrindo o painel…', 'Opening the dashboard…', 'Abriendo el panel…'],
  'app.load_error': ['Não foi possível abrir o painel. Confira a internet e recarregue a página.', 'The dashboard could not be opened. Check your connection and reload the page.', 'No se pudo abrir el panel. Revisa la conexión y recarga la página.'],
  'app.restoring': ['Reabrindo sua conta…', 'Reopening your account…', 'Reabriendo tu cuenta…'],
  'app.lang': ['Idioma', 'Language', 'Idioma'],
  'app.notices': ['Avisos', 'Notices', 'Avisos'],
  'hero.title': ['Prepare as listas das suas TVs', 'Set up the playlists on your TVs', 'Prepara las listas de tus TVs'],
  'hero.text': ['Cadastre listas e perfis com o teclado do celular ou do computador. Cada TV recebe tudo na próxima sincronização.', 'Add playlists and profiles with your phone or computer keyboard. Each TV gets them on its next sync.', 'Añade listas y perfiles con el teclado del móvil u ordenador. Cada TV lo recibe en la próxima sincronización.'],
  'hero.encrypted': ['Seus dados são cifrados no navegador', 'Your data is encrypted in your browser', 'Tus datos se cifran en el navegador'],
  'auth.signin': ['Entrar', 'Sign in', 'Entrar'],
  'auth.create': ['Criar conta', 'Create account', 'Crear cuenta'],
  'auth.recover': ['Recuperar conta', 'Recover account', 'Recuperar cuenta'],
  'auth.recover_link': ['Esqueci a senha', 'Forgot password', 'Olvidé la contraseña'],
  'auth.recover_text': ['Informe o código de recuperação e escolha o usuário e a nova senha.', 'Enter your recovery code and choose the username and a new password.', 'Escribe el código de recuperación y elige el usuario y una contraseña nueva.'],
  'auth.back': ['Voltar para entrar', 'Back to sign in', 'Volver a entrar'],
  'auth.username': ['Usuário', 'Username', 'Usuario'],
  'auth.password': ['Senha', 'Password', 'Contraseña'],
  'auth.password_confirm': ['Repita a senha', 'Repeat password', 'Repite la contraseña'],
  'auth.recovery_code': ['Código de recuperação', 'Recovery code', 'Código de recuperación'],
  'auth.rule_hint': ['Use 12 caracteres ou mais, ou uma frase com 4 palavras. Senhas comuns são recusadas.', 'Use 12 characters or more, or a phrase of 4 words. Common passwords are rejected.', 'Usa 12 caracteres o más, o una frase de 4 palabras. Se rechazan las contraseñas comunes.'],
  'auth.strength': ['Força da senha: {0}', 'Password strength: {0}', 'Seguridad de la contraseña: {0}'],
  'auth.level_weak': ['fraca', 'weak', 'débil'],
  'auth.level_fair': ['razoável', 'fair', 'aceptable'],
  'auth.level_good': ['boa', 'good', 'buena'],
  'auth.level_strong': ['forte', 'strong', 'fuerte'],
  'auth.remember': ['Continuar conectado neste navegador', 'Keep me signed in on this browser', 'Mantener la sesión en este navegador'],
  'auth.remember_warn': ['Deixa de valer após 30 dias. Não use em computador compartilhado.', 'It stops being valid after 30 days. Do not use on a shared computer.', 'Deja de valer a los 30 días. No lo uses en un ordenador compartido.'],
  'auth.mismatch': ['As senhas não são iguais.', 'The passwords do not match.', 'Las contraseñas no coinciden.'],
  'auth.field_missing': ['Preencha este campo', 'Fill in this field', 'Completa este campo'],
  'auth.weak': ['Essa senha é fácil de adivinhar. Use 12 caracteres ou mais, ou uma frase com 4 palavras.', 'That password is easy to guess. Use 12 characters or more, or a phrase of 4 words.', 'Esa contraseña es fácil de adivinar. Usa 12 caracteres o más, o una frase de 4 palabras.'],
  'auth.invalid_cred': ['Usuário ou senha incorretos.', 'Wrong username or password.', 'Usuario o contraseña incorrectos.'],
  'auth.bad_code': ['Código de recuperação não reconhecido. Confira letra por letra.', 'Recovery code not recognised. Check it letter by letter.', 'Código de recuperación no reconocido. Revísalo letra por letra.'],
  'auth.rate_limit': ['Muitas tentativas. Espere um pouco e tente de novo.', 'Too many attempts. Wait a moment and try again.', 'Demasiados intentos. Espera un momento y vuelve a probar.'],
  'auth.session_ended': ['Sua sessão guardada não vale mais. Entre de novo.', 'Your saved session is no longer valid. Sign in again.', 'Tu sesión guardada ya no es válida. Vuelve a entrar.'],
  'auth.forget_failed': ['Não foi possível apagar a sessão guardada neste navegador. Apague os dados deste site nas configurações do navegador.', 'The session saved in this browser could not be erased. Clear this site\'s data in the browser settings.', 'No se pudo borrar la sesión guardada en este navegador. Borra los datos de este sitio en los ajustes del navegador.'],
  'auth.working_signin': ['Entrando…', 'Signing in…', 'Entrando…'],
  'auth.working_create': ['Criando sua conta…', 'Creating your account…', 'Creando tu cuenta…'],
  'auth.working_recover': ['Recuperando sua conta…', 'Recovering your account…', 'Recuperando tu cuenta…'],
  'recovery.title': ['Guarde seu código de recuperação', 'Save your recovery code', 'Guarda tu código de recuperación'],
  'recovery.warn': ['É a única forma de recuperar a conta se você esquecer a senha. Ele aparece só agora: guarde em um lugar seguro.', 'It is the only way back in if you forget your password. It is shown only now: keep it somewhere safe.', 'Es la única forma de recuperar la cuenta si olvidas la contraseña. Solo se muestra ahora: guárdalo en un lugar seguro.'],
  'recovery.copy': ['Copiar código', 'Copy code', 'Copiar código'],
  'recovery.copied': ['Código copiado. Ele fica na área de transferência até você copiar outra coisa.', 'Code copied. It stays on the clipboard until you copy something else.', 'Código copiado. Queda en el portapapeles hasta que copies otra cosa.'],
  'recovery.copy_failed': ['Não foi possível copiar. Anote o código ou baixe o arquivo.', 'Could not copy. Write the code down or download the file.', 'No se pudo copiar. Anota el código o descarga el archivo.'],
  'recovery.ack': ['Guardei o código de recuperação', 'I saved the recovery code', 'He guardado el código de recuperación'],
  'recovery.need_ack': ['Marque que guardou o código para continuar', 'Tick that you saved the code to continue', 'Marca que guardaste el código para continuar'],
  'recovery.download': ['Baixar arquivo', 'Download file', 'Descargar archivo'],
  'recovery.enter': ['Continuar', 'Continue', 'Continuar'],
  'nav.main': ['Navegação principal', 'Main navigation', 'Navegación principal'],
  'nav.tvs': ['TVs', 'TVs', 'TVs'],
  'nav.lists': ['Listas', 'Playlists', 'Listas'],
  'nav.profiles': ['Perfis', 'Profiles', 'Perfiles'],
  'nav.transfer': ['Transferir', 'Transfer', 'Transferir'],
  'nav.account': ['Conta', 'Account', 'Cuenta'],
  'nav.signout': ['Sair', 'Sign out', 'Salir'],
  'nav.privacy': ['Privacidade', 'Privacy', 'Privacidad'],
  'common.cancel': ['Cancelar', 'Cancel', 'Cancelar'],
  'common.edit': ['Editar', 'Edit', 'Editar'],
  'common.back': ['Voltar', 'Back', 'Volver'],
  'common.retry': ['Tentar de novo', 'Try again', 'Reintentar'],
  'common.delete': ['Excluir', 'Delete', 'Eliminar'],
  'common.tech': ['Detalhes técnicos', 'Technical details', 'Detalles técnicos'],
  'common.saving': ['Salvando…', 'Saving…', 'Guardando…'],
  'common.loading': ['Carregando…', 'Loading…', 'Cargando…'],
  'common.refresh': ['Atualizar', 'Refresh', 'Actualizar'],
  'common.updated': ['Dados atualizados.', 'Data refreshed.', 'Datos actualizados.'],
  'common.close': ['Fechar', 'Dismiss', 'Cerrar'],
  'common.tv': ['TV', 'TV', 'TV'],
  'tv.heading': ['Minhas TVs', 'My TVs', 'Mis TVs'],
  'tv.sub': ['Cada TV tem suas listas, perfis e favoritos', 'Each TV has its own playlists, profiles and favourites', 'Cada TV tiene sus listas, perfiles y favoritos'],
  'tv.refresh_failed': ['Não deu para atualizar as TVs. O que já estava salvo continua na conta.', 'Your TVs could not be refreshed. What was already saved stays in your account.', 'No se pudieron actualizar las TVs. Lo que ya estaba guardado sigue en la cuenta.'],
  'tv.add': ['Adicionar TV', 'Add TV', 'Añadir TV'],
  'tv.add_title': ['Como você chama essa TV?', 'What do you call this TV?', '¿Cómo se llama esta TV?'],
  'tv.add_hint': ['Você poderá cadastrar listas e perfis antes de ligar a TV.', 'You can add playlists and profiles before the TV is even on.', 'Podrás añadir listas y perfiles antes de encender la TV.'],
  'tv.name': ['Nome da TV', 'TV name', 'Nombre de la TV'],
  'tv.name_placeholder': ['Sala', 'Living room', 'Salón'],
  'tv.create': ['Adicionar', 'Add', 'Añadir'],
  'tv.name_required': ['Dê um nome para a TV.', 'Give the TV a name.', 'Ponle un nombre a la TV.'],
  'tv.name_taken': ['Já existe uma TV com esse nome.', 'There is already a TV with that name.', 'Ya existe una TV con ese nombre.'],
  'tv.added': ['"{0}" foi adicionada. Agora cadastre uma lista.', '"{0}" was added. Now add a playlist.', 'Se añadió "{0}". Ahora añade una lista.'],
  'tv.empty_title': ['Nenhuma TV ainda', 'No TVs yet', 'Aún no hay TVs'],
  'tv.empty': ['Adicione uma TV para preparar as listas, ou entre com esta conta no app da TV.', 'Add a TV to prepare its playlists, or sign in with this account on the TV app.', 'Añade una TV para preparar sus listas, o entra con esta cuenta en la app de la TV.'],
  'tv.waiting': ['Aguardando a TV', 'Waiting for the TV', 'Esperando la TV'],
  'tv.synced': ['Sincronizada {0}', 'Synced {0}', 'Sincronizada {0}'],
  'tv.updated': ['Atualizada em {0}', 'Updated {0}', 'Actualizada el {0}'],
  'tv.not_linked': ['Ainda não foi ligada a uma TV', 'Not linked to a TV yet', 'Aún no está vinculada a una TV'],
  'tv.counts_lists_one': ['1 lista', '1 playlist', '1 lista'],
  'tv.counts_lists': ['{0} listas', '{0} playlists', '{0} listas'],
  'tv.counts_profiles_one': ['1 perfil', '1 profile', '1 perfil'],
  'tv.counts_profiles': ['{0} perfis', '{0} profiles', '{0} perfiles'],
  'tv.steps_title': ['Na TV, faça assim:', 'On the TV:', 'En la TV:'],
  'tv.step1': ['Instale e abra o Tarsio.', 'Install and open Tarsio.', 'Instala y abre Tarsio.'],
  'tv.step2': ['Na primeira tela, escolha Entrar na Conta Tarsio. Se a TV já tem lista, vá em Configurações > Conta Tarsio. Entre nesta conta.', 'On the first screen, choose Sign in to Tarsio Account. If the TV already has a playlist, go to Settings > Tarsio Account. Sign in to this account.', 'En la primera pantalla, elige Entrar en la Cuenta Tarsio. Si la TV ya tiene una lista, ve a Ajustes > Cuenta Tarsio. Entra en esta cuenta.'],
  'tv.step3': ['Na lista de aparelhos, escolha "{0}" e confirme.', 'In the device list, choose "{0}" and confirm.', 'En la lista de dispositivos, elige "{0}" y confirma.'],
  'tv.manage_lists': ['Listas', 'Playlists', 'Listas'],
  'tv.manage_profiles': ['Perfis', 'Profiles', 'Perfiles'],
  'tv.history': ['Versões anteriores', 'Previous versions', 'Versiones anteriores'],
  'tv.remove': ['Remover TV', 'Remove TV', 'Quitar TV'],
  'tv.more': ['Mais', 'More', 'Más'],
  'tv.single': ['TV: {0}', 'TV: {0}', 'TV: {0}'],
  'tv.remove_confirm_title': ['Remover "{0}"?', 'Remove "{0}"?', '¿Quitar "{0}"?'],
  'tv.remove_confirm': ['As listas, perfis e favoritos guardados para esta TV serão apagados da conta e ela deixará de sincronizar.', 'The playlists, profiles and favourites saved for this TV will be deleted from the account and it will stop syncing.', 'Las listas, perfiles y favoritos guardados para esta TV se borrarán de la cuenta y dejará de sincronizar.'],
  'tv.removed': ['"{0}" foi removida.', '"{0}" was removed.', 'Se quitó "{0}".'],
  'tv.remove_partial': ['A TV saiu da conta, mas o conteúdo guardado dela não pôde ser apagado agora. A remoção será concluída na próxima vez que o painel carregar a conta.', 'The TV left the account, but its saved content could not be deleted right now. The removal will be completed the next time the dashboard loads the account.', 'La TV salió de la cuenta, pero su contenido guardado no se pudo borrar ahora. La eliminación se completará la próxima vez que el panel cargue la cuenta.'],
  'tv.choose': ['Escolha a TV', 'Choose the TV', 'Elige la TV'],
  'tv.unreadable': ['Não foi possível carregar o conteúdo desta TV agora. Toque em Atualizar antes de editar.', 'This TV\'s content could not be loaded right now. Tap Refresh before editing.', 'No se pudo cargar el contenido de esta TV. Pulsa Actualizar antes de editar.'],
  'tv.need_first': ['Adicione uma TV primeiro.', 'Add a TV first.', 'Primero añade una TV.'],
  'tv.tech_id': ['Identificador', 'Identifier', 'Identificador'],
  'tv.tech_version': ['Versão no servidor', 'Server version', 'Versión en el servidor'],
  'tv.tech_clock': ['Contador de alterações', 'Change counter', 'Contador de cambios'],
  'tv.tech_created': ['Criada em', 'Created', 'Creada el'],
  'list.heading': ['Listas', 'Playlists', 'Listas'],
  'list.sub': ['Listas de canais, filmes e séries desta TV', 'Channel, movie and series playlists for this TV', 'Listas de canales, películas y series de esta TV'],
  'list.empty_title': ['Nenhuma lista nesta TV', 'No playlists on this TV', 'No hay listas en esta TV'],
  'list.empty': ['Cadastre a primeira lista pelo formulário: um link M3U ou os dados Xtream do seu provedor.', 'Add the first one with the form: an M3U link or your provider\'s Xtream details.', 'Añade la primera con el formulario: un enlace M3U o los datos Xtream de tu proveedor.'],
  'list.add': ['Cadastrar lista', 'Add playlist', 'Añadir lista'],
  'list.kind': ['Tipo de lista', 'Playlist type', 'Tipo de lista'],
  'list.kind_m3u': ['Link M3U', 'M3U link', 'Enlace M3U'],
  'list.kind_xtream': ['Xtream', 'Xtream', 'Xtream'],
  'list.kind_file': ['Arquivo da TV', 'File on the TV', 'Archivo de la TV'],
  'list.name': ['Nome da lista', 'Playlist name', 'Nombre de la lista'],
  'list.name_placeholder': ['Canais de casa', 'Home channels', 'Canales de casa'],
  'list.url': ['Link da lista', 'Playlist link', 'Enlace de la lista'],
  'list.server': ['Endereço do servidor', 'Server address', 'Dirección del servidor'],
  'list.user': ['Usuário do provedor', 'Provider username', 'Usuario del proveedor'],
  'list.pass': ['Senha do provedor', 'Provider password', 'Contraseña del proveedor'],
  'list.pass_hint': ['Se deixar em branco, a TV pedirá a senha.', 'Leave empty and the TV will ask for it.', 'Si lo dejas vacío, la TV la pedirá.'],
  'list.also': ['Enviar também para', 'Also send to', 'Enviar también a'],
  'list.need_name': ['Dê um nome à lista', 'Give the playlist a name', 'Ponle un nombre a la lista'],
  'list.need_url': ['Informe o endereço', 'Enter the address', 'Escribe la dirección'],
  'list.bad_url': ['O endereço precisa começar com http:// ou https://', 'The address must start with http:// or https://', 'La dirección debe empezar por http:// o https://'],
  'list.saved': ['Lista cadastrada. A TV recebe na próxima sincronização.', 'Playlist saved. The TV gets it on its next sync.', 'Lista guardada. La TV la recibe en la próxima sincronización.'],
  'list.save': ['Salvar', 'Save', 'Guardar'],
  'list.edit_title': ['Editar lista: {0}', 'Edit playlist: {0}', 'Editar lista: {0}'],
  'list.updated': ['"{0}" foi atualizada. A TV recebe na próxima sincronização.', '"{0}" was updated. The TV gets it on its next sync.', '"{0}" se actualizó. La TV la recibe en la próxima sincronización.'],
  'list.kind_fixed': ['O tipo não muda, para não perder os favoritos. Para trocar, cadastre outra lista.', 'The type cannot change, so favourites are not lost. To switch, add a new playlist.', 'El tipo no cambia, para no perder los favoritos. Para cambiarlo, añade otra lista.'],
  'list.edit_only_here': ['Esta lista também está em: {0}. A mudança vale só para {1}.', 'This playlist is also on: {0}. The change applies only to {1}.', 'Esta lista también está en: {0}. El cambio vale solo para {1}.'],
  'list.pass_keep': ['Deixe em branco para manter a senha atual.', 'Leave blank to keep the current password.', 'Déjalo en blanco para mantener la contraseña actual.'],
  'list.need_user': ['Informe o usuário do provedor', 'Enter the provider username', 'Escribe el usuario del proveedor'],
  'list.need_new_pass': ['Ao trocar o servidor ou o usuário, informe a senha.', 'When you change the server or the username, enter the password.', 'Al cambiar el servidor o el usuario, escribe la contraseña.'],
  'list.url_masked': ['Os *** escondem a senha: escreva o endereço completo.', 'The *** hides the password: type the full address.', 'Los *** ocultan la contraseña: escribe la dirección completa.'],
  'list.file_note': ['Lista de arquivo: só muda na própria TV.', 'File playlist: it can only be changed on the TV.', 'Lista de archivo: solo se cambia en la propia TV.'],
  'list.pass_cleared': ['O servidor ou o usuário mudou em outro lugar: digite a senha de novo.', 'The server or username changed elsewhere: type the password again.', 'El servidor o el usuario cambió en otro lugar: escribe la contraseña de nuevo.'],
  'list.gone': ['A lista "{0}" foi excluída em outro lugar. O que você digitou nela não foi salvo.', 'The playlist "{0}" was deleted elsewhere. What you typed was not saved.', 'La lista "{0}" se eliminó en otro lugar. Lo que escribiste no se guardó.'],
  'list.discard_title': ['Descartar as mudanças?', 'Discard changes?', '¿Descartar los cambios?'],
  'list.discard_body': ['O que você mudou em "{0}" ainda não foi salvo.', 'Your changes to "{0}" are not saved yet.', 'Lo que cambiaste en "{0}" aún no se guardó.'],
  'list.discard': ['Descartar', 'Discard', 'Descartar'],
  'list.other_provider': ['Para trocar de provedor, cadastre outra lista.', 'To switch providers, add a new playlist.', 'Para cambiar de proveedor, añade otra lista.'],
  'list.sent': ['Lista enviada para {0} TVs. Elas recebem na próxima sincronização.', 'Playlist sent to {0} TVs. They get it on their next sync.', 'Lista enviada a {0} TVs. La reciben en la próxima sincronización.'],
  'list.partial': ['A lista chegou a: {0}. Não chegou a: {1} ({2}) Tente de novo: ela não é duplicada.', 'The playlist reached: {0}. It did not reach: {1} ({2}) Try again: it will not be duplicated.', 'La lista llegó a: {0}. No llegó a: {1} ({2}) Vuelve a intentarlo: no se duplica.'],
  'list.failed': ['A lista não chegou a: {0} ({1}) Tente de novo.', 'The playlist did not reach: {0} ({1}) Try again.', 'La lista no llegó a: {0} ({1}) Vuelve a intentarlo.'],
  'list.delete_title': ['Excluir a lista "{0}"?', 'Delete the playlist "{0}"?', '¿Eliminar la lista "{0}"?'],
  'list.delete_body': ['A TV vai pedir confirmação para apagar. A lista continua no seu provedor.', 'The TV will ask for confirmation before deleting it. The playlist stays with your provider.', 'La TV pedirá confirmación antes de eliminarla. La lista sigue en tu proveedor.'],
  'list.delete_body_new': ['Ela sai da conta antes de chegar à TV. A lista continua no seu provedor.', 'It is removed from the account before reaching the TV. It stays with your provider.', 'Se quita de la cuenta antes de llegar a la TV. Sigue en tu proveedor.'],
  'transfer.skipped': ['Ficou de fora o que foi apagado na TV de destino: {0}.', 'Left out because it was deleted on the destination TV: {0}.', 'Quedó fuera lo que se eliminó en la TV de destino: {0}.'],
  'del.waiting': ['Aguardando a TV apagar', 'Waiting for the TV to delete', 'Esperando que la TV elimine'],
  'del.undo': ['Desfazer', 'Undo', 'Deshacer'],
  'del.undone': ['Exclusão desfeita.', 'Deletion undone.', 'Eliminación deshecha.'],
  'list.delete_label': ['Excluir a lista {0}', 'Delete playlist {0}', 'Eliminar la lista {0}'],
  'list.deleted': ['Lista excluída.', 'Playlist deleted.', 'Lista eliminada.'],
  'profile.heading': ['Perfis', 'Profiles', 'Perfiles'],
  'profile.sub': ['Quem assiste nesta TV, e os favoritos de cada um', 'Who watches on this TV, and their favourites', 'Quién ve esta TV y los favoritos de cada uno'],
  'profile.empty_title': ['Nenhum perfil preparado', 'No profiles yet', 'No hay perfiles'],
  'profile.empty': ['Sem perfis aqui, a TV mantém os que já tem. Adicione um para criar antes.', 'With none here, the TV keeps the ones it has. Add one to create it in advance.', 'Sin perfiles aquí, la TV conserva los que tiene. Añade uno para crearlo antes.'],
  'profile.add': ['Adicionar perfil', 'Add profile', 'Añadir perfil'],
  'profile.name': ['Nome do perfil', 'Profile name', 'Nombre del perfil'],
  'profile.kids': ['Perfil infantil', 'Kids profile', 'Perfil infantil'],
  'profile.added': ['Perfil criado.', 'Profile created.', 'Perfil creado.'],
  'profile.saved': ['Perfil atualizado. A TV recebe na próxima sincronização.', 'Profile updated. The TV gets it on its next sync.', 'Perfil actualizado. La TV lo recibe en la próxima sincronización.'],
  'profile.need_name': ['Escreva o nome do perfil', 'Type the profile name', 'Escribe el nombre del perfil'],
  'profile.exists': ['Já existe um perfil com esse nome.', 'There is already a profile with that name.', 'Ya existe un perfil con ese nombre.'],
  'profile.delete_title': ['Excluir o perfil "{0}"?', 'Delete the profile "{0}"?', '¿Eliminar el perfil "{0}"?'],
  'profile.delete_body': ['A TV vai pedir confirmação para apagar o perfil e os favoritos dele.', 'The TV will ask for confirmation before deleting the profile and its favourites.', 'La TV pedirá confirmación antes de eliminar el perfil y sus favoritos.'],
  'profile.delete_body_new': ['O perfil e os favoritos dele saem da conta antes de chegar à TV.', 'The profile and its favourites are removed from the account before reaching the TV.', 'El perfil y sus favoritos se quitan de la cuenta antes de llegar a la TV.'],
  'profile.deleted': ['Perfil excluído.', 'Profile deleted.', 'Perfil eliminado.'],
  'profile.favorites_one': ['1 favorito', '1 favourite', '1 favorito'],
  'profile.favorites': ['{0} favoritos', '{0} favourites', '{0} favoritos'],
  'profile.no_favorites': ['Favoritos são marcados na TV. Para levá-los a outra TV, use Transferir.', 'Favourites are picked on the TV. To copy them to another TV, use Transfer.', 'Los favoritos se marcan en la TV. Para copiarlos a otra, usa Transferir.'],
  'profile.favorites_warn': ['Se a TV já tiver um perfil com o mesmo nome e este for novo, os favoritos dela são mantidos.', 'If the TV already has a profile with the same name and this one is new, the TV keeps its favourites.', 'Si la TV ya tiene un perfil con el mismo nombre y este es nuevo, la TV conserva sus favoritos.'],
  'profile.fav_remove': ['Remover dos favoritos: {0}', 'Remove from favourites: {0}', 'Quitar de favoritos: {0}'],
  'profile.fav_removed': ['"{0}" saiu dos favoritos', '"{0}" was removed from favourites', '"{0}" salió de favoritos'],
  'profile.fav_live': ['Canal', 'Channel', 'Canal'],
  'profile.fav_movie': ['Filme', 'Movie', 'Película'],
  'profile.fav_series': ['Série', 'Series', 'Serie'],
  'profile.fav_item': ['Item', 'Item', 'Elemento'],
  'transfer.heading': ['Transferir entre TVs', 'Transfer between TVs', 'Transferir entre TVs'],
  'transfer.sub': ['Copie listas, perfis e favoritos de uma TV para outra', 'Copy playlists, profiles and favourites from one TV to another', 'Copia listas, perfiles y favoritos de una TV a otra'],
  'transfer.need_two_title': ['São necessárias duas TVs', 'Two TVs are needed', 'Hacen falta dos TVs'],
  'transfer.need_two': ['Adicione outra TV para copiar o conteúdo entre elas.', 'Add another TV to copy content between them.', 'Añade otra TV para copiar contenido entre ellas.'],
  'transfer.no_source': ['Nenhuma TV tem conteúdo para copiar ainda. Cadastre uma lista primeiro.', 'No TV has content to copy yet. Add a playlist first.', 'Ninguna TV tiene contenido que copiar. Añade primero una lista.'],
  'transfer.from': ['De', 'From', 'De'],
  'transfer.to': ['Para', 'To', 'A'],
  'transfer.scope': ['O que copiar', 'What to copy', 'Qué copiar'],
  'transfer.full': ['Tudo', 'Everything', 'Todo'],
  'transfer.full_hint': ['Substitui listas, ajustes, perfis e favoritos do destino.', 'Replaces the destination\'s playlists, settings, profiles and favourites.', 'Sustituye listas, ajustes, perfiles y favoritos del destino.'],
  'transfer.sources': ['Só as listas', 'Playlists only', 'Solo las listas'],
  'transfer.sources_hint': ['Acrescenta as listas às que o destino já tem.', 'Adds the playlists to the ones the destination has.', 'Añade las listas a las que ya tiene el destino.'],
  'transfer.profiles': ['Só os perfis', 'Profiles only', 'Solo los perfiles'],
  'transfer.profiles_hint': ['Substitui os perfis do destino.', 'Replaces the destination\'s profiles.', 'Sustituye los perfiles del destino.'],
  'transfer.profile_favs': ['Favoritos de um perfil', 'One profile\'s favourites', 'Favoritos de un perfil'],
  'transfer.profile_favs_hint': ['Substitui os favoritos do perfil de mesmo nome.', 'Replaces the favourites of the profile with the same name.', 'Sustituye los favoritos del perfil del mismo nombre.'],
  'transfer.profile_name': ['Perfil', 'Profile', 'Perfil'],
  'transfer.no_profile': ['A TV de origem não tem perfis.', 'The source TV has no profiles.', 'La TV de origen no tiene perfiles.'],
  'transfer.run': ['Copiar', 'Copy', 'Copiar'],
  'transfer.same': ['Escolha duas TVs diferentes.', 'Choose two different TVs.', 'Elige dos TVs distintas.'],
  'transfer.confirm_title': ['Copiar de "{0}" para "{1}"?', 'Copy from "{0}" to "{1}"?', '¿Copiar de "{0}" a "{1}"?'],
  'transfer.done': ['Copiado. A TV de destino pedirá confirmação ao sincronizar.', 'Copied. The destination TV will ask for confirmation when it syncs.', 'Copiado. La TV de destino pedirá confirmación al sincronizar.'],
  'history.heading': ['Versões anteriores de "{0}"', 'Previous versions of "{0}"', 'Versiones anteriores de "{0}"'],
  'history.sub': ['Cada alteração guarda a versão anterior por 30 dias', 'Each change keeps the previous version for 30 days', 'Cada cambio conserva la versión anterior 30 días'],
  'history.empty_title': ['Nenhuma versão anterior', 'No previous versions', 'No hay versiones anteriores'],
  'history.empty': ['Quando algo mudar nesta TV, a versão antiga aparecerá aqui.', 'When something changes on this TV, the old version will show up here.', 'Cuando algo cambie en esta TV, la versión antigua aparecerá aquí.'],
  'history.item': ['Versão de {0}', 'Version from {0}', 'Versión del {0}'],
  'history.has': ['Nesta versão: {0}', 'In this version: {0}', 'En esta versión: {0}'],
  'history.now': ['Agora: {0}', 'Now: {0}', 'Ahora: {0}'],
  'history.restore': ['Restaurar', 'Restore', 'Restaurar'],
  'history.restore_title': ['Restaurar a versão de {0}?', 'Restore the version from {0}?', '¿Restaurar la versión del {0}?'],
  'history.restore_body': ['O conteúdo atual desta TV será trocado por ela. A versão atual continua guardada aqui.', 'This TV\'s current content is replaced by it. The current version stays available here.', 'El contenido actual de la TV se sustituye por ella. La versión actual queda guardada aquí.'],
  'history.restored': ['Versão restaurada.', 'Version restored.', 'Versión restaurada.'],
  'account.heading': ['Conta', 'Account', 'Cuenta'],
  'account.signed_as': ['Conectado como {0}', 'Signed in as {0}', 'Conectado como {0}'],
  'account.change_pw': ['Trocar senha', 'Change password', 'Cambiar contraseña'],
  'account.new_pw': ['Nova senha', 'New password', 'Nueva contraseña'],
  'account.change_pw_btn': ['Trocar senha', 'Change password', 'Cambiar contraseña'],
  'account.pw_changed': ['Senha trocada. Nas TVs, entre de novo com a nova senha.', 'Password changed. Sign in again on your TVs with the new one.', 'Contraseña cambiada. Vuelve a entrar en tus TVs con la nueva.'],
  'account.pw_changed_forget_failed': ['A senha foi trocada. Falta apagar a sessão guardada neste navegador, que não pôde ser removida: ela já não abre a conta, mas apague os dados deste site nas configurações do navegador. Nas TVs, entre de novo com a nova senha.', 'The password was changed. The session saved in this browser could not be removed: it no longer opens the account, but clear this site\'s data in the browser settings. Sign in again on your TVs with the new password.', 'La contraseña se cambió. La sesión guardada en este navegador no se pudo borrar: ya no abre la cuenta, pero borra los datos de este sitio en los ajustes del navegador. Vuelve a entrar en tus TVs con la nueva contraseña.'],
  'account.rotate': ['Código de recuperação', 'Recovery code', 'Código de recuperación'],
  'account.rotate_hint': ['Gere um novo código se perdeu o atual. O antigo deixa de valer.', 'Generate a new code if you lost the current one. The old one stops working.', 'Genera uno nuevo si perdiste el actual. El antiguo deja de valer.'],
  'account.rotate_btn': ['Gerar novo código', 'Generate new code', 'Generar código nuevo'],
  'account.rotate_title': ['Gerar um novo código de recuperação?', 'Generate a new recovery code?', '¿Generar un código de recuperación nuevo?'],
  'account.rotate_body': ['O código que você anotou deixa de funcionar.', 'The code you wrote down will stop working.', 'El código que anotaste dejará de funcionar.'],
  'account.rec_rotated': ['Novo código ativado.', 'New code activated.', 'Nuevo código activado.'],
  'account.data': ['Seus dados', 'Your data', 'Tus datos'],
  'account.export_hint': ['O arquivo contém suas listas e senhas de provedor sem cifra. Guarde com cuidado.', 'The file contains your playlists and provider passwords unencrypted. Keep it safe.', 'El archivo contiene tus listas y contraseñas de proveedor sin cifrar. Guárdalo bien.'],
  'account.export': ['Baixar meus dados', 'Download my data', 'Descargar mis datos'],
  'account.danger': ['Apagar a conta', 'Delete account', 'Eliminar cuenta'],
  'account.delete_hint': ['Remove do servidor a conta, todas as TVs e as versões anteriores.', 'Removes the account, every TV and all previous versions from the server.', 'Elimina del servidor la cuenta, todas las TVs y las versiones anteriores.'],
  'account.delete_all': ['Apagar minha conta', 'Delete my account', 'Eliminar mi cuenta'],
  'account.delete_title': ['Apagar a conta e todos os dados?', 'Delete the account and all data?', '¿Eliminar la cuenta y todos los datos?'],
  'account.delete_confirm': ['Não há como desfazer. As TVs deixam de sincronizar; o que já está nelas continua lá.', 'This cannot be undone. TVs stop syncing; what is already on them stays there.', 'No se puede deshacer. Las TVs dejan de sincronizar; lo que ya tienen se queda.'],
  'account.deleted': ['Conta apagada.', 'Account deleted.', 'Cuenta eliminada.'],
  'account.conflict': ['Os dados mudaram em outro lugar. Atualizamos a tela: confira e tente de novo.', 'The data changed somewhere else. We refreshed the screen: check and try again.', 'Los datos cambiaron en otro sitio. Actualizamos la pantalla: revisa y vuelve a probar.'],
  'account.conflict_stale': ['Os dados mudaram em outro lugar e não foi possível recarregar. Nada foi gravado: toque em Atualizar.', 'The data changed somewhere else and could not be reloaded. Nothing was saved: tap Refresh.', 'Los datos cambiaron en otro sitio y no se pudieron recargar. No se guardó nada: pulsa Actualizar.'],
  'account.too_large': ['Há conteúdo demais para uma TV. Apague alguma lista ou favoritos.', 'There is too much content for one TV. Delete some playlists or favourites.', 'Hay demasiado contenido para una TV. Borra alguna lista o favoritos.'],
  'account.storage_full': ['O servidor está sem espaço no momento. Tente mais tarde.', 'The server is out of space right now. Try again later.', 'El servidor no tiene espacio ahora mismo. Prueba más tarde.'],
  'account.rollback': ['O servidor devolveu uma versão mais antiga do que a já vista neste navegador. Por segurança, ela não foi aberta.', 'The server returned an older version than this browser has seen. For safety, it was not opened.', 'El servidor devolvió una versión más antigua que la ya vista en este navegador. Por seguridad no se abrió.'],
  'account.timeout': ['O servidor demorou demais. Tente de novo.', 'The server took too long. Try again.', 'El servidor tardó demasiado. Vuelve a probar.'],
  'err.offline': ['Sem conexão com o servidor. Confira a internet e tente de novo.', 'No connection to the server. Check your internet and try again.', 'Sin conexión con el servidor. Revisa internet y vuelve a probar.'],
  'err.generic': ['Algo deu errado. Tente de novo; o que já estava salvo continua na conta.', 'Something went wrong. Try again; what was already saved stays in your account.', 'Algo salió mal. Inténtalo de nuevo; lo que ya estaba guardado sigue en la cuenta.'],
  'privacy.title': ['Privacidade', 'Privacy', 'Privacidad'],
  'privacy.p1': ['Sua senha nunca sai deste aparelho. Listas, perfis e favoritos são cifrados no navegador antes de ir para o servidor, e nem quem mantém o servidor consegue lê-los.', 'Your password never leaves this device. Playlists, profiles and favourites are encrypted in the browser before they reach the server, and not even whoever runs the server can read them.', 'Tu contraseña nunca sale de este dispositivo. Listas, perfiles y favoritos se cifran en el navegador antes de llegar al servidor, y ni quien lo mantiene puede leerlos.'],
  'privacy.p2': ['O servidor guarda dados técnicos sem cifra, como datas e tamanhos, e apaga contas sem uso depois de 180 dias. Se você perder a senha e o código de recuperação, não há como recuperar.', 'The server keeps some technical data unencrypted, such as dates and sizes, and deletes unused accounts after 180 days. If you lose both your password and recovery code, the data cannot be recovered.', 'El servidor guarda sin cifrar datos técnicos, como fechas y tamaños, y borra las cuentas sin uso a los 180 días. Si pierdes la contraseña y el código de recuperación, no hay forma de recuperarlos.'],
  'privacy.p3': ['Com "Continuar conectado", este navegador guarda o necessário para reabrir a conta (nunca a senha), cifrado com uma chave que não pode ser exportada. O registro deixa de valer após 30 dias e é apagado quando o painel é aberto depois disso, ou enquanto está aberto. Quem usar este navegador nesse período entra na conta. Sair ou trocar a senha apaga o registro.', 'With "Keep me signed in", this browser stores what is needed to reopen the account (never the password), encrypted with a key that cannot be exported. The record stops being valid after 30 days and is erased when the dashboard is opened after that, or while it is open. Anyone using this browser in that period gets into the account. Signing out or changing the password erases it.', 'Con "Mantener la sesión", este navegador guarda lo necesario para reabrir la cuenta (nunca la contraseña), cifrado con una clave no exportable. El registro deja de valer a los 30 días y se borra al abrir el panel después, o mientras está abierto. Quien use este navegador en ese periodo entra en la cuenta. Salir o cambiar la contraseña lo borra.'],
  'privacy.undo': ['Ao excluir uma lista ou um perfil, a conta guarda por até 90 dias, dentro dos dados cifrados da TV, uma cópia para "Desfazer". A cópia de uma lista pode conter o usuário e a senha dela.', 'When you delete a playlist or a profile, the account keeps a copy for "Undo" for up to 90 days, inside the TV\'s encrypted data. A playlist copy may include its username and password.', 'Al eliminar una lista o un perfil, la cuenta conserva hasta 90 días, dentro de los datos cifrados de la TV, una copia para "Deshacer". La copia de una lista puede incluir su usuario y contraseña.'],
  'privacy.details': [
    '1. O usuário e a senha (normalizada em NFC) nunca saem do aparelho: o navegador/TV usa o núcleo Rust em WebAssembly (Argon2id 32 MiB + HKDF-SHA256) para derivar o endereço da conta, a chave de embrulho (KEK) e o token de escrita.\n2. Ataque offline em caso de vazamento do banco: como endereço e token derivam do usuário e da senha, quem tiver o banco D1 completo em mãos pode testar pares usuário/senha offline. A defesa nesse caso é a política obrigatória de senha forte (12+ caracteres ou 4+ palavras, sem padrões repetidos ou previsíveis) e o custo do Argon2id.\n3. Conteúdo e metadados técnicos: nem mesmo o mantenedor lê suas listas ou perfis (blobs XChaCha20-Poly1305 com DEK aleatória), mas o D1 guarda metadados técnicos não cifrados: datas (updated_at, expires_at, replaced_at no histórico), tamanhos (bytes), versões/relógio lógico (version, logical_clock) e as gavetas registradas na conta.\n4. IP, logs e retenção: o Worker recebe o IP em claro na borda; o limitador por minuto o usa transitoriamente em memória; nos contadores diários do D1 vai só um HMAC-SHA256 (IPv4 ou /48 IPv6), apagado no dia seguinte (UTC). A Cloudflare pode ter logs próprios de rede/Worker. Contas inativas expiram em 180 dias (30 dias no histórico).\n5. Exclusão e Time Travel: ao apagar aqui no painel, a remoção é imediata no banco ativo, mas a Cloudflare pode manter cópias de recuperação (Time Travel do D1) por alguns dias.\n6. Chaves e perda definitiva: perder a senha e também o código de recuperação de 128 bits significa perder os dados para sempre.\n7. Base legal (LGPD) e contato: execução do serviço e legítimo interesse contra abusos. Contato do controlador via GitHub Issues ou Security Advisory privado no repositório do projeto.',
    '1. Your username and (NFC-normalized) password never leave the device: the browser/TV runs the Rust WebAssembly core (Argon2id 32 MiB + HKDF-SHA256) to derive the account address, key-wrapping key (KEK), and write token.\n2. Offline attack model: because address and token derive from (username, password), anyone holding a copy of the D1 database could test guesses offline. Mandatory strong passwords (12+ chars or 4+ words, rejecting repeated/predictable patterns) plus Argon2id defend against this.\n3. Encrypted data & technical metadata: not even the maintainer can read your playlists or profiles (XChaCha20-Poly1305 blobs), though D1 stores unencrypted technical metadata: timestamps (updated_at, expires_at, replaced_at in history), byte sizes (bytes), version/logical-clock numbers, and registered drawers per account.\n4. IP, logs, and retention: the Worker receives your clear IP at the edge; per-minute limiters hold it transiently in memory; daily D1 counters store only an HMAC-SHA256 (/48 for IPv6), purged on the next UTC day. Cloudflare may retain its own platform logs. Inactive data expires after 180 days (30 days for history).\n5. Active deletion & Time Travel: deletion is immediate in the active database, though Cloudflare may keep D1 Time Travel recovery copies for a few days.\n6. Permanent loss & contact: losing both your password and your 128-bit recovery code permanently loses your data. Controller contact & privacy requests: GitHub Issues or private Security Advisory on the project repository.',
    '1. Tu usuario y contraseña (normalizada en NFC) nunca salen del dispositivo: el navegador y la TV usan el núcleo Rust en WebAssembly (Argon2id 32 MiB + HKDF-SHA256) para derivar la dirección, la KEK y el token.\n2. Ataques offline: como dirección y token derivan del usuario y la contraseña, quien obtenga la base D1 completa podría probar combinaciones offline; la política obligatoria de contraseña fuerte y Argon2id son la defensa.\n3. Metadatos técnicos: ni el mantenedor lee tus listas ni perfiles (XChaCha20-Poly1305), pero D1 guarda fechas (updated_at, expires_at, replaced_at en historial), tamaños (bytes), versiones/reloj lógico y cajones registrados.\n4. IP, logs y retención: el Worker recibe la IP en claro en el borde; el limitador por minuto la usa transitoriamente; D1 solo guarda un HMAC-SHA256 diario (/48 en IPv6) borrado al día siguiente (UTC). Cloudflare puede tener logs propios. Caducidad: 180 días sin uso (30 días en historial).\n5. Borrado y Time Travel: la eliminación en el banco activo es inmediata, pero Cloudflare puede mantener copias de recuperación (Time Travel de D1) unos días.\n6. Claves y contacto: perder contraseña y código de 128 bits supone perder los datos. Contacto del responsable: GitHub Issues o Security Advisory privado en el repositorio.',
  ],
};

/** Escolha explícita da pessoa; a detecção automática nunca é gravada. */
const CHOICE_KEY = 'tarsio.painel.lang.choice';
const IDX: Record<Lang, 0 | 1 | 2> = { pt: 0, en: 1, es: 2 };
export const HTML_LANG: Record<Lang, string> = { pt: 'pt-BR', en: 'en', es: 'es' };

let currentLang: Lang = 'en';

function storage(): Storage | null {
  try {
    return typeof localStorage === 'undefined' ? null : localStorage;
  } catch {
    return null;
  }
}

/** Escolha salva; senão o primeiro idioma conhecido do navegador; senão inglês. */
export function detectLang(): Lang {
  const saved = storage()?.getItem(CHOICE_KEY);
  if (saved === 'pt' || saved === 'en' || saved === 'es') return saved;
  const nav = typeof navigator === 'undefined' ? undefined : navigator;
  const list = nav?.languages?.length ? nav.languages : nav?.language ? [nav.language] : [];
  for (const tag of list) {
    const primary = tag.toLowerCase().split('-')[0];
    if (primary === 'pt' || primary === 'es' || primary === 'en') return primary;
  }
  return 'en';
}

export function setLang(lang: Lang): void {
  currentLang = lang;
  if (typeof document !== 'undefined' && document.documentElement) document.documentElement.lang = HTML_LANG[lang];
}

/** Troca feita pela pessoa: vale nas próximas visitas. */
export function chooseLang(lang: Lang): void {
  setLang(lang);
  storage()?.setItem(CHOICE_KEY, lang);
}

export function getLang(): Lang {
  return currentLang;
}

export function hasText(key: string): boolean {
  return Object.prototype.hasOwnProperty.call(TEXTS, key);
}

export function t(key: string, ...args: (string | number)[]): string {
  const row = TEXTS[key];
  let outText = row ? row[IDX[currentLang]] || row[0] : key;
  for (let i = 0; i < args.length; i++) {
    outText = outText.split('{' + i + '}').join(String(args[i]));
  }
  return outText;
}
