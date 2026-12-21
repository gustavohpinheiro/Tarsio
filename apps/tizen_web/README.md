# Tarsio para Samsung Tizen (web app)

UI em TypeScript (sem framework) sobre o núcleo Rust compilado para WebAssembly (`crates/iptv_wasm`).
Plano de referência: `referência interna_plataformas_tv.md`.

## Pré-requisitos

- Node 20+ e npm; Rust estável com o alvo `wasm32-unknown-unknown`; `wasm-pack`.

## Rodar no navegador (desenvolvimento)

```bash
npm install
npm run wasm        # compila o núcleo para src/wasm (wasm-pack, --target web)
npm run dev         # http://127.0.0.1:5173
```

- O servidor de DEV oferece duas rotas que **não existem no build de produção**:
  - `/__proxy?url=...&ua=...&dns=...`: repassa GET http/https (contorna CORS; reescreve manifestos HLS para que os segmentos também passem pelo proxy, mantendo `ua` e `dns`). `dns` escolhe o resolvedor de nomes (ver "DNS próprio"). Falhas viram 502 com o cabeçalho `x-tn-error: dns|timeout|network` e uma linha no console do servidor (só host e tipo de erro, nunca o caminho com usuário/senha).
  - `/__dev/file?path=...`: serve um arquivo local do seu disco (`.m3u`, `.m3u8`, `.xml`, `.gz`), só se existir.
- **Configuração local de testes (só DEV)**: se existir `<raiz do repositório>/.tarsio-local/teste.env` (fora do Git), o servidor de DEV oferece `GET /__dev/config` (chave do TMDb, nome e existência da playlist) e `GET /__dev/playlist` (a lista, em fluxo), só para pedidos vindos de localhost; sem o arquivo respondem 404. Chaves do arquivo: `TMDB_API_KEY` e `TEST_PLAYLIST` (caminho absoluto de um `.m3u` local). Na primeira execução **sem fontes**, o app (apenas com `npm run dev`; o código sai do build de produção) adiciona a playlist como "Playlist de teste (DEV)" pelo mesmo caminho do arquivo local importado e guarda a chave no cofre de segredos. A chave nunca é impressa nem registrada.
- Em Configurações > Fontes: "Arquivo M3U local (dev)" aceita um caminho do disco (ou abre o seletor de arquivos do navegador).
- No navegador o vídeo usa `<video>` + hls.js (HLS) e mpegts.js (MPEG-TS). Streams `http://` só tocam via proxy em DEV.
- Teclado do PC: setas, Enter (OK), Backspace/Esc (voltar), F1–F4 (cores), PgUp/PgDn (CH±), 0–9, Espaço (play/pause), I (info), M (menu de faixas). Dentro de um campo de texto só Enter, Esc, cima e baixo navegam; o resto digita.
- Mouse: ver "Mouse e ponteiro".

## Testes e build

```bash
npm test            # vitest: teclas, virtualização, executor de efeitos (fetch simulado), textos, armazenamento,
                    # DNS/DoH, servidor alternativo, mensagens de erro, retomada, busca em categoria, imagens, benchmark
npm run wasm:node   # (uma vez) gera o wasm alvo Node para o teste de integração de 100k canais
npm run build       # tsc + vite build -> dist/ (ES2017, bundle IIFE)
cd ../../codigo && cargo test -p iptv_wasm && cargo clippy -p iptv_wasm --all-targets -- -D warnings
```

O teste de integração (`tests/wasm.integration.test.ts`) gera uma playlist sintética de 100 mil entradas e é
pulado se `tests/wasm-node` não existir. O benchmark (`tests/bench.test.ts`, mesmo requisito) monta um catálogo
sintético de 300 mil itens (100k canais, 120k filmes, 80k séries) e imprime no console (`BENCH {...}`) os tempos de
carga, página de 100 itens, busca no índice, varredura e filtro por categoria; falha se passar dos orçamentos.

## Empacotar para a TV

