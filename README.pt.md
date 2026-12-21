# Tarsio

Português | [English](README.md) | [Español](README.es.md)

**Um player IPTV livre, open-source e local-first para Samsung TVs (Tizen), Android TV, celulares e tablets.**

[![Licença: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3--0--or--later-blue.svg)](LICENSE)
![Núcleo](https://img.shields.io/badge/core-Rust-orange.svg)
![Plataformas](https://img.shields.io/badge/platforms-Tizen%20%7C%20Android%20TV%20%7C%20Android-lightgrey.svg)
![Uso](https://img.shields.io/badge/use-non--commercial-green.svg)

O Tarsio reproduz as listas M3U / Xtream e os guias XMLTV **que você já possui**. Por padrão tudo fica apenas no seu aparelho, rápido mesmo em listas grandes e TVs antigas de 1 GB, com toda a lógica compartilhada em um único núcleo Rust (WebAssembly na web/Tizen/painel e UniFFI no Android).

> O Tarsio é apenas um player. Ele não fornece canais, listas nem conteúdo. Veja o [aviso de isenção](#isenção).

## Recursos principais

- **TV ao vivo, filmes e séries** em M3U e Xtream, com categorias, busca, favoritos, continuar assistindo e próximo episódio.
- **EPG automático** em XMLTV (incluindo `.gz`), perfis com modo infantil, controle parental com PIN e preferências de áudio por perfil.
- **Backup cifrado e Conta Tarsio multi-TV** com sincronização entre TVs e painel estático em `painel/` (publicável no GitHub Pages), tudo usando o mesmo núcleo Rust em WebAssembly.

## Por que o servidor não guarda senhas nem dados legíveis

A sincronização opcional entre várias TVs (`Ajustes -> Conta Tarsio`) e o painel estático (`painel/`) usam criptografia ponta a ponta no próprio aparelho:

- **O usuário e a senha nunca saem do aparelho.** A TV ou o navegador deriva um segredo mestre localmente via **Argon2id** (`m = 32 MiB`, `t = 3`, `p = 1`) e gera três valores distintos via **HKDF-SHA256**: o endereço opaco da conta (de 32 caracteres, que depende de usuário e senha), a chave de embrulho (KEK) e o token de escrita.
- **O servidor guarda apenas blobs cifrados no aparelho**, em endereços que não identificam ninguém (cifra `XChaCha20-Poly1305` com chave aleatória de dados DEK). Ele não sabe o usuário, não tem a senha nem o hash dela, e não consegue ler o conteúdo — nem mesmo o mantenedor.
- **Para autorizar regravação**, o servidor guarda apenas o **hash SHA-256** do token derivado (comparado em tempo constante) e devolve a mesma resposta e tempo para conta inexistente e credencial errada.
- **Tratamento mínimo e exclusão automática (LGPD):** o servidor trata apenas o hash do IP (via HMAC-SHA256 rotacionado por dia, agrupando IPv6 por `/48`), apagado automaticamente quando o dia vira, e os blobs cifrados — apagados automaticamente após **180 dias** sem uso (ou **30 dias** no histórico de desfazer versões de gavetas) ou imediatamente quando o titular solicita no painel.
- **Perder a senha e também o código de recuperação significa perder os dados**, porque a DEK é embrulhada apenas pela KEK da senha e pela KEK do código de recuperação de 128 bits, e ninguém mais tem a chave.
- **Base legal e contato do controlador:** execução de serviço solicitado pelo titular e legítimo interesse contra abusos. Dúvidas, solicitações de titular ou relatos de segurança podem ser enviados via **Issues** ou **Security Advisory privado** no repositório GitHub do projeto.

## Como começar e contribuir

Consulte [`README.en.md`](README.md) e [`CONTRIBUTING.md`](CONTRIBUTING.md) para preparação do ambiente (Rust, Node 20+, JDK 17 / Android SDK) e verificações obrigatórias.

## Licença e isenção {#isenção}

Copyright (C) 2026 gustavohpinheiro — software livre sob [GNU General Public License v3.0 or later](LICENSE). O Tarsio não fornece, hospeda nem recomenda canais ou listas; use apenas serviços e listas legítimos aos quais você tenha direito de acesso.
