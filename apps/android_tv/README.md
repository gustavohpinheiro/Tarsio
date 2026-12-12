# Tarsio para Android TV

App Android TV (também instala em telefone/tablet) sobre o núcleo Rust do projeto: catálogo no SQLite, rede com rustls+ring, reduzidor de estado e efeitos. Kotlin só desenha telas e toca vídeo (Media3).

- Pacote: `io.github.gustavohpinheiro.tarsio` · minSdk 23 · targetSdk/compileSdk 35 · AGP 8.7.3 · Kotlin 2.0.21 · Gradle 8.9 (wrapper) · JDK 17
- UI: Jetpack Compose + `androidx.tv:tv-material` (tema); foco por contorno turquesa + escala 1,06; identidade grafite `#121417` / turquesa `#2BB3A3`
- Player: Media3 ExoPlayer (HLS, DASH, RTSP, progressivo) com OSD, CH±, dígitos, menu de áudio/legendas, proporção
- Núcleo: `codigo/crates/iptv_ffi` (UniFFI) → `iptv_runtime` (executor de efeitos) → `iptv_store` + `iptv_net`
- Segredos (senhas Xtream): Android Keystore (AES-256/GCM) via `KeystoreSecretStore`, passado ao Rust como callback `SecretStore`. A senha nunca vai para o SQLite nem para o JSON exportado; as URLs do catálogo Xtream guardam um marcador e a senha é injetada só ao tocar.

## Requisitos

- JDK 17 (`JAVA_HOME`)
- Android SDK (`ANDROID_HOME`, ou `sdk.dir` em `local.properties`) com platform 35, build-tools 34/35 e NDK 26.1.10909125
- Rust estável com os alvos `aarch64-linux-android`, `armv7-linux-androideabi`, `i686-linux-android`, `x86_64-linux-android` e `cargo install cargo-ndk --locked`

## Build

```
cd apps/android_tv
./gradlew assembleDebug          # compila o Rust (4 ABIs), gera os bindings Kotlin e o APK
./gradlew testDebugUnitTest      # testes JVM (JUnit) das teclas e dos ViewModels
```

O APK sai em `apps/android_tv/app/build/outputs/apk/debug/app-debug.apk` (~36 MB; contém `armeabi-v7a`, `arm64-v8a`, `x86`, `x86_64`).

As tarefas Gradle `cargoNdkBuild` (executa `cargo ndk -t armeabi-v7a -t arm64-v8a -t x86 -t x86_64 -o src/main/jniLibs build --release -p iptv_ffi --lib`) e `generateUniffiBindings` (executa o binário `uniffi-bindgen` da própria crate, feature `bindgen`) rodam antes de cada build. Com `-PskipRust` elas são puladas (reaproveita `src/main/jniLibs` e `build/generated/uniffi`).

Testes do lado Rust: `cargo test -p iptv_store -p iptv_net -p iptv_runtime -p iptv_ffi` na pasta `codigo`.

## Instalar em uma Android TV real

1. Na TV: Configurações > Sobre > toque 7 vezes em "Compilação" para ativar o modo desenvolvedor; depois Opções do desenvolvedor > ative "Depuração USB" e/ou "Depuração por rede/ADB".
2. Anote o IP da TV (Rede). No computador: `adb connect IP:5555` (aceite a chave na TV).
3. `adb install -r app/build/outputs/apk/debug/app-debug.apk`
4. O app aparece na tela inicial pelo banner do Tarsio. Se a TV não aceitar o ABI, use o APK completo (as 4 ABIs já estão incluídas).

## Telas

Onboarding (aviso de que o app não fornece conteúdo, idioma, primeira fonte) · Início com menu lateral (continuar assistindo, favoritos) · Ao vivo em 3 colunas (categorias | canais com "agora" | prévia + agora/a seguir) · Player em tela cheia · Guia (grade tempo × canais) · Filmes e Séries (grade, detalhes, temporadas, episódios, retomar) · Favoritos · Busca com teclado de tela · Configurações (fontes M3U/Xtream, EPG, buffer, passthrough, parental com PIN, idioma pt-BR/en/es, modo leve, exportar/importar).