1. `npm run build && npm run package:tizen` copia `dist/` + `tizen/config.xml` para `build/wgt/` (troca o
   `<script type="module">` por script clássico, porque `file://` bloqueia módulos).
2. Instale o **Tizen Studio** (com *Samsung TV Extensions*). No **Certificate Manager** crie um perfil de certificado
   Samsung (conta Samsung; o certificado de distribuidor precisa incluir o DUID da sua TV).
3. Na TV: *Apps* > digite `12345` > ative **Developer mode** e informe o IP do seu PC; reinicie a TV.
4. No **Device Manager** (ou `sdb connect <ip-da-tv>`) conecte à TV.
5. Gere o pacote (não executado por este projeto; exige o seu certificado):
   ```bash
   tizen package -t wgt -s <perfil> -- build/wgt
   tizen install -n Tarsio.wgt -t <alvo>      # alvo: veja `sdb devices`
   tizen run -p TarsioIPTV.Tarsio -t <alvo>
   ```

`package` do widget é `TarsioIPTV` (`TarsioIPTV.Tarsio`) e `id` é `https://github.com/gustavohpinheiro/Tarsio`.

## Testar na TV

Os scripts em `devtools/tv/*.mjs` (Node 24+, sem dependências) automatizam o ciclo de build, instalação e depuração via CDP na TV Samsung (Tizen).

### Configuração (`.tarsio-local/tv.env`, fora do Git)

Crie `<raiz do repositório>/.tarsio-local/tv.env` (ou passe por variáveis de ambiente):

- `TV_TARGET`: endereço IP e porta do SDB da TV (ex.: `192.168.1.100:26101`).
- `TV_CERT_PROFILE`: nome do perfil de certificado criado no *Certificate Manager* (ex.: `TV_QUARTO`).
- `TIZEN_HOME`: pasta do Tizen Studio (padrão no Windows: `C:\tizen-studio`).
- `JAVA_HOME`: JDK usado pelo `tizen.bat` (padrão: `<TIZEN_HOME>\jdk`).
- `PC_IP`: IP do PC na rede local (opcional; detectado automaticamente para montar `TN_TEST_PLAYLIST_URL`).

Qualquer ocorrência de `TMDB_API_KEY` (lida de `.tarsio-local/teste.env` apenas para filtro) é mascarada como `***` na saída dos comandos.

### Comandos

```bash
npm run build:legacy                      # gera o wasm MVP obrigatório para a TV (src/wasm-legacy/)
npm run tv:deploy                         # build (--mode teste), empacota, instala, abre debug e encaminha CDP 9222
npm run tv:deploy -- --dry-run            # mostra os comandos sem executar nada na TV
npm run tv:eval -- "document.title"       # avalia expressão JS (ou --file script.js) via CDP
npm run tv:key -- ok right right back     # envia teclas lógicas do controle (ver src/input/keys.ts)
npm run tv:logs -- 10                     # imprime console e exceções da TV por 10 s (0 = contínuo)
npm run tv:shot -- saida.png              # gera PNG 1920x1080 do palco (#stage) via window.__tnSnapshot()
```

Se usar playlist local no build de teste, mantenha `TN_SKIP_BUILD=1 npm run teste:tv` em outro terminal para servir `/playlist.m3u` na porta `8765`.

### Fluxo e limitações conhecidas

