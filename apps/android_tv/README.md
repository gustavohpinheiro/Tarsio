# Tarsio para Android TV

App Android TV (também instala em telefone/tablet) sobre o núcleo Rust do projeto: catálogo no SQLite, rede com rustls+ring, reduzidor de estado e efeitos. Kotlin só desenha telas e toca vídeo (Media3).

- Pacote: `io.github.gustavohpinheiro.tarsio` · minSdk 23 · targetSdk/compileSdk 35 · AGP 8.7.3 · Kotlin 2.0.21 · Gradle 8.9 (wrapper) · JDK 17
- UI: Jetpack Compose + `androidx.tv:tv-material` (tema); foco por contorno ciano + escala 1,06; identidade Tarsio navy `#0D1B30` / ciano `#00C2FF` / âmbar `#F5A623`, tema claro `#F4F7FB` e fonte **Nunito** embutida no APK (`res/font/nunito.ttf`, licença OFL em `assets/fonts/OFL-Nunito.txt`)
- Player: Media3 ExoPlayer (HLS, DASH, RTSP, progressivo) com OSD, CH±, dígitos, menu de áudio/legendas, proporção
- Núcleo: `codigo/crates/iptv_ffi` (UniFFI) → `iptv_runtime` (executor de efeitos) → `iptv_store` + `iptv_net`
- Segredos (senhas Xtream): Android Keystore (AES-256/GCM) via `KeystoreSecretStore`, passado ao Rust como callback `SecretStore`. A senha nunca vai para o SQLite nem para o JSON exportado; as URLs do catálogo Xtream guardam um marcador e a senha é injetada só ao tocar.

## Requisitos

- JDK 17 (`JAVA_HOME`)
- Android SDK (`ANDROID_HOME`, ou `sdk.dir` em `local.properties`) com platform 35, build-tools 34/35 e NDK 26.1.10909125
- No Windows: **MSYS2** (`C:\msys64` ou `MSYS2_DIR`) com o pacote **`make`** (`pacman -S make`) para compilar o FFmpeg LGPL (`tools/compilar_ffmpeg_android.py`); o Git Bash não inclui `make` e não é suficiente
- Rust estável com os alvos `aarch64-linux-android`, `armv7-linux-androideabi`, `i686-linux-android`, `x86_64-linux-android` e `cargo install cargo-ndk --locked`

## Build

```
cd apps/android_tv
./gradlew assembleDebug          # compila o Rust (4 ABIs), o FFmpeg LGPL (4 ABIs), os bindings Kotlin e os APKs `gms` e `foss`
./gradlew testDebugUnitTest      # testes JVM/Robolectric nos dois flavors
```

No **primeiro build** (sem cache do FFmpeg), a compilação cruzada do FFmpeg 6.0.1 para as 4 ABIs no Windows/MSYS2 leva cerca de **70–75 minutos** (a maior parte no `./configure` sob MSYS2). Depois de concluída, as bibliotecas ficam em `~/.cache/tarsio/ffmpeg-android/` e os builds seguintes (inclusive com `--offline`) reaproveitam o cache em cerca de **1 segundo**.

Para rodar `./gradlew testDebugUnitTest assembleDebug --offline` numa máquina nova, execute `./gradlew testDebugUnitTest assembleDebug` (ou `python ../../tools/compilar_ffmpeg_android.py`) uma vez com rede (sem `--offline`) para popular o cache do Gradle (dependências do Media3/Google e `lint-gradle`), o cache do FFmpeg (`~/.cache/tarsio/ffmpeg-android/` com `ffmpeg-6.0.1.tar.xz` e as bibliotecas compiladas `libffmpegJNI.so` das 4 ABIs) e o jar do Robolectric em `~/.m2/repository/org/robolectric/android-all-instrumented/`. Quando `--offline` é passado ao Gradle e esses caches existem, a tarefa `:decoder_ffmpeg:compilarFfmpegLgpl` roda com `--sem-rede` reaproveitando o cache local e o `build.gradle.kts` ativa `robolectric.offline=true` com `robolectric.dependency.dir` apontando para a pasta do jar local.

Os APKs saem por flavor (`gms` com Chromecast via Play Services proprietário; `foss` 100% livre, sem Play Services):
- `apps/android_tv/app/build/outputs/apk/gms/debug/app-gms-debug.apk` (60.067.629 bytes; 4 ABIs)
- `apps/android_tv/app/build/outputs/apk/foss/debug/app-foss-debug.apk` (57.001.488 bytes; 4 ABIs)