No player: **OK** abre o OSD (botões: áudio/legendas, favorito, proporção); **Cima/Baixo ou CH±** trocam de canal; **dígitos** digitam o número (confirma por OK ou após 2 s); **Esquerda/Direita** retrocedem/avançam 10 s em filmes/episódios; **Menu** abre as faixas; **Voltar** fecha OSD e depois o player.

## DNS próprio e servidor alternativo

Se o provedor de internet indisponível da fonte (erro "host não encontrado"), use **Configurações > DNS**: `Sistema` (padrão), `Google (DoH)`, `Cloudflare (DoH)` ou `Personalizado` (IPv4 de um resolvedor, ex. `8.8.8.8`, ou URL DoH `https://…/dns-query`). A escolha vale para tudo: vídeo (Media3 sobre OkHttp, `DnsOverHttps`, com redirecionamentos http/https entre hosts resolvidos pelo mesmo DNS), imagens (Coil) e downloads do núcleo Rust (lista, EPG, API Xtream: resolvedor próprio do `ureq` com DoH JSON, cache por TTL e queda para o DNS do sistema). Cada fonte aceita ainda um **Servidor alternativo** (`host[:porta]` ou URL base) que troca esquema/host/porta das URLs da fonte (função pura `iptv_core::altserver`). Erros de reprodução aparecem em português (DNS, HTTP 4xx/5xx, codec) e falhas de rede reconectam sozinhas (3 tentativas, retomando da última posição).

## Mouse, toque e Modo leve

Todo cartão, linha e botão é clicável; passar o mouse move o foco; a roda rola as listas; as telas têm botão "← Voltar"; no player o OSD (CH±, ±10 s, pausa, barra de progresso clicável, fechar) responde ao mouse e um clique no vídeo o alterna. Cartões de filme aceitam clique longo (ou OK longo) para marcar como assistido.

O **Modo leve** (Configurações > Aparência) desliga animações, pôsteres/logos e prévia e usa páginas menores; liga sozinho na primeira execução em aparelhos com pouca RAM (`isLowRamDevice` ou `memoryClass` <= 96 MB). Listas são preguiçosas com chaves estáveis, o catálogo é paginado pelo núcleo (nunca carregado inteiro), imagens usam cache limitado e RGB565 em aparelho fraco, e há `baseline-prof.txt` (efetivo em builds release).

## Continuar assistindo e assistidos

A posição é gravada no núcleo a cada 5 s, ao pausar, voltar, em erros e em `onPause`/`onStop`. Ao reabrir pergunta "Continuar de mm:ss" ou "Do início". Itens de 30 s a 95 % aparecem na tela **Continuar** e na primeira faixa do Início (OK retoma, "Remover" apaga). Acima de 95 % (ou marcado à mão) o item fica **assistido** (✓, pôster esmaecido, "X/Y assistidos" nas séries); o próximo episódio pula os assistidos; Filmes/Séries têm filtro Todos/Não assistidos/Assistidos. O último canal ao vivo é oferecido ao abrir o app.

## Notas do IMDb

Estrela amarela e nota ("★ 7.8") nos pôsteres de Filmes/Séries, "★ 7.8 · 151 mil votos · IMDb" nos detalhes, botão **Ordem: melhor nota / nota 7+** nas grades e, em Configurações, a seção **Notas do IMDb**. Fonte única: as bases públicas não comerciais de <https://datasets.imdbws.com/> (nada de scraping). *Informações cortesia do IMDb (https://www.imdb.com). Usado com permissão.* Uso pessoal e não comercial (texto exibido em Configurações).

Tudo roda no núcleo Rust (crate `iptv_ratings`); o Kotlin só mostra o estado. O aparelho **nunca guarda a base do IMDb**:

| Operação | Download | Quando |
| --- | --- | --- |
| Casar itens novos pelo **índice local** (opcional, ~6 MB em disco) | 0 | sempre que há fila e o índice existe; os itens à vista são casados na hora |
| **Atualizar notas** (só `title.ratings`, `If-None-Match`) | ~9 MB (0 se "não modificado") | semanal automático (momento ocioso, 20 s após abrir, fora do player) ou a pedido |
| **Passagem completa** (akas + basics + ratings, em fluxo, sem gravar) | ~770 MB | primeira busca (a pedido, com confirmação do tamanho); depois só a pedido, ou sozinha no máx. a cada 30 dias, só com 25+ itens novos e sem índice local |

Cache persistente (SQLite): cada chave de item guarda `{imdb_id, nota, votos, confiança, data do casamento}`; itens sem casamento ficam no **cache negativo** e não são tentados de novo. Itens já casados só são recasados por **Refazer casamento**. Itens novos do catálogo entram numa **fila** ("sem nota ainda"). O índice local ("Índice local do IMDb", liga/desliga em Configurações) é gerado durante uma passagem completa (filmes/séries com 100+ votos, chaves pt/BR/original, gzip) e reconstruído no máximo a cada 90 dias. Os downloads usam o DNS escolhido em Configurações. O trabalho roda numa thread do núcleo enquanto o app está aberto (não há WorkManager: evitamos baixar 770 MB com o app fechado).

Casamento (`iptv_ratings`, testado): limpeza do título (tags `[L]`, `4K`, ano), chaves normalizadas (sem acento) de título principal, original e AKAs BR/PT; com ano aceita o mais votado com diferença <= 1 ano (senão recusa); sem ano pontua `log10(votos)` + gênero da categoria + "nacional"/"lançamentos" e só aceita com vantagem >= 1,5; sem recorte de subtítulo. A tabela de categorias -> gêneros é dados (`crates/iptv_ratings/src/genres.rs`). CLI: `iptv imdb-ratings lista.m3u --imdb-dir PASTA [--build-index idx.tsv.gz] [--out notas.json]`, `--index idx.tsv.gz` (casa só com o índice) ou `--download`.

## Limitações conhecidas

- **Sem `decoder-ffmpeg`**: o Media3 não publica a extensão FFmpeg no Maven. AC-3/E-AC-3/DTS dependem dos decodificadores do aparelho (ou do passthrough para um receiver). Em aparelhos sem decodificador, o vídeo toca sem áudio. Compilar a extensão FFmpeg fica como pendência (parcial).
- **Pareamento pelo celular** (servidor HTTP local para enviar a configuração) não foi implementado; use exportar/importar JSON (arquivo em `Android/data/io.github.gustavohpinheiro.tarsio/files/`, acessível por `adb pull/push`).
- Importar configuração lê um caminho de arquivo local (sem seletor de arquivos do sistema, que muitas TVs não têm).
- O desbloqueio de categoria por PIN é permanente até bloquear de novo em Configurações.
- Catch-up e EPG dependem de a fonte fornecer `tvg-id`/XMLTV; nada é baixado de EPG sem o usuário informar a URL.
- A entrada de número de canal e o zapping são lógica Kotlin (testada em JUnit) e não passam pelo reduzidor Rust.
- Playlists com credenciais embutidas na URL (M3U) ficam no banco local em texto; só senhas Xtream vão ao Keystore.
- Desempenho de parse de listas de ~80 MB no aparelho real não foi medido nesta fase.

## Verificação no emulador

Testado em AVD `tv33` (Android TV API 33, x86, 1080p): instala, abre o onboarding, adiciona uma M3U por URL (campo de texto + D-pad), lista em Ao vivo e reproduz HLS (stream de teste público `test-streams.mux.dev`). Capturas em `capturas/` (`tela_inicio.png`, `tela_aovivo.png`, `tela_player.png`). Para testar de novo: `adb install -r app/build/outputs/apk/debug/app-debug.apk`. O emulador alcança o PC em `10.0.2.2`.
