export type Lang = 'pt' | 'en' | 'es';

const TEXTS: Record<string, [string, string, string]> = {
  'app.title': ['Tarsio — Painel da Conta', 'Tarsio — Account Dashboard', 'Tarsio — Panel de Cuenta'],
  'app.subtitle': [
    'Gerencie suas TVs, listas IPTV, perfis e favoritos com criptografia de ponta a ponta no navegador.',
    'Manage your TVs, IPTV playlists, profiles, and favorites with end-to-end encryption in the browser.',
    'Administra tus TVs, listas IPTV, perfiles y favoritos con cifrado de extremo a extremo en el navegador.',
  ],
  'app.no_relay': [
    'Servidor não configurado neste build (VITE_RELAY_URL ausente).',
    'Server not configured in this build (VITE_RELAY_URL missing).',
    'Servidor no configurado en esta compilación (falta VITE_RELAY_URL).',
  ],
  'auth.signin': ['Entrar', 'Sign in', 'Iniciar sesión'],
  'auth.create': ['Criar conta', 'Create account', 'Crear cuenta'],
  'auth.recover': ['Recuperar pelo código', 'Recover with code', 'Recuperar con código'],
  'auth.username': ['Usuário', 'Username', 'Usuario'],
  'auth.password': ['Senha', 'Password', 'Contraseña'],
  'auth.password_confirm': ['Confirmar senha', 'Confirm password', 'Confirmar contraseña'],
  'auth.recovery_code': ['Código de recuperação (128 bits)', 'Recovery code (128-bit)', 'Código de recuperación (128 bits)'],
  'auth.rule_hint': [
    'Mínimo 12 caracteres ou frase de 4 palavras ou mais. Senhas comuns são recusadas.',
    'At least 12 characters or a passphrase of 4+ words. Common passwords are rejected.',
    'Mínimo 12 caracteres o una frase de 4 palabras o más. Se rechazan contraseñas comunes.',
  ],
  'auth.strength': ['Força: {0} ({1}/4)', 'Strength: {0} ({1}/4)', 'Seguridad: {0} ({1}/4)'],
  'auth.level_weak': ['Fraca', 'Weak', 'Débil'],
  'auth.level_fair': ['Razoável', 'Fair', 'Aceptable'],
  'auth.level_good': ['Boa', 'Good', 'Buena'],
  'auth.level_strong': ['Forte', 'Strong', 'Fuerte'],
  'auth.mismatch': ['As senhas não conferem.', 'Passwords do not match.', 'Las contraseñas no coinciden.'],
  'auth.invalid_cred': ['Usuário/senha incorretos ou conta inexistente.', 'Wrong username/password or account not found.', 'Usuario/contraseña incorrectos o la cuenta no existe.'],
  'auth.rate_limit': ['Limite de tentativas ou cota atingida. Aguarde antes de tentar novamente.', 'Rate limit or quota reached. Wait before trying again.', 'Límite de intentos o cuota alcanzada. Espera antes de reintentar.'],
  'auth.recovery_title': ['Guarde seu código de recuperação', 'Save your recovery code', 'Guarda tu código de recuperación'],
  'auth.recovery_warn': [
    'Anote este código ou escaneie o QR agora. Ele nunca é enviado ao servidor e é a única forma de recuperar sua conta se esquecer a senha.',
    'Write down this code or scan the QR now. It is never sent to the server and is the only way to recover your account if you forget your password.',
    'Anota este código o escanea el QR ahora. Nunca se envía al servidor y es la única forma de recuperar tu cuenta si olvidas la contraseña.',
  ],
  'auth.recovery_ack': ['Confirmo que anotei o código de recuperação', 'I confirm I wrote down the recovery code', 'Confirmo que anoté el código de recuperación'],
  'auth.enter_panel': ['Continuar para o painel', 'Continue to dashboard', 'Continuar al panel'],
  'nav.tvs': ['Minhas TVs', 'My TVs', 'Mis TVs'],
  'nav.transfer': ['Transferir entre TVs', 'Transfer between TVs', 'Transferir entre TVs'],
  'nav.broadcast': ['Enviar lista para TVs', 'Send playlist to TVs', 'Enviar lista a TVs'],
  'nav.account': ['Segurança e Dados', 'Security & Data', 'Seguridad y Datos'],
  'nav.lgpd': ['Privacidade (LGPD)', 'Privacy', 'Privacidad'],
  'nav.signout': ['Sair', 'Sign out', 'Cerrar sesión'],
  'tv.empty': ['Nenhuma TV registrada ainda. Cadastre ou entre na conta pela TV.', 'No TVs registered yet. Sign in from a TV first.', 'Aún no hay TVs registradas. Inicia sesión desde una TV primero.'],
  'tv.last_sync': ['Última sincronização', 'Last sync', 'Última sincronización'],
  'tv.never': ['Ainda não sincronizada', 'Not synced yet', 'Aún no sincronizada'],
  'tv.clock': ['Relógio lógico', 'Logical clock', 'Reloj lógico'],
  'tv.version': ['Versão no servidor', 'Server version', 'Versión en el servidor'],
  'tv.edit': ['Editar esta TV', 'Edit this TV', 'Editar esta TV'],
  'tv.history': ['Histórico (30 dias)', 'History (30 days)', 'Historial (30 días)'],
  'tv.remove': ['Remover TV', 'Remove TV', 'Eliminar TV'],
  'tv.remove_confirm': [
    'Remover "{0}" da conta? A gaveta cifrada será apagada e a TV deixará de sincronizar.',
    'Remove "{0}" from the account? Its encrypted drawer will be deleted and the TV will stop syncing.',
    '¿Eliminar "{0}" de la cuenta? Su cajón cifrado se borrará y la TV dejará de sincronizar.',
  ],
  'tv.create_drawer_first': ['TV registrada no índice, mas ainda sem envio inicial de gaveta.', 'TV is indexed but has not uploaded an initial drawer yet.', 'TV registrada en el índice, pero aún sin envío inicial de cajón.'],
  'edit.sources': ['Listas IPTV', 'IPTV Playlists', 'Listas IPTV'],
  'edit.add_source': ['Adicionar lista IPTV', 'Add IPTV playlist', 'Añadir lista IPTV'],
  'edit.source_name': ['Nome da lista', 'Playlist name', 'Nombre de la lista'],
  'edit.source_kind': ['Tipo', 'Type', 'Tipo'],
  'edit.source_url': ['URL', 'URL', 'URL'],
  'edit.source_user': ['Usuário Xtream', 'Xtream username', 'Usuario Xtream'],
  'edit.source_pass': ['Senha Xtream (cifrada na gaveta)', 'Xtream password (encrypted in drawer)', 'Contraseña Xtream (cifrada en el cajón)'],
  'edit.profiles': ['Perfis e Favoritos', 'Profiles & Favorites', 'Perfiles y Favoritos'],
  'edit.add_profile': ['Novo perfil', 'New profile', 'Nuevo perfil'],
  'edit.child': ['Infantil', 'Kids', 'Infantil'],
  'edit.save_drawer': ['Salvar alterações para a TV', 'Save changes for TV', 'Guardar cambios para la TV'],
  'edit.saved': ['Gaveta salva! A TV pedirá confirmação ao sincronizar.', 'Drawer saved! The TV will ask for confirmation on sync.', '¡Cajón guardado! La TV pedirá confirmación al sincronizar.'],
  'edit.delete': ['Excluir', 'Delete', 'Eliminar'],
  'edit.fav_count': ['{0} favoritos', '{0} favorites', '{0} favoritos'],
  'edit.fav_remove': ['Remover', 'Remove', 'Quitar'],
  'transfer.title': ['Transferir configuração entre TVs', 'Transfer configuration between TVs', 'Transferir configuración entre TVs'],
  'transfer.from': ['TV de origem', 'Source TV', 'TV de origen'],
  'transfer.to': ['TV de destino', 'Destination TV', 'TV de destino'],
  'transfer.scope': ['O que transferir', 'What to transfer', 'Qué transferir'],
  'transfer.full': ['Tudo (listas, ajustes, perfis e favoritos)', 'Everything (playlists, settings, profiles, favorites)', 'Todo (listas, ajustes, perfiles y favoritos)'],
  'transfer.sources': ['Apenas listas IPTV', 'IPTV playlists only', 'Solo listas IPTV'],
  'transfer.profiles': ['Apenas perfis', 'Profiles only', 'Solo perfiles'],
  'transfer.profile_favs': ['Favoritos de um perfil', 'Favorites of one profile', 'Favoritos de un perfil'],
  'transfer.profile_name': ['Nome do perfil', 'Profile name', 'Nombre del perfil'],
  'transfer.run': ['Aplicar transferência', 'Apply transfer', 'Aplicar transferencia'],
  'transfer.done': ['Transferência gravada na gaveta de destino.', 'Transfer written to destination drawer.', 'Transferencia guardada en el cajón de destino.'],
  'broadcast.title': ['Mandar uma lista IPTV para várias TVs', 'Send an IPTV playlist to multiple TVs', 'Enviar una lista IPTV a varias TVs'],
  'broadcast.targets': ['Escolha as TVs de destino', 'Select target TVs', 'Elige las TVs de destino'],
  'broadcast.run': ['Enviar lista selecionada', 'Send playlist', 'Enviar lista'],
  'broadcast.done': ['Lista enviada para {0} TV(s).', 'Playlist sent to {0} TV(s).', 'Lista enviada a {0} TV(s).'],
  'history.title': ['Versões anteriores (guardadas por 30 dias)', 'Previous versions (kept for 30 days)', 'Versiones anteriores (guardadas 30 días)'],
  'history.empty': ['Nenhuma versão anterior armazenada para esta TV.', 'No previous versions stored for this TV.', 'No hay versiones anteriores guardadas para esta TV.'],
  'history.restore': ['Restaurar esta versão', 'Restore this version', 'Restaurar esta versión'],
  'history.restored': ['Versão restaurada para a gaveta.', 'Version restored to drawer.', 'Versión restaurada en el cajón.'],
  'sec.change_pw': ['Trocar senha da conta', 'Change account password', 'Cambiar contraseña de la cuenta'],
  'sec.new_pw': ['Nova senha', 'New password', 'Nueva contraseña'],
  'sec.change_pw_btn': ['Reembrulhar chave e trocar senha', 'Re-wrap key & change password', 'Reenvolver clave y cambiar contraseña'],
  'sec.pw_changed': ['Senha trocada sem recifrar os dados.', 'Password changed without re-encrypting data.', 'Contraseña cambiada sin recifrar los datos.'],
  'sec.export': ['Baixar meus dados (JSON)', 'Download my data (JSON)', 'Descargar mis datos (JSON)'],
  'sec.delete_all': ['Apagar minha conta e todos os dados', 'Delete my account and all data', 'Eliminar mi cuenta y todos los datos'],
  'sec.delete_confirm': [
    'Tem certeza? Isso apaga permanentemente o envelope, todas as gavetas e o histórico no servidor. Não há como desfazer.',
    'Are you sure? This permanently deletes the envelope, all drawers, and version history on the server. This cannot be undone.',
    '¿Estás seguro? Esto elimina permanentemente el sobre, todos los cajones y el historial en el servidor. No se puede deshacer.',
  ],
  'sec.deleted': ['Conta e blobs apagados do servidor.', 'Account and blobs deleted from server.', 'Cuenta y blobs eliminados del servidor.'],
  'lgpd.title': ['Por que o servidor não guarda senhas nem dados legíveis', 'Why the server never stores passwords or readable data', 'Por qué el servidor no guarda contraseñas ni datos legibles'],
  'lgpd.body': [
    '1. O usuário e a senha nunca saem do aparelho: o navegador/TV usa o mesmo núcleo Rust em WebAssembly (Argon2id + HKDF) para derivar o endereço da conta, a chave de embrulho (KEK) e o token de escrita.\n2. O servidor guarda apenas blobs cifrados no aparelho (XChaCha20-Poly1305) em endereços opacos que não identificam ninguém. Ele não sabe o usuário, não tem a senha nem o hash dela, e não consegue ler o conteúdo — nem mesmo o mantenedor.\n3. Para autorizar regravação, o servidor guarda apenas o hash SHA-256 de um token derivado.\n4. Ele trata apenas o IP (via HMAC-SHA256 com sal rotativo por dia, apagado automaticamente na virada do dia) para limitar abusos e os blobs cifrados, apagados automaticamente após 180 dias sem uso (30 dias no histórico de versões) ou imediatamente quando você solicita aqui no painel.\n5. Perder a senha e também o código de recuperação significa perder os dados, porque ninguém tem a chave.\n6. Base legal (LGPD): execução de serviço solicitado pelo titular e legítimo interesse para prevenção a fraudes/abusos. Contato do controlador: abra um relato em GitHub Issues ou um Security Advisory privado no repositório do projeto.',
    '1. Your username and password never leave the device: the browser/TV runs the exact same Rust core compiled to WebAssembly (Argon2id + HKDF) to derive the account address, key-wrapping key (KEK), and write token.\n2. The server stores only device-encrypted blobs (XChaCha20-Poly1305) under non-identifying addresses. It does not know your username, stores neither your password nor a password hash, and cannot read any content — not even the maintainer.\n3. To authorize writes, the server stores only the SHA-256 hash of a derived token.\n4. It processes only an IP hash (HMAC-SHA256 rotated daily and deleted on day rollover) to prevent abuse, plus encrypted blobs — automatically purged after 180 days of inactivity (30 days for undo history) or immediately when you click Delete here.\n5. Losing both your password and your recovery code permanently loses your data, because nobody else holds the key.\n6. Controller contact & privacy requests: GitHub Issues or a private Security Advisory on the project repository.',
    '1. Tu usuario y contraseña nunca salen del dispositivo: el navegador y la TV usan el mismo núcleo Rust en WebAssembly (Argon2id + HKDF) para derivar la dirección de la cuenta, la clave envolvente (KEK) y el token de escritura.\n2. El servidor solo guarda blobs cifrados en el dispositivo (XChaCha20-Poly1305) en direcciones no identificables. No conoce tu usuario, no tiene tu contraseña ni su hash, y no puede leer el contenido — ni siquiera el mantenedor.\n3. Para autorizar escrituras, el servidor solo guarda el hash SHA-256 de un token derivado.\n4. Solo trata un hash de IP (HMAC-SHA256 rotado cada día y borrado al cambiar el día) para frenar abusos, junto con los blobs cifrados, borrados tras 180 días sin uso (30 días para el historial) o al pulsar Eliminar aquí.\n5. Perder tanto la contraseña como el código de recuperación significa perder los datos, porque nadie tiene la clave.\n6. Contacto del responsable: GitHub Issues o un Security Advisory privado en el repositorio del proyecto.',
  ],
};

let currentLang: Lang = 'pt';
const IDX: Record<Lang, 0 | 1 | 2> = { pt: 0, en: 1, es: 2 };

export function detectLang(): Lang {
  const saved = typeof localStorage !== 'undefined' ? localStorage.getItem('tarsio.painel.lang') : null;
  if (saved === 'pt' || saved === 'en' || saved === 'es') return saved;
  const nav = (typeof navigator !== 'undefined' ? navigator.language : 'pt').slice(0, 2).toLowerCase();
  if (nav === 'en' || nav === 'es') return nav;
  return 'pt';
}

export function setLang(lang: Lang): void {
  currentLang = lang;
  if (typeof localStorage !== 'undefined') {
    localStorage.setItem('tarsio.painel.lang', lang);
  }
}

export function getLang(): Lang {
  return currentLang;
}

export function t(key: string, ...args: (string | number)[]): string {
  const row = TEXTS[key];
  let out = row ? row[IDX[currentLang]] || row[0] : key;
  for (let i = 0; i < args.length; i++) {
    out = out.split('{' + i + '}').join(String(args[i]));
  }
  return out;
}
