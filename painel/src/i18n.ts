// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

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
  'account.conflict': ['Conflito ao salvar: a versão no servidor mudou.', 'Conflict while saving: server version changed.', 'Conflicto al guardar: la versión en el servidor cambió.'],
  'account.too_large': ['Os dados ultrapassam o limite permitido pelo servidor.', 'Data exceeds server size limit.', 'Los datos superan el límite del servidor.'],
  'account.storage_full': ['Capacidade de armazenamento do servidor esgotada no momento (507). Tente mais tarde.', 'Server storage limit reached right now (507). Please try again later.', 'Almacenamiento del servidor lleno en este momento (507). Inténtalo más tarde.'],
  'account.rollback': ['Versão antiga recusada (proteção contra rollback de relógio lógico).', 'Older clock version rejected (rollback protection).', 'Versión antigua rechazada (protección contra reversión de reloj lógico).'],
  'account.timeout': ['Tempo limite esgotado ao falar com o servidor.', 'Request timed out contacting the server.', 'Tiempo de espera agotado al contactar el servidor.'],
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
  'sec.rotate_rec': ['Código de recuperação', 'Recovery code', 'Código de recuperación'],
  'sec.rotate_rec_hint': ['Gera um novo código de 128 bits e invalida o anterior sem recifrar seus dados.', 'Generates a new 128-bit recovery code and invalidates the old one without re-encrypting your data.', 'Genera un nuevo código de 128 bits e invalida el anterior sin recifrar tus datos.'],
  'sec.rotate_rec_btn': ['Gerar novo código de recuperação', 'Generate new recovery code', 'Generar nuevo código de recuperación'],
  'sec.rec_rotated': ['Novo código de recuperação ativado.', 'New recovery code activated.', 'Nuevo código de recuperación activado.'],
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
    '1. O usuário e a senha (normalizada em NFC) nunca saem do aparelho: o navegador/TV usa o núcleo Rust em WebAssembly (Argon2id 32 MiB + HKDF-SHA256) para derivar o endereço da conta, a chave de embrulho (KEK) e o token de escrita.\n2. Ataque offline em caso de vazamento do banco: como endereço e token derivam do usuário e da senha, quem tiver o banco D1 completo em mãos pode testar pares usuário/senha offline. A defesa nesse caso é a política obrigatória de senha forte (12+ caracteres ou 4+ palavras, sem padrões repetidos ou previsíveis) e o custo do Argon2id.\n3. Conteúdo e metadados técnicos: nem mesmo o mantenedor lê suas listas ou perfis (blobs XChaCha20-Poly1305 com DEK aleatória), mas o D1 guarda metadados técnicos não cifrados: datas (updated_at, expires_at, replaced_at no histórico), tamanhos (bytes), versões/relógio lógico (version, logical_clock) e as gavetas registradas na conta.\n4. IP, logs e retenção: o Worker recebe o IP em claro na borda; o limitador por minuto o usa transitoriamente em memória; nos contadores diários do D1 vai só um HMAC-SHA256 (IPv4 ou /48 IPv6), apagado no dia seguinte (UTC). A Cloudflare pode ter logs próprios de rede/Worker. Contas inativas expiram em 180 dias (30 dias no histórico).\n5. Exclusão e Time Travel: ao apagar aqui no painel, a remoção é imediata no banco ativo, mas a Cloudflare pode manter cópias de recuperação (Time Travel do D1) por alguns dias.\n6. Chaves e perda definitiva: perder a senha e também o código de recuperação de 128 bits significa perder os dados para sempre.\n7. Base legal (LGPD) e contato: execução do serviço e legítimo interesse contra abusos. Contato do controlador via GitHub Issues ou Security Advisory privado no repositório do projeto.',
    '1. Your username and (NFC-normalized) password never leave the device: the browser/TV runs the Rust WebAssembly core (Argon2id 32 MiB + HKDF-SHA256) to derive the account address, key-wrapping key (KEK), and write token.\n2. Offline attack model: because address and token derive from (username, password), anyone holding a copy of the D1 database could test guesses offline. Mandatory strong passwords (12+ chars or 4+ words, rejecting repeated/predictable patterns) plus Argon2id defend against this.\n3. Encrypted data & technical metadata: not even the maintainer can read your playlists or profiles (XChaCha20-Poly1305 blobs), though D1 stores unencrypted technical metadata: timestamps (updated_at, expires_at, replaced_at in history), byte sizes (bytes), version/logical-clock numbers, and registered drawers per account.\n4. IP, logs, and retention: the Worker receives your clear IP at the edge; per-minute limiters hold it transiently in memory; daily D1 counters store only an HMAC-SHA256 (/48 for IPv6), purged on the next UTC day. Cloudflare may retain its own platform logs. Inactive data expires after 180 days (30 days for history).\n5. Active deletion & Time Travel: deletion is immediate in the active database, though Cloudflare may keep D1 Time Travel recovery copies for a few days.\n6. Permanent loss & contact: losing both your password and your 128-bit recovery code permanently loses your data. Controller contact & privacy requests: GitHub Issues or private Security Advisory on the project repository.',
    '1. Tu usuario y contraseña (normalizada en NFC) nunca salen del dispositivo: el navegador y la TV usan el núcleo Rust en WebAssembly (Argon2id 32 MiB + HKDF-SHA256) para derivar la dirección, la KEK y el token.\n2. Ataques offline: como dirección y token derivan del usuario y la contraseña, quien obtenga la base D1 completa podría probar combinaciones offline; la política obligatoria de contraseña fuerte y Argon2id son la defensa.\n3. Metadatos técnicos: ni el mantenedor lee tus listas ni perfiles (XChaCha20-Poly1305), pero D1 guarda fechas (updated_at, expires_at, replaced_at en historial), tamaños (bytes), versiones/reloj lógico y cajones registrados.\n4. IP, logs y retención: el Worker recibe la IP en claro en el borde; el limitador por minuto la usa transitoriamente; D1 solo guarda un HMAC-SHA256 diario (/48 en IPv6) borrado al día siguiente (UTC). Cloudflare puede tener logs propios. Caducidad: 180 días sin uso (30 días en historial).\n5. Borrado y Time Travel: la eliminación en el banco activo es inmediata, pero Cloudflare puede mantener copias de recuperación (Time Travel de D1) unos días.\n6. Claves y contacto: perder contraseña y código de 128 bits supone perder los datos. Contacto del responsable: GitHub Issues o Security Advisory privado en el repositorio.',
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