1. `tv:deploy` exige `src/wasm-legacy/iptv_wasm_bg.wasm` (gerado por `npm run build:legacy`), roda `vite build --mode teste`, `node scripts/package-tizen.mjs`, `tizen.bat package` em `build/`, renomeia o `.wgt` gerado para `Tarsio.wgt`, conecta com `sdb connect`, instala, encerra o app anterior (`kill TarsioIPTV`), abre em depuração (`debug TarsioIPTV.Tarsio`, repetindo uma vez se responder `closed`) e faz `sdb forward tcp:9222 tcp:<porta>`.
2. **Teclas via CDP**: `Input.dispatchKeyEvent` do CDP não chega ao listener da aplicação na Tizen 6.5. Por isso `tv:key` despacha `new KeyboardEvent('keydown')` em `window` com `keyCode` e `which` redefinidos via `Object.defineProperty`.
3. **Captura de tela (`tv:shot`)**: `Page.captureScreenshot` do CDP **não funciona** nesta TV (trava o depurador). Em builds `dev` e `--mode teste`, `window.__tnSnapshot()` desenha a árvore DOM visível de `#stage` (1920×1080) num `<canvas>` próprio (compatível com Chromium 85) e devolve o PNG; essa função é removida do build de produção (`npm run build`).
4. **Vídeo, `background-image` e capas sem CORS**: o vídeo do AVPlay fica num plano de hardware abaixo da página, então não aparece no snapshot. Imagens `<img>` e `background-image: url(...)` simples já em cache de outra origem sem cabeçalho CORS (`Access-Control-Allow-Origin`) sujariam o canvas e impediriam `toDataURL()`; o snapshot testa cada imagem num canvas de prova 1×1 e, quando bloqueada, desenha um retângulo "capa" com o texto `alt` ou a URL encurtada. Gradientes CSS (`linear-gradient`) não são desenhados.
5. **Prévia do casamento IMDb**: durante "Baixando e casando…", a linha `Encontrados: X de N (Y %)` mostra quantos itens da fila já encontraram título compatível em `title.basics` (é uma prévia antes da leitura de `title.ratings` e do desempate final por votos).

## Estrutura

- `src/core/`: carga do wasm (XHR, funciona em `file://`), `Core` tipado, executor de efeitos, `Net` (fetch com tempo-limite), carga de fontes M3U/Xtream/EPG, persistência (`localStorage` versionado, IndexedDB comprimido para playlist/EPG offline: `blobs.ts`).
- `src/player/`: `PlayerAdapter`, `AvPlayAdapter` (`webapis.avplay`) e `Html5Adapter`.
- `src/input/`: mapa de teclas e `tizen.tvinputdevice.registerKey`.
- `src/ui/`: telas (Início, Ao vivo, Player, Guia, Filmes/Séries/Detalhes, Continuar assistindo, Favoritos, Busca, Configurações, Onboarding), listas/grades/faixas virtualizadas (`virtual.ts`, `rail.ts`), cartões (`cards.ts`), campo de busca (`searchfield.ts`), agendador de imagens (`img.ts`), modais.
- `src/core/`: também `dns.ts`, `altserver.ts`, `errors.ts`, `resume.ts`, `catsearch.ts` e `perf.ts` (regras puras e testadas); `devtools/dev-dns.ts` é o resolvedor DoH/UDP do proxy de DEV.

Regra de negócio fica no Rust: catálogo, busca, EPG, catch-up, favoritos/progresso, PIN, estado reativo
(`dispatch`/`snapshot`). A casca executa efeitos e desenha.

## DNS próprio

Se o provedor da lista estiver indisponível do provedor de internet/roteador, o vídeo falha com
"erro de mídia 4" (o proxy de DEV recebe `getaddrinfo ENOTFOUND`). Em **Configurações > Rede e DNS**:

| Opção | O que faz (DEV no navegador) |
| --- | --- |
| Sistema (padrão) | resolvedor do computador |
| Google (DoH) | DNS sobre HTTPS em `dns.google` (API JSON); conecta em 8.8.8.8/8.8.4.4 com `servername` |
| Cloudflare (DoH) | `cloudflare-dns.com` por 1.1.1.1/1.0.0.1 (testa o segundo IP se o primeiro estiver bloqueado) |
| Personalizado | um IPv4 de resolvedor (`dns.Resolver#setServers`) ou uma URL DoH `https://...` |

- O proxy aceita `dns=google|cloudflare|ip:8.8.8.8|doh:<url>` e usa o resolvedor no primeiro pedido **e em todos os
  redirecionamentos**; respostas ficam em cache pelo TTL; o parâmetro é mantido ao reescrever manifestos HLS.
  A escolha vale também para o download de playlist/EPG em DEV (`Net.resolve` acrescenta `&dns=`).