Use `assembleGmsDebug` / `assembleFossDebug` (ou `testGmsDebugUnitTest` / `testFossDebugUnitTest`) para compilar só um flavor.

As tarefas Gradle `cargoNdkBuild` (executa `cargo ndk -t armeabi-v7a -t arm64-v8a -t x86 -t x86_64 -o src/main/jniLibs build --release -p iptv_ffi --lib`) e `generateUniffiBindings` (executa o binário `uniffi-bindgen` da própria crate, feature `bindgen`) rodam antes de cada build. Com `-PskipRust` elas são puladas (reaproveita `src/main/jniLibs` e `build/generated/uniffi`).

Testes do lado Rust: `cargo test -p iptv_store -p iptv_net -p iptv_runtime -p iptv_ffi` na pasta `codigo`.

## Instalar em uma Android TV real

1. Na TV: Configurações > Sobre > toque 7 vezes em "Compilação" para ativar o modo desenvolvedor; depois Opções do desenvolvedor > ative "Depuração USB" e/ou "Depuração por rede/ADB".
2. Anote o IP da TV (Rede). No computador: `adb connect IP:5555` (aceite a chave na TV).
3. `adb install -r app/build/outputs/apk/gms/debug/app-gms-debug.apk` (ou `app/build/outputs/apk/foss/debug/app-foss-debug.apk` para a versão sem Play Services).
4. O app aparece na tela inicial pelo banner do Tarsio. Se a TV não aceitar o ABI, use o APK completo (as 4 ABIs já estão incluídas).

## Release para a loja (assinatura, AAB e alinhamento de 16 KB)

```
./gradlew assembleRelease bundleRelease   # APKs e AABs de release (`gms` e `foss`, só armeabi-v7a e arm64-v8a)
./gradlew empacotarRelease                # empacota os APKs/AABs junto do tarball oficial, script e instruções do FFmpeg LGPL
```

Saídas: `app/build/outputs/apk/{gms,foss}/release/`, `app/build/outputs/bundle/{gms,foss}Release/app-{gms,foss}-release.aab` e o pacote completo em `build/release/` (via `python tools/empacotar_release_android.py`, com `source/`, `SOURCE_OFFER.txt` e `SHA256SUMS.txt`). Depois de gerar, a tarefa `verificarAlinhamentoNativo` roda sozinha (veja abaixo).

### Assinatura

Sem nenhuma configuração o release **sai sem assinatura** (`app-gms-release-unsigned.apk` e `app-foss-release-unsigned.apk`; o Gradle avisa no log) e o AAB também não é assinado. Para assinar, informe o keystore por variáveis de ambiente **ou** por um arquivo `keystore.properties` na pasta `apps/android_tv` (ele e `*.jks`/`*.keystore` estão no `.gitignore`; **nunca** versione senhas nem o keystore). As variáveis têm prioridade:

| Variável | Chave em `keystore.properties` | Conteúdo |
|---|---|---|
| `TARSIO_KEYSTORE_FILE` | `storeFile` | caminho do keystore (absoluto, ou relativo à pasta `android_tv`) |
| `TARSIO_KEYSTORE_PASSWORD` | `storePassword` | senha do keystore |
| `TARSIO_KEY_ALIAS` | `keyAlias` | alias da chave |
| `TARSIO_KEY_PASSWORD` | `keyPassword` | senha da chave (opcional: usa a do keystore) |

Exemplo de `keystore.properties` (arquivo local, fora do git):

```
storeFile=C:/chaves/tarsio-release.jks
storePassword=...
keyAlias=tarsio
keyPassword=...
```

Gerar o keystore (uma única vez; validade de ~27 anos, a loja pede no mínimo até 2033):

```
keytool -genkeypair -v -keystore tarsio-release.jks -alias tarsio -keyalg RSA -keysize 4096 -validity 10000
```

Guarde o `.jks` e as senhas **fora do repositório**, em pelo menos dois lugares seguros e independentes (gerenciador de senhas e uma cópia offline criptografada). Com o Play App Signing ativo, este keystore é só a chave de *upload* (a Play permite pedir a troca dela em caso de perda); para APKs distribuídos fora da loja ele é a chave definitiva do app.

