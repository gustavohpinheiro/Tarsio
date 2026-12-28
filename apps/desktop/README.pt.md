# Tarsio para Windows, Linux e macOS

Português | [English](README.md) | [Español](README.es.md)

Uma casca fina em [Tauri 2](https://tauri.app), no mesmo modelo do app Android: a interface web de
[`apps/tizen_web`](../tizen_web), o núcleo Rust nativo atrás da ponte `TarsioCore` (dependência por caminho de
`iptv_ffi`, sem UniFFI) e o [libmpv](https://mpv.io) atrás da ponte `TarsioNative`. Nenhuma tela e nenhuma regra de
negócio é escrita aqui.

## Situação

| Sistema | Vídeo | Estado |
| --- | --- | --- |
| Windows 10/11 x64 | atrás da interface transparente | compilado e testado à mão |
| Linux | em janela própria (teclas do mpv) | previsto só para compilar no workflow; nunca executado |
| macOS 15+, só Apple Silicon | em janela própria | previsto só para compilar no workflow; nunca executado, vídeo duvidoso |

Por que não há plano de vídeo fora do Windows: o WebKitGTK desenha na própria janela, então uma janela X11 filha
cobriria a página (e o Wayland não tem isso); no macOS o libmpv não desenha com segurança numa vista alheia. Nos dois
é preciso a [render API](https://github.com/mpv-player/mpv/blob/master/include/mpv/render.h) do mpv com uma superfície
OpenGL sob o WebView, que ainda não foi escrita.

Macs Intel ficam de fora: não há libmpv fixado para eles (o Homebrew não publica pacotes Intel do mpv atual).
Fora do Windows (libmpv sem libcurl), buscar num filme pode manter uma conexão a mais por um instante, enquanto tocar
HLS ao vivo num servidor que ignora `Connection: close` mantém a conexão extra durante toda a reprodução (HTTP do
FFmpeg); trocas normais de canal reaproveitam a janela do mpv sem recriá-la. No Windows (libcurl), filmes, séries e HLS
ao vivo de mesma origem reutilizam uma única conexão persistente, e a instância do mpv é aposentada após erro, fim
normal, parada ou troca de canal para que o pool ocioso do libcurl seja fechado. Fluxos TS ao vivo e URLs ao vivo
ilegíveis ou opacas mantêm o HTTP sem busca do FFmpeg (`curl-enabled=no`) para nunca sofrer busca. Antes de abrir HLS
ao vivo, o núcleo lê a playlist sequencialmente — e, quando uma mestre escolhe uma variante, lê também a variante
escolhida — fechando cada conexão e seguindo redirecionamentos; entrega ao mpv o endereço final (guardando o original
como fallback único em qualquer falha antes do primeiro quadro, aberto diretamente sem reler) e ativa libcurl apenas
quando segmentos, chaves e mapa de inicialização ficam no mesmo esquema, host e porta do endereço final.
Variantes e playlists de origem dividida ou ilegíveis — bem como mestres abertas sem variante escolhida (legendas,
câmeras, variáveis ou áudio apenas em faixa separada) — seguem no HTTP do FFmpeg para servidores comuns fecharem cada
socket da lista antes dos segmentos. Para filmes e séries, só a playlist mestre é pré-lida (variantes não são sondadas
à parte). Limites conhecidos: filmes e séries não são pré-lidos como mídia direta (para o painel não contar dois
acessos), portanto um filme redirecionado para outro host/porta mantém os dois sockets; do mesmo modo, um segmento HLS
que redirecione sozinho para outro host/porta abre um segundo socket com libcurl ativo. HLS e DASH são baixados um
segmento por vez. Uma playlist mestre HLS escolhe a qualidade de maior banda que cabe na tela, com codec suportado e
o áudio junto. Na dúvida (faixas de legenda ou de câmera, variáveis) o app abre a própria mestre: em servidores comuns
que honram `Connection: close`, as listas e legendas sequenciais fecham antes dos segmentos (uma conexão); já em
servidores que ignoram `Connection: close`, em servidores lentos que ainda enviam vídeo quando a legenda é pedida ou
quando o áudio só existe em faixa separada, são duas conexões, como em todo player.

Ainda não há: gravação (escondida), Chromecast, busca por voz.

## Compilar

Requisitos: Rust estável, Node 22+, `wasm-pack`. No Windows, também o runtime do WebView2 (já vem no Windows 11). No
Linux, `libwebkit2gtk-4.1-dev librsvg2-dev libdbus-1-dev libxdo-dev patchelf` para compilar e `libmpv2` (ou
`libmpv1`) para executar.

```bash
cd apps/tizen_web && npm ci && npm run wasm && npm run build    # a interface (defina VITE_RELAY_URL do seu servidor)
cd ../desktop && npm ci
npm run libmpv                  # Windows: baixa o libmpv fixado para vendor/ (SHA-256 conferido)
cargo test                      # no Windows, inclui testes com o libmpv de verdade
npm test                        # o script injetado, os arquivos de bloqueio, o workflow
# macOS: python3 scripts/macos_libmpv.py fetch "$PWD/vendor/macos" e acrescente --config vendor/tauri.frameworks.json
npm run build                   # instalador NSIS, .deb e AppImage, ou .dmg
node scripts/package-zip.mjs    # Windows: .zip portátil
```

O workflow `Desktop packages` (manual, `.github/workflows/desktop.yml`) gera todos como artefatos e não publica nada.

## Como usar

Abra uma lista com `Ctrl+O`, arrastando um arquivo `.m3u`/`.m3u8` para a janela, pela tela de fontes do app ou pela
tela de primeiro uso. A janela desenha a própria barra de título (sem menu; o macOS mantém o menu mínimo do sistema).

| Tecla | Ação |
| --- | --- |
| setas, Enter, Backspace | mover, escolher, voltar (Alt+Esquerda e o botão voltar do mouse também voltam) |
| Espaço | tocar / pausar |
| F, F11, duplo clique | tela cheia |
| Esc | sair da tela cheia; fora dela, voltar |
| Tab, Shift+Tab | passar entre os controles |
| Ctrl+Q | fechar |
| M, `+`, `-` | mudo e volume, durante a reprodução |
| `[`, `]` | velocidade, em filmes e séries |

As letras ficam com a página onde ela espera digitação (busca, catálogo, diálogos e campos de texto).

Os dados ficam em `%APPDATA%\io.github.gustavohpinheiro.tarsio`, `~/.local/share/io.github.gustavohpinheiro.tarsio`
ou `~/Library/Application Support/io.github.gustavohpinheiro.tarsio`; `TARSIO_DATA_DIR` muda a pasta. As senhas vão
para o Credential Manager, o Secret Service ou o Keychain; sem cofre o app avisa e não as guarda.

## Pacotes sem assinatura

Os pacotes não são assinados com certificado pago.

- **Windows:** o SmartScreen mostra "O Windows protegeu o computador". Escolha *Mais informações* > *Executar assim
  mesmo*.
- **macOS:** o Gatekeeper não deixa abrir. Mova o app para Aplicativos, tente abrir e depois use *Ajustes do Sistema*
  > *Privacidade e Segurança* > *Abrir Mesmo Assim*.

## Desinstalar (Windows)

O desinstalador mantém os seus dados, a menos que você marque a caixa que os apaga. Nos dois casos, as senhas já
guardadas continuam no Credential Manager (entradas de `io.github.gustavohpinheiro.tarsio`): apague-as lá se não as
quiser mais. A versão `.zip` usa a mesma pasta de dados da instalada, então apagar os dados também remove as fontes e
os ajustes dela. Uma pasta indicada por `TARSIO_DATA_DIR` nunca é tocada.

## Segurança

A página não recebe nenhuma permissão de IPC do Tauri. Tudo é servido na origem do próprio app (`tarsio`), navegar
para fora e abrir janelas é recusado, e a política de conteúdo só aceita scripts do app. O reprodutor abre apenas
endereços de rede, sem arquivos de configuração, scripts nem `ytdl` do mpv. O FFmpeg recebe uma lista de protocolos
sem `file`, para que uma lista HLS, DASH ou M3U remota não leia arquivos locais nem alcance um compartilhamento de rede.
O único arquivo local lido é a lista que você escolhe, e quem a lê é o núcleo, não o reprodutor.

## Servidor (pareamento e conta)

Compile com `VITE_RELAY_URL` apontando para o seu servidor (`https`). O servidor aceita a origem do app de computador no
papel de TV.

## libmpv

O **`.dmg` ainda não pode ser publicado**: é preciso anexar também os fontes das bibliotecas do Homebrew que vão dentro
dele, e nenhum script os reúne. No pacote de fontes do Windows a maioria dos commits é uma melhor estimativa,
`amf-headers` e `angle-headers` levam só os cabeçalhos, e o `subrandr` vai com os crates Rust.

Antes de publicar os pacotes do Windows, anexe os fontes: `python scripts/libmpv_sources.py bundle <pasta>` (o
workflow também os gera). Se o download sumir, aponte `TARSIO_LIBMPV_ARCHIVE` para a cópia arquivada do `.7z` dessa
pasta. Os textos de licença são instalados junto do programa e citados em *Configurações* > *Sobre*.

Os pacotes do Windows levam o `libmpv-2.dll` das compilações de shinchiro listadas em <https://mpv.io/installation/>
(versão e SHA-256 em [`scripts/fetch-libmpv.mjs`](scripts/fetch-libmpv.mjs)); é software GPL, como o Tarsio. Veja
[`THIRD_PARTY_NOTICES.md`](../../THIRD_PARTY_NOTICES.md).