- **Na TV (Tizen) um app web não troca o resolvedor do AVPlay.** Lá a tela mostra a instrução: *Configurações > Geral >
  Rede > Status da rede > Configurações de IP > DNS manual: 8.8.8.8*, e sugere o servidor alternativo abaixo.
- **Servidor alternativo** (por fonte): em *Fontes*, OK na fonte > "Servidor alternativo…" (ou campo opcional ao
  adicionar). Aceita `host`, `host:porta` ou URL base; troca esquema+host+porta das URLs de playlist e de stream
  daquela fonte (caminho, consulta e credenciais do caminho ficam). Itens de listas M3U têm id em hash, então a
  fonte é achada pelo host dos streams guardado quando a lista é carregada; em Xtream, pelo id e pela URL-base.
  Fica nas preferências da casca (o núcleo Rust não conhece o campo).
- Erros de reprodução viram texto em português ("Não foi possível acessar o servidor (DNS). Tente outro DNS em
  Configurações."). Em DEV, depois de um erro de mídia o player consulta o proxy e, se ele respondeu
  `x-tn-error: dns`, mostra a mensagem de DNS; senão o código 4 vira "formato não suportado ou servidor inacessível".
- Streams sem extensão: `/live/u/p/id` é MPEG-TS; qualquer outro caminho sem extensão é identificado pelos primeiros
  bytes (`#EXTM3U` = HLS, 0x47 a cada 188 B = MPEG-TS, senão nativo); se o servidor não deixar ler (CORS), cai no nativo.

## Mouse e ponteiro

PC e TVs com mouse (inclui o controle com ponteiro da Samsung): passar o mouse **foca** o item (sem rolar a lista),
clique = OK, roda do mouse rola listas, grades e faixas, clique direito ou o botão "← Voltar" (aparece no menu quando
o mouse é usado) = Voltar. Menu lateral, linhas de configuração, botões, campos e modais respondem a passar/clicar; no
player há play/pause, ±10 s, barra de progresso clicável (VOD), faixas e voltar; clicar no vídeo pausa/retoma. O foco
continua sendo uma só coisa (índices das telas): o mouse apenas move esse foco, então D-pad e mouse se misturam.
Apertar uma tecla esconde os controles de mouse.

## Confirmação pela capa (TMDb, opcional)

Em **Configurações > TMDb (opcional)** o usuário pode informar uma chave da API do TMDb (v3, ou token v4 que começa com `eyJ`; fica no cofre de segredos da casca, mascarada, nunca nas preferências). Com chave, os filmes/séries com capa do TMDb (`image.tmdb.org/t/p/<tam>/<arquivo>`) cujo casamento só pelo IMDb é incerto são conferidos: busca no TMDb pelo título, compara o arquivo da capa e pega o `imdb_id` (`/movie/{id}?append_to_response=external_ids`). A nota continua vindo das bases do IMDb. Sem chave nada muda.

- `src/core/tmdb.ts` (`TmdbManager`): 6 trabalhadores com limite global de 20 pedidos/s, `Retry-After` no 429 (até 6 tentativas), 401 aborta com "Chave do TMDb recusada…", outras falhas têm recuo e o item é pulado (tenta de novo na próxima vez). A lógica de cada item (`TmdbSession`) é do núcleo Rust; os pedidos passam pela mesma camada `Net` (DNS/proxy). O estado vai junto com o das notas (`imdb-state`).
- Automático (`autoCheck`): só com chave, opção ligada, notas do IMDb já buscadas alguma vez e algo a conferir; roda depois da atualização do IMDb.
- Este produto usa a API do TMDB, mas não é endossado nem certificado pelo TMDB.

## Busca

- **Ao vivo / Filmes / Séries**: barra de busca com `<input>` real (o teclado físico digita direto; no PC o cursor já
  entra no campo ao subir até ele; na TV, OK abre o IME do sistema) e o botão "Só esta categoria / Todas as
  categorias". Com espera de 180 ms (320 ms no Modo leve). O índice do núcleo devolve no máximo 200 acertos globais;
  por isso a categoria é varrida uma vez (páginas de 2 000 itens), os nomes são normalizados (sem acento, minúsculas)
  e o filtro é feito em TS (`src/core/catsearch.ts`). Categorias com mais de 60 mil itens usam o índice global
  filtrado por categoria.
- **Busca**: campo no topo, resultados em grade de pôsteres; digitar já funciona sem escolher o teclado; o teclado de
  tela continua disponível pelo botão "Teclado".

## Retomar, "Continuar assistindo" e segurança contra travamentos

- A posição do VOD é gravada em `localStorage` **de forma síncrona** a cada 5 s, ao pausar, ao sair, em erro, em
  travamento e em `visibilitychange`/`pagehide`/`beforeunload` (também no esconder do app da TV): um desligamento
  perde no máximo 5 s.
- Ao abrir um item com ≥ 30 s assistidos: pergunta "Continuar de 12:34" (padrão) ou "Do início". Os botões do
  detalhe e "Continuar assistindo" já escolhem direto.
- Queda de rede durante a reprodução: 3 tentativas (1, 3 e 8 s) retomando da última posição, com "Reconectando…" na
  tela. Travado por mais de 25 s também conta como queda.
- ≥ 95 % = concluído (some da lista; episódio oferece o próximo, inclusive da temporada seguinte).
- Canais ao vivo: o último canal é lembrado e oferecido ao abrir o app (opção em Idioma/aparência); "Canais
  recentes" aparece no Início.
- **Continuar assistindo** é uma entrada do menu e a primeira faixa do Início: itens em andamento (≥ 30 s e < 95 %),
  mais recentes primeiro, pôster + barra de progresso + "S1E3" nos episódios; OK retoma, Vermelho (ou o ✕ no cartão)
  remove da lista. Persistido em `tarsio:resume` (até 200 itens).

## Modo leve e desempenho em TVs antigas

"Modo leve" (Configurações > Idioma/aparência) liga sozinho na primeira execução em build wasm legado,
`navigator.deviceMemory <= 1` ou Tizen <= 4.0 (`src/core/perf.ts`). No Modo leve: sem transições/animações, sombras,
gradientes nem escala de foco (só contorno), sem pôsteres nas grades e sem logos nas listas (só no item focado), sem
prévia de vídeo, sem imagem de fundo no Início, páginas menores (40 itens, 6 em cache) e 2 imagens simultâneas.

Em qualquer modo: toda lista/grade/faixa é virtualizada (só o que cabe na tela + 1 linha de folga existe no DOM; as
células são recicladas); mover o foco dentro da janela troca a classe de duas células (sem layout); o deslocamento é
por `transform`; imagens são agendadas (`src/ui/img.ts`: no máximo 4 por vez, a mais recente primeiro, canceladas ao
sair da tela, cache LRU das URLs já carregadas, `decoding=async` com largura/altura fixas — a TV não redimensiona
imagens remotas, então o ganho vem de não decodificar o que não aparece).
Medido no navegador de DEV com um catálogo de 300 mil itens: tecla -> layout p95 <= 4,3 ms (máx. 5,9 ms).

## Armazenamento compacto e memória (TVs de 1 GB)

Medido com uma lista real de ~296 mil entradas (82 MB de texto; ~3 mil canais, 31 mil filmes, 7 mil séries e 261 mil episódios), no Chrome 64-bit (headless) e no wasm alvo Node:

| | antes | depois |
| --- | --- | --- |
| Bytes da playlist no IndexedDB | 81,7 MB | **6,6 MB** (gzip nível 1) |
| Memória linear do wasm (nunca encolhe) | 198 MB | **58,6 MB** (normal e legado) |
| Heap do JS com a lista carregada | ~80 MB | ~9 MB |
| Início a frio (ler do IndexedDB + carregar o catálogo, PC) | 1,86–1,96 s | 1,44–1,81 s (normal), 1,93–2,11 s (legado) |
| Busca (5 termos) / página de categoria | 0,8–2,2 ms / 0,6–0,9 ms | 0,8–2,1 ms / 0,6–1,0 ms |

- **Blobs comprimidos** (`src/core/blobs.ts`, `crates/iptv_wasm/src/blob.rs`): playlist, upload de arquivo, JSON do Xtream, EPG e estado do IMDb são gravados como `T N Z <codec>` + gzip (nível 1: ~12x menor, 0,2 s para 82 MB no PC; o nível 6 só ganha ~17% e custa 4x). A compressão é feita pelo núcleo Rust (`Packer`), que funciona nos dois builds wasm; `CompressionStream` não é usado porque as TVs antigas não o têm. Entrada que já é gzip (XMLTV `.gz`) é guardada como veio (codec 0). Blobs antigos, sem cabeçalho, continuam legíveis: a playlist é regravada comprimida em segundo plano na primeira carga; os demais blobs (Xtream, EPG, estado do IMDb) no próximo salvamento.
- **Download em fluxo**: os pedaços vindos da rede vão direto ao `Packer`; os 80 MB de texto nunca existem inteiros no JavaScript. Só depois do download completo o núcleo descomprime e analisa tudo numa chamada (`load_m3u_packed`), então a troca do catálogo continua atômica para a UI. Falha no meio do download não mexe no catálogo nem no cache.
- **Carga do catálogo em fluxo** (`load_m3u_begin/push/end`, `load_m3u_packed`): o texto é analisado em blocos de 512 KB (corte antes de `#EXTINF`), então o pico transitório do parser é pequeno e a lista nunca é copiada inteira para a memória do wasm.
- **Episódios compactos** (`crates/iptv_wasm/src/eps.rs`): cada episódio de uma fonte M3U é um registro de 28 bytes (título e sufixo da URL num arenal de texto; o prefixo `http://host/series/usuário/senha/` fica uma única vez numa tabela). O `Episode` completo (id, URL, extensão) é remontado só para a série aberta. Episódios do Xtream (carregados por série sob demanda) seguem em forma completa.
- **`localStorage`**: continua síncrono e pequeno. O progresso passou de `{"pos":..,"dur":..,"at":..}` para `[pos,dur,at]` (o formato antigo ainda é lido) e `tarsio:user` deixou de ser um JSON escapado dentro de outro JSON.
- Medir de novo: `npm run wasm:node && node devtools/measure-memory.cjs tests/wasm-node lista.m3u packed` (modos `plain`, `stream`, `packed`). Na TV real não foi medido (sem aparelho): o ganho esperado de leitura vem de trocar 82 MB por 6,6 MB lidos da memória flash; a descompressão custa ~0,15 s no PC.

## Notas do IMDb

Mesma regra do app Android (`crates/iptv_ratings`, compilada nos dois wasm): selo "★ 7.8" nos cartões (também no Modo leve), "★ 7.8 · 151 mil votos · IMDb" nos detalhes, botão **Ordem: padrão / melhor nota / nota 7+** em Filmes e Séries, e **Configurações > Notas do IMDb** (buscar/atualizar com progresso e cancelar, "Refazer casamento", atualização semanal automática). Só as bases públicas não comerciais de <https://datasets.imdbws.com/>. *Informações cortesia do IMDb (https://www.imdb.com). Usado com permissão.* — uso pessoal e não comercial.

- **Primeira busca (a pedido)**: ~770 MB em fluxo (`fetch` + `ReadableStream` -> `ImdbJob.push(chunk)` no wasm, que descompacta o gzip e só retém os candidatos; nada fica guardado). Sem fluxo (Tizen antigo) a casca baixa por pedidos `Range` de 8 MB (`XMLHttpRequest`). Memória do wasm medida: 2 MB de base + tabelas de ~45 mil títulos (<10 MB) com a lista real de 27 mil itens.
- **Depois**: o job semanal baixa **só `title.ratings`** (~9 MB; `If-None-Match`/`If-Modified-Since`, "não modificado" = 0 MB de corpo) e atualiza nota/votos dos ids já casados. Itens novos entram na fila ("sem nota ainda") e só disparam a passagem completa a pedido, ou sozinha no máx. a cada 30 dias com 25+ itens na fila. Não há índice local na Samsung (padrão). Cache positivo/negativo em IndexedDB (`imdb-state`, ~3 MB para 21 mil notas) e metadados em `localStorage` (`tarsio:imdb`).
- **DEV**: os downloads passam por `/__proxy` (respeita o DNS escolhido; o proxy repassa `Range`, `If-None-Match` e `If-Modified-Since`). Em Configurações > Notas do IMDb aparece **Pasta local das bases IMDb (dev)**: com os `.gz` já baixados num diretório do PC (`/__dev/file` serve `.gz`), o job lê de lá em vez da rede.
- **Samsung**: o `fetch` entre origens a `datasets.imdbws.com` depende de `<access origin="https://datasets.imdbws.com" subdomains="true"/>` em `tizen/config.xml` (já incluído; o `*` existente já cobre, mas a entrada explícita documenta a dependência). **Não verificado em TV real** (CORS do S3 do IMDb, fluxo de resposta e tempo de execução do wasm legado na TV não foram testados); no wasm legado o fallback por `Range` é a rota esperada.

## Limitações e riscos

- **Compatibilidade de WebAssembly (dois builds)**: o build normal (`npm run wasm`) usa reference types, bulk
  memory, sign-ext e multivalue (Chromium 96+; Tizen 6.5 / TVs 2022+). Para TVs mais antigas há o build **legado**
  (WebAssembly MVP puro): `npm run build:legacy` (gera `src/wasm-legacy/`; requer `rustup component add rust-src`;
  usa `RUSTC_BOOTSTRAP=1 -Zbuild-std` com `-C target-cpu=mvp` e verifica que não sobrou instrução pós-MVP).
  Rode `npm run wasm && npm run build:legacy && npm run build`: o pacote leva os dois `.wasm` e, na TV, o app
  valida módulos mínimos com `WebAssembly.validate` (`src/core/wasmfeatures.ts`) e carrega o adequado. Se o build
  legado não estiver no pacote, uma TV antiga mostra mensagem clara dizendo o que falta. TVs sem WebAssembly
  (Tizen < 5.0, Chromium < 57) mostram aviso e não são suportadas. O build legado foi verificado só estaticamente
  (sem instruções pós-MVP, `WebAssembly.validate` ok); não foi testado em TV física.
- Senhas Xtream ficam no `localStorage` do widget (não há cofre nativo no Tizen); a exportação de configuração nunca as inclui.
- `User-Agent` personalizado só vale para o AVPlay (propriedade do stream) e para o proxy de DEV; `fetch` da TV não permite alterá-lo.
- Passthrough de áudio e legendas externas dependem do firmware; a opção é repassada, sem garantia.
- Parental: o PIN é um *hash* com sal simples (proteção doméstica, não segurança forte).
- Memória: playlists enormes são analisadas em blocos de 4 MB; a TV ainda precisa guardar o catálogo (~300 B/canal).
- Pareamento por celular (servidor local) não existe na web; use exportar/importar.


Servidor próprio: consulte o [guia do retransmissor](../relay/README.md).

Endereço do Worker nos builds: se `VITE_RELAY_URL` (Tizen) ou `TARSIO_RELAY_URL` (Android) não estiver no ambiente, o build lê `<raiz do repositório>/.tarsio-local/relay.env` (fora do Git), com uma linha `VITE_RELAY_URL=<endereço>`. Sem variável nem arquivo, o build sai sem pareamento com o celular e sem TMDb automático. O endereço nunca é commitado nem impresso.

### Posição do vídeo AVPlay

No Tizen 5.x, o modo automático divide x e y por dois antes de `setDisplayRect`, preservando largura e altura. Na QN50Q60T (Tizen 5.5, tela 1920×1080), a prévia (1313, 53, 546, 307) só tocava áudio; (657, 27, 546, 307) encaixou na TV, enquanto tela cheia permaneceu normal. Em Configurações > Player é possível escolher Automático, Normal ou Compatível (TV 2020).