> **Atenção:** perder o keystore (ou a senha) impede publicar atualizações do app. O Android só instala uma atualização assinada com o mesmo certificado, então os usuários teriam de desinstalar o app e **perderiam os dados locais** (fontes, favoritos, histórico, perfis). Faça a cópia de segurança antes do primeiro lançamento.

Só para testar um release instalado em aparelho local, `./gradlew assembleRelease -PassinarReleaseComDebug` assina com a chave de debug (o Gradle avisa; a loja recusa esse APK).

### Alinhamento de 16 KB das bibliotecas nativas

Desde 01/08/2026 a Google Play exige, para apps de TV, bibliotecas nativas de 64 bits com segmentos LOAD alinhados a páginas de 16 KB (`p_align` >= `0x4000`). As bibliotecas Rust (`libiptv_ffi.so`) já saem com `0x4000`. O `libjnidispatch.so` do JNA 5.14.0 (única versão no cache offline do Gradle) está alinhado a `0x10000` em `arm64-v8a`, mas a de **`x86_64` está a `0x1000` (4 KB)**, o que a loja reprova. Medido nos cabeçalhos ELF do artefato `jna-5.14.0.aar`: arm64-v8a `0x10000`, x86_64 `0x1000`, armeabi-v7a/x86 (32 bits, sem exigência) `0x1000`.

Solução adotada: o build **debug** continua com as 4 ABIs (emulador x86/x86_64), e o **release** inclui só `armeabi-v7a` e `arm64-v8a` (aparelhos reais; ndk `abiFilters` no `buildTypes.release`). Quando uma versão mais nova do JNA, com as libs alinhadas a 16 KB, estiver no cache do Gradle (confirme lendo os cabeçalhos ELF do `.aar`, não pela descrição da versão), atualize a dependência e remova o filtro de ABI do release se quiser x86_64 na loja; a verificação abaixo confirma o resultado.

A tarefa `./gradlew verificarAlinhamentoNativo` lê o cabeçalho ELF de **todas** as `.so` dos APKs/AABs de release em `app/build/outputs` e falha se algum segmento LOAD de 64 bits tiver `p_align` < 16 KB (ou se não houver `.so` de 64 bits). Ela é encadeada (`finalizedBy`) a `assembleRelease` e `bundleRelease`. Para conferir outro arquivo: `./gradlew verificarAlinhamentoNativo -PalvoNativo=caminho/app.aab` (vários separados por `;`).
## Telas

Onboarding (aviso de que o app não fornece conteúdo, idioma, primeira fonte) · Início com menu lateral (continuar assistindo, favoritos) · Ao vivo em 3 colunas (categorias | canais com "agora" | prévia + agora/a seguir) · Player em tela cheia · Guia (grade tempo × canais) · Filmes e Séries (grade, detalhes, temporadas, episódios, retomar) · Favoritos · Busca com teclado de tela · Configurações (fontes M3U/Xtream, EPG, buffer, passthrough, parental com PIN, idioma pt-BR/en/es, modo leve, exportar/importar).

No player: **OK** abre o OSD (botões: áudio/legendas, favorito, proporção); **Cima/Baixo ou CH±** trocam de canal; **dígitos** digitam o número (confirma por OK ou após 2 s); **Esquerda/Direita** retrocedem/avançam 10 s em filmes/episódios; **Menu** abre as faixas; **Voltar** fecha OSD e depois o player.

## DNS próprio e servidor alternativo

Para usar DNS sobre HTTPS (privacidade e confiabilidade na resolução de nomes), use **Configurações > DNS**: `Sistema` (padrão), `Google (DoH)`, `Cloudflare (DoH)` ou `Personalizado` (IPv4 de um resolvedor, ex. `8.8.8.8`, ou URL DoH `https://…/dns-query`). A escolha vale para tudo: vídeo (Media3 sobre OkHttp, `DnsOverHttps`, com redirecionamentos http/https entre hosts resolvidos pelo mesmo DNS), imagens (Coil) e downloads do núcleo Rust (lista, EPG, API Xtream: resolvedor próprio do `ureq` com DoH JSON, cache por TTL e queda para o DNS do sistema). Cada fonte aceita ainda um **Servidor alternativo** (`host[:porta]` ou URL base) informado pelo seu provedor, que troca esquema/host/porta das URLs da fonte (função pura `iptv_core::altserver`). Erros de reprodução aparecem em português (DNS, HTTP 4xx/5xx, codec) e falhas de rede reconectam sozinhas (3 tentativas, retomando da última posição).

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

