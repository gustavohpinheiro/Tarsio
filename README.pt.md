# Tarsio

Português | [English](README.md) | [Español](README.es.md)

**Um player IPTV livre, open-source e local-first para Samsung TVs (Tizen), Android TV, celulares e tablets.**

[![Licença: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)
![Núcleo](https://img.shields.io/badge/core-Rust-orange.svg)
![Plataformas](https://img.shields.io/badge/platforms-Tizen%20%7C%20Android%20TV%20%7C%20Android-lightgrey.svg)

O Tarsio reproduz as listas M3U / Xtream e os guias XMLTV **que você já possui**. Por padrão tudo fica apenas no seu aparelho, rápido mesmo em listas grandes e TVs antigas de 1 GB, com toda a lógica compartilhada em um único núcleo Rust (WebAssembly na web/Tizen/painel e UniFFI no Android).

> **Isenção de responsabilidade — Reprodutor neutro:**
> - O Tarsio é apenas um reprodutor: ele **não** fornece, hospeda, vende, indexa nem recomenda canais, listas ou conteúdo.
> - **Não** tem vínculo com nenhum provedor de IPTV.
> - Use apenas fontes e listas às quais você tenha direito legal de acesso.
> - **Não** contorna DRM nem mecanismos de proteção contra cópia.
> - A gravação opcional vem **desligada por padrão** e é usada **por sua conta e risco**; gravar transmissões pode ser proibido pela lei do seu país e pelos termos do seu provedor.
> - Fornecido **SEM GARANTIA**, nos termos das seções 15 e 16 da [GNU GPL v3.0 ou posterior](LICENSE).
> - Todas as marcas citadas (Samsung, Tizen, Android, Android TV, Google Cast/Chromecast, TMDB, IMDb) pertencem aos respectivos titulares, sem endosso nem afiliação.

<p align="center">
  <img src="docs/images/home.webp" alt="Tela inicial com continuar assistindo e recomendações" width="860">
</p>

| Filmes | Detalhes do filme |
| --- | --- |
| ![Filmes](docs/images/movies.webp) | ![Detalhes do filme](docs/images/movie-detail.webp) |
| **Guia de TV ao vivo** | **Perfis** |
| ![Guia de TV ao vivo](docs/images/guide.webp) | ![Perfis](docs/images/profiles.webp) |
| **Séries** | **Modo anônimo** |
| ![Séries](docs/images/series-detail.webp) | ![Modo anônimo](docs/images/anonymous.webp) |
| **Gravações** | **Conta Tarsio (várias TVs)** |
| ![Gravações](docs/images/recordings.webp) | ![Conta Tarsio (várias TVs)](docs/images/account.webp) |

As capturas estão em inglês e usam a [lista de demonstração livre](apps/tizen_web/demo/CREDITS.md); todos os pôsteres e logos são arte original do projeto. O app também está disponível em português e espanhol.

## Recursos principais

- **TV ao vivo, filmes e séries** em M3U e Xtream, com categorias, busca, favoritos, continuar assistindo e próximo episódio.
- **EPG automático** em XMLTV (incluindo `.gz`), perfis com modo infantil, controle parental com PIN e preferências de áudio por perfil.
- **Backup cifrado e Conta Tarsio multi-TV** com sincronização entre TVs e painel estático em `painel/` (publicável no GitHub Pages), tudo usando o mesmo núcleo Rust em WebAssembly.

## Por que o servidor não guarda senhas nem dados legíveis

A sincronização opcional entre várias TVs (`Ajustes -> Conta Tarsio`) e o painel estático (`painel/`) usam criptografia ponta a ponta no próprio aparelho:

- **O usuário e a senha nunca saem do aparelho.** A TV ou o navegador normaliza a senha em **NFC** e o usuário em minúsculas (`NFKC`), deriva um segredo mestre localmente via **Argon2id** (`m = 32 MiB`, `t = 3`, `p = 1`) e gera três valores distintos via **HKDF-SHA256**: o endereço opaco da conta (de 32 caracteres, que depende de usuário e senha), a chave de embrulho (KEK) e o token de escrita.
- **Limitação honesta sobre ataque offline:** como o endereço da conta e o token são derivados do usuário e da senha pelo Argon2id no cliente, alguém com uma cópia do banco D1 e da tabela de hashes de token em mãos pode testar palpites de `(usuário, senha)` offline contra esses endereços/hashes. O que protege nesse cenário é a **política obrigatória de senha forte** (mínimo de 12 caracteres ou frase de 4 palavras, sem padrões comuns, repetidos ou previsíveis) aliada ao custo de memória/tempo do Argon2id.
- **Conteúdo cifrado e metadados técnicos:** o servidor guarda apenas blobs cifrados no aparelho (`XChaCha20-Poly1305` + gzip com chave aleatória DEK), de forma que nem o mantenedor lê listas, perfis ou favoritos. No entanto, o banco D1 guarda **metadados técnicos não cifrados**: datas (`updated_at`, `expires_at`, `replaced_at` no histórico), tamanhos em bytes (`bytes`), contadores de versão/relógio lógico (`version`, `logical_clock`) e as gavetas ligadas à conta.
- **Tratamento de IP, logs e retenção (LGPD):** o Worker da Cloudflare recebe o IP em claro na borda; o limitador por minuto o utiliza transitoriamente em memória; nos contadores diários do D1 vai apenas um **HMAC-SHA256** (agrupando IPv6 em `/48`), apagado automaticamente **no dia seguinte (UTC)** durante gravações/leituras ou pelo cron diário às `04:17 UTC`. A plataforma Cloudflare pode manter logs próprios de rede/Worker conforme a sua política. Os blobs cifrados expiram após **180 dias** sem uso (**30 dias** no histórico de versões).
- **Exclusão ativa vs. cópias de recuperação:** ao apagar a conta ou uma TV pelo painel, a exclusão é **imediata no banco ativo** (`db.batch` transacional), mas a Cloudflare pode manter cópias automáticas de recuperação (**Time Travel do D1**) por alguns dias antes do expurgo definitivo.
- **Chave e armazenamento local:** perder a senha e também o código de recuperação de 128 bits significa perder os dados para sempre. No Android, os segredos da sessão ficam no Keystore do sistema; no Tizen não há cofre de hardware, portanto sessões lembradas ficam no armazenamento local do app (`localStorage`), havendo a opção de manter a sessão apenas na RAM.
- **"Continuar conectado" no painel:** vem desmarcado. Se você marcar, aquele navegador guarda só o necessário para reabrir a conta (endereço, token de escrita, chave dos dados e usuário, nunca a senha), cifrado com uma chave WebCrypto não exportável no IndexedDB. O registro deixa de valer após 30 dias e é apagado quando o painel é aberto depois disso, ou enquanto está aberto. Quem usar o navegador nesse período entra na conta: não use em computador compartilhado. Sair ou trocar a senha apaga o registro.
- **Base legal e contato do controlador:** execução de serviço solicitado pelo titular e legítimo interesse contra abusos. Dúvidas, solicitações de titular ou relatos de segurança podem ser enviados via **Issues** ou **Security Advisory privado** no repositório GitHub do projeto.

## App para computador

Há uma primeira versão para Windows, Linux e macOS; o vídeo atrás da interface por enquanto só funciona no Windows. Veja [`apps/desktop`](apps/desktop/README.pt.md).

## Avisos do projeto

O app lê um arquivo estático, [`announcements.json`](https://gustavohpinheiro.github.io/Tarsio/announcements.json) (outro endereço pode ser definido no build com `VITE_ANNOUNCEMENTS_URL`), no máximo uma vez por dia e nunca durante a reprodução. Nenhum dado seu é enviado: há apenas o acesso normal a esse endereço, como a qualquer arquivo da web. A busca pode ser desligada em Ajustes > Avisos.

## Como começar e contribuir

Consulte [README](README.md) e [`CONTRIBUTING.md`](CONTRIBUTING.md) para preparação do ambiente (Rust, Node 20+, JDK 17 / Android SDK) e verificações obrigatórias.

## Licença e isenção {#isenção}

Copyright (C) 2026 gustavohpinheiro — software livre sob [GNU General Public License v3.0 or later](LICENSE), com permissão adicional da seção 7 da GPLv3 em [`LICENSE-EXCEPTION`](LICENSE-EXCEPTION) para ligação com Google Play Services / Google Cast SDK no flavor Android `gms` (válida apenas para o código do projeto). Os dados do IMDb e a API do TMDb são serviços de terceiros, com termos próprios. O Tarsio não fornece, hospeda, vende, indexa nem recomenda conteúdo, não tem vínculo com provedores, não contorna DRM e não oferece garantia (GPL-3.0-or-later, seções 15 e 16); use apenas fontes a que você tenha direito. A gravação opcional vem desligada por padrão e é por sua conta e risco, podendo ser proibida por lei e pelos termos do provedor. Samsung, Tizen, Android, Android TV, Google Cast/Chromecast, TMDB e IMDb são marcas de seus respectivos titulares, sem endosso.
