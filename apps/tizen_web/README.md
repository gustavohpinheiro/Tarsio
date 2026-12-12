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
  - `/__proxy?url=...&ua=...`: repassa GET http/https (contorna CORS; reescreve manifestos HLS para que os segmentos também passem pelo proxy).
  - `/__dev/file?path=...`: serve um arquivo local do seu disco (`.m3u`, `.m3u8`, `.xml`, `.gz`), só se existir.
- Em Configurações > Fontes: "Arquivo M3U local (dev)" aceita um caminho do disco (ou abre o seletor de arquivos do navegador).
- No navegador o vídeo usa `<video>` + hls.js (HLS) e mpegts.js (MPEG-TS). Streams `http://` só tocam via proxy em DEV.
- Teclado do PC: setas, Enter (OK), Backspace/Esc (voltar), F1–F4 (cores), PgUp/PgDn (CH±), 0–9, Espaço (play/pause), I (info), M (menu de faixas).

## Testes e build

```bash
npm test            # vitest: teclas, virtualização, executor de efeitos (fetch simulado), textos, armazenamento
npm run wasm:node   # (uma vez) gera o wasm alvo Node para o teste de integração de 100k canais
npm run build       # tsc + vite build -> dist/ (ES2017, bundle IIFE)
cd ../../codigo && cargo test -p iptv_wasm && cargo clippy -p iptv_wasm --all-targets -- -D warnings
```

O teste de integração (`tests/wasm.integration.test.ts`) gera uma playlist sintética de 100 mil entradas e é
pulado se `tests/wasm-node` não existir.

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
   tizen run -p Tarsio -t <alvo>
   ```

`id`/`package` do widget são fictícios (`Tarsio`); troque-os se for publicar.

## Estrutura

- `src/core/`: carga do wasm (XHR, funciona em `file://`), `Core` tipado, executor de efeitos, `Net` (fetch com tempo-limite), carga de fontes M3U/Xtream/EPG, persistência (`localStorage` versionado, IndexedDB para playlist/EPG offline).
- `src/player/`: `PlayerAdapter`, `AvPlayAdapter` (`webapis.avplay`) e `Html5Adapter`.
- `src/input/`: mapa de teclas e `tizen.tvinputdevice.registerKey`.
- `src/ui/`: telas (Início, Ao vivo, Player, Guia, Filmes/Séries/Detalhes, Favoritos, Busca, Configurações, Onboarding), listas virtualizadas, modais.

Regra de negócio fica no Rust: catálogo, busca, EPG, catch-up, favoritos/progresso, PIN, estado reativo
(`dispatch`/`snapshot`). A casca executa efeitos e desenha.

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