## TMDb (opcional): confirmação pela capa

Com uma chave própria do TMDb, o núcleo confere pela capa se o filme/série casado com o IMDb é mesmo o item da lista, melhorando as notas. É totalmente opcional: sem chave tudo funciona como antes. Em **Configurações > TMDb (opcional)**: "Chave do TMDb" (sempre exibida mascarada), "Testar chave", "Remover chave", "Conferir capas agora" / "Conferir de novo", conferência automática após atualizar as notas, "Verificar todos pela capa" (mais lento), contagem "Confirmados pela capa" e estimativa da primeira conferência.

A chave fica **só no Android Keystore** (mesmo cofre `KeystoreSecretStore` das senhas Xtream, nome `tmdb_api_key`) e é entregue ao núcleo com `tmdbSetKey` na abertura do app, antes de `imdbAutoCheck()`; o núcleo a mantém apenas em memória. Ela nunca vai para o SQLite, para o JSON exportado, para logs, `BuildConfig`, recursos ou assets. Atribuição exibida: "Este produto usa a API do TMDB, mas não é endossado nem certificado pelo TMDB." (https://www.themoviedb.org).

### Testar no emulador sem embutir nada no APK

1. Envie a sua própria lista: `adb push <arquivo.m3u> /sdcard/Download/`
2. No app: Configurações > Adicionar M3U e use a fonte de arquivo local apontando para o arquivo em Download.
3. Digite a chave do TMDb em Configurações > TMDb (opcional) pelo teclado do emulador. Nunca coloque chave, lista ou credencial no código, em `BuildConfig`, recursos ou assets.

## Banco de dados compacto

Medido com `cargo run --release -p iptv_runtime --example db_size -- lista.m3u banco.db` (lê só o arquivo local informado; imprime tempos, tamanhos e o pico de memória do processo no Windows). Lista real de ~296 mil entradas (82 MB) importada **só como canais** (versão anterior à classificação; os números atuais estão na seção seguinte):

| | antes | depois |
| --- | --- | --- |
| Arquivo `.db` | 128,2 MB | **68,1 MB** (-47%) |
| Arquivo `-wal` no fim da importação | 129,0 MB (até esvaziar) | 68,6 MB, **0** depois de `optimize_after_import` |
| Importação (gravar no SQLite, PC) | 22,2 s | 9,3 s |
| Pico de memória da importação (PC, inclui os 82 MB da lista) | 622 MB | 366 MB |

- **URLs como (prefixo, sufixo)** (migração 4, `crates/iptv_store/src/prefix.rs`): a tabela `url_prefixes` guarda uma vez o `http://host/live/usuário/senha/` e a linha só o sufixo (`123.ts`) + o id do prefixo; o mesmo vale para logos e capas (`logo_pfx`, `cover_pfx`, `url_pfx`). A URL completa é remontada na leitura por expressões SQL só nas linhas da página devolvida (CTE materializada); `grp`/`tvg_name` iguais a `category_id`/`name` guardam `''` e o índice por `tvg_id` só cobre quem tem `tvg_id` (índice parcial). Bancos antigos são convertidos na primeira abertura (uma transação) e compactados depois.
- **As credenciais embutidas em URLs M3U (`/usuario/senha/`) ficam somente na tabela `url_prefixes`** (as linhas do catálogo guardam só o sufixo). Continuam em texto no banco local do app, como antes (só a senha Xtream vai ao Keystore e, no catálogo Xtream, um marcador).
- **Manutenção** (`Store::optimize_after_import`, `compact`): depois de importações grandes (>= 20 mil itens) e depois da migração, `PRAGMA optimize`, `VACUUM` se mais de 20% do arquivo é espaço livre (melhor-esforço: sem espaço em disco o banco só fica maior) e `wal_checkpoint(TRUNCATE)`. `page_size` maior quase não ajuda (8192: 67,1 MB; 16384: 66,8 MB, medido), então ficou o padrão de 4096.
- **Cache de notas do IMDb**: `imdb_seen` guarda só o cache negativo (as chaves com nota já estão em `imdb_ratings`; migração 5). O índice local do IMDb continua um `.tsv.gz` ordenado por id (~6,4 MB).
- **Memória da importação**: a lista é analisada em blocos de 1 MB já convertidos em canais (`m3u::parse_channels`), em vez de lista interpretada inteira + canais.

## Listas M3U classificadas, listas rápidas e busca (FTS5)

**Classificação.** Uma lista M3U deixa de ser só "canais": cada entrada é classificada por `iptv_core::episode::classify` (o **mesmo código** do motor wasm da versão web; teste de paridade em `crates/iptv_wasm/tests/paridade_nativa.rs`) pela URL (`/live/`, `/movie/`, `/series/`), pela extensão de vídeo e pelo marcador de episódio no título (`S01E02`, `T01 E02`, `1x02`). Filmes vão para `vod`; episódios, agrupados pelo nome da série (sem acento/caixa/pontuação), para `series` + `episodes` com temporadas (`iptv_core::m3u_catalog`); episódios sem número são numerados na ordem. Filmes e Séries então mostram os itens da M3U com detalhes, temporadas, retomar, assistidos, Continuar assistindo e notas do IMDb (a chave é `tipo + título limpo`, como nas fontes Xtream). Ids: filme = hash da URL (o mesmo id que o item tinha como canal); série = `m3u-<hash do nome>`; episódio = `e<hash da URL>`.

**Bancos antigos** (que guardavam tudo como canal) são reclassificados **na primeira abertura depois da migração 6**, dentro do próprio banco e sem rede (`Store::reclassify_m3u`, em blocos de 5 mil linhas, uma transação; reaproveita os prefixos de URL; categorias novas herdam nome/estado oculta/bloqueada; favoritos de canais que viraram filmes são mantidos). A reclassificação roda numa thread do executor (`Store::open_deferred` + `run_pending_upgrades`): o app abre na hora, a fonte aparece com ⟳ até terminar e a UI continua lendo o catálogo antigo até o novo valer de uma vez (medido no PC com a lista de 296 mil itens: ~40 s, banco de 68,1 para 57,4 MB; num aparelho fraco leva bem mais, uma única vez). Novas atualizações da fonte já importam classificado.

**Paginação por cursor.** As listas usam `WHERE position > último ... LIMIT n` (índices `idx_*_pos` e `idx_*_cat`), sem `OFFSET`: o custo de uma página não depende de quão fundo ela está. `ItemsPage.next_cursor` (texto opaco: `p<posição>` ou, na ordem por nota, a tupla `r<sem nota>.<-nota>.<-votos>.<posição>`) volta em `items_page(..., cursor, limit)`; a UI pede 100 por vez (30 no Modo leve) e para quando o cursor é `null`.

**Busca FTS5** (`fts_live`, `fts_vod`, `fts_series`; tokenizador `unicode61 remove_diacritics 2`, prefixos de 2 a 4 letras indexados): cada palavra digitada é um prefixo (`"sen"* "ane"*`), todas precisam casar, sem acento e sem caixa; nomes que começam pela busca vêm primeiro. É busca por **início de palavra** (antes era por trecho qualquer: "ball" não acha mais "Basketball"). O índice é refeito na mesma transação de cada importação.

Medido com `cargo run --release -p iptv_runtime --example db_size -- lista.m3u banco.db` (PC; lista real de 296 mil entradas, 82 MB; mediana de 5 execuções; **antes** = tudo como canal, `OFFSET`, `LIKE '%x%'`):

| | antes | depois |
| --- | --- | --- |
| Itens após importar | 296.022 canais | 3.032 ao vivo, 31.449 filmes, 6.917 séries, 261.541 episódios |
| Arquivo `.db` | 68,1 MB | 60,9 MB (o FTS5 custa ~4 MB e os índices `*_pos` ~2,7 MB) |
| Importação (SQLite, PC) | 13,0 s | 8,2 s |
| Pico de memória da importação (PC) | 622 MB | 211 MB |
| Primeira página de 100 | 310 ms | 0,6 ms |
| Página do meio / última (`OFFSET` 150 mil+) | 6.900 / 6.500 ms | 0,6 / 0,5 ms (filmes: `OFFSET` levaria 144 / 215 ms) |
| Página de uma categoria | n/d | 0,2 a 0,5 ms |
| Página por nota (31 mil filmes; 7 mil séries) | n/d | 37 ms; 7 ms |
| Busca "<nome de canal>" / "ação" / "<título de série>" (canais+filmes+séries) | 646 / 719 / 862 ms | 1,5 / 0,7 / 0,7 ms |
| Busca "amor" / "the" / 1 letra | 778 / 831 / 1.435 ms | 14 / 11 / 51 ms |

## Limitações conhecidas

- **Áudio AC-3/E-AC-3/DTS por software**: os dois flavors (`gms` e `foss`) compilam a extensão `:decoder_ffmpeg` do AndroidX Media3 1.5.1 (**Apache-2.0**) ligada à biblioteca dinâmica `libffmpegJNI.so` compilada a partir do tarball oficial do FFmpeg `6.0.1` (`LGPL-2.1-or-later`, SHA-256 `9b16b8731d78e596b4be0d720428ca42df642bb2d78342881ff7f5bc29fc9623`) por `tools/compilar_ffmpeg_android.py` (configuração mínima com `--disable-everything`, `--disable-programs`, `--disable-network`, só decodificadores de áudio `ac3`, `eac3`, `dca`, `truehd`, `mlp`, `aac`, `mp3`, `flac`, `alac`, `opus`, `vorbis`, sem GPL nem nonfree), ligada em `TarsioRenderersFactory`. Por padrão (`passthrough = false`, conforme o rótulo `"Áudio passthrough: Desligado"`), o áudio é decodificado no aparelho ou pelo FFmpeg para PCM (passando pelo `TarsioAudioProcessor`); com `passthrough = true`, o bitstream vai direto quando o HDMI/aparelho anuncia o formato. A preferência `sw_audio_decoder` do núcleo (`EXTENSION_RENDERER_MODE_PREFER`, FFmpeg antes do aparelho) já está ligada na fábrica, ainda sem botão na interface. Toda release distribuindo o APK arquiva junto o tarball `ffmpeg-6.0.1.tar.xz`, o script `compilar_ffmpeg_android.py` e as instruções de recompilação/troca da `.so` (`empacotar_release_android.py`) para cumprir a LGPL-2.1. Validação em aparelho real sem decodificador nativo fica pendente.
- **Pareamento pelo celular** (servidor HTTP local para enviar a configuração) não foi implementado; use exportar/importar JSON (arquivo em `Android/data/io.github.gustavohpinheiro.tarsio/files/`, acessível por `adb pull/push`).
- Importar configuração lê um caminho de arquivo local (sem seletor de arquivos do sistema, que muitas TVs não têm).
- O desbloqueio de categoria por PIN é permanente até bloquear de novo em Configurações.
- Catch-up e EPG dependem de a fonte fornecer `tvg-id`/XMLTV; nada é baixado de EPG sem o usuário informar a URL.
- A entrada de número de canal e o zapping são lógica Kotlin (testada em JUnit) e não passam pelo reduzidor Rust.
- Playlists com credenciais embutidas na URL (M3U) ficam no banco local em texto (agora só na tabela `url_prefixes`, ver "Banco de dados compacto"); só senhas Xtream vão ao Keystore.
- Desempenho de parse de listas de ~80 MB no aparelho real não foi medido nesta fase.

## Verificação no emulador

Testado em AVD `tv33` (Android TV API 33, x86, 1080p): instala, abre o onboarding, adiciona uma M3U por URL (campo de texto + D-pad), lista em Ao vivo e reproduz HLS (stream de teste público `test-streams.mux.dev`). Para testar de novo: `adb install -r app/build/outputs/apk/gms/debug/app-gms-debug.apk` (ou `foss`). O emulador alcança o PC em `10.0.2.2`.

M3U classificada (lista sintética servida do PC em `http://10.0.2.2:8099/lista.m3u`, com 5 canais, 36 filmes e 3 séries; os streams `/live/`, `/movie/` e `/series/` redirecionam para o HLS público de demonstração): Filmes e Séries populados, série com 3 temporadas e episódios, busca sem acento ("melodie" acha "Mélodie Marais"), reprodução de um episódio e Continuar assistindo.


Servidor próprio: consulte o [guia do retransmissor](../relay/README.md).

Endereço do Worker nos builds: se `VITE_RELAY_URL` (Tizen) ou `TARSIO_RELAY_URL` (Android) não estiver no ambiente, o build lê `<raiz do repositório>/.tarsio-local/relay.env` (fora do Git), com uma linha `TARSIO_RELAY_URL=<endereço>`. Sem variável nem arquivo, o build sai sem pareamento com o celular e sem TMDb automático. O endereço nunca é commitado nem impresso.
