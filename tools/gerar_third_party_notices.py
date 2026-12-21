#!/usr/bin/env python3
"""Gera THIRD_PARTY_NOTICES.md a partir dos arquivos de bloqueio (Cargo.lock, package-lock.json).

Uso: python tools/gerar_third_party_notices.py [--verificar]

- Rust: `cargo metadata` (só dependências normais e de build, alcançáveis dos crates do projeto).
- npm: `package-lock.json` do app web (dependências de produção) e do relay (resumo).
- Android/Gradle, fontes e dados: seção fixa abaixo (mantida à mão), exceto a extensão FFmpeg do Media3: a versão
  vem de `apps/android_tv/app/build.gradle.kts` e a licença composta (Apache-2.0 AND LGPL-2.1-or-later) passa pela
  mesma verificação de compatibilidade.
- Falha (código 2) se encontrar uma licença fora da lista de compatíveis com GPL-3.0-or-later.
- Com --verificar não escreve; falha se o arquivo estiver desatualizado.
"""
from __future__ import annotations

import argparse
import collections
import json
import re
import subprocess
import sys
from pathlib import Path


def achar_raiz() -> Path:
    p = Path(__file__).resolve().parent
    while p != p.parent:
        if (p / "codigo" / "Cargo.toml").is_file():
            return p
        p = p.parent
    raise SystemExit("não achei a pasta com codigo/Cargo.toml")


RAIZ = achar_raiz()

# Licenças SPDX aceitas (todas compatíveis com GPL-3.0-or-later quando usadas como estão).
# GPL-3.0 / GPL-3.0-only NÃO entram aqui: só são aceitas como exceção explícita no item do FFmpeg abaixo.
OK = {
    "MIT", "Apache-2.0", "ISC", "BSD-2-Clause", "BSD-3-Clause", "Zlib", "Unlicense", "0BSD", "CC0-1.0",
    "Unicode-3.0", "Unicode-DFS-2016", "MPL-2.0", "CDLA-Permissive-2.0", "LGPL-2.1-or-later", "LGPL-3.0-or-later",
    "GPL-3.0-or-later", "LLVM-exception", "BSL-1.0",
}


def _tokens(expr: str) -> list[str]:
    expr = expr.replace("/", " OR ")  # "MIT/Apache-2.0" (formato antigo do crates.io) significa OR
    return re.findall(r"\(|\)|[^\s()]+", expr)


def licenca_ok(expr: str) -> bool:
    """Avalia uma expressão SPDX respeitando parênteses e precedência (AND antes de OR).

    `A OR B` é aceitável se UMA alternativa for aceitável; `A AND B` exige as duas;
    `X WITH exceção` vale como X.
    """
    toks = _tokens(expr)
    pos = 0

    def ou() -> bool:
        nonlocal pos
        ok = e()
        while pos < len(toks) and toks[pos] == "OR":
            pos += 1
            outro = e()
            ok = ok or outro
        return ok

    def e() -> bool:
        nonlocal pos
        ok = atomo()
        while pos < len(toks) and toks[pos] == "AND":
            pos += 1
            outro = atomo()
            ok = ok and outro
        return ok

    def atomo() -> bool:
        nonlocal pos
        if pos >= len(toks):
            return False
        t = toks[pos]
        pos += 1
        if t == "(":
            ok = ou()
            if pos < len(toks) and toks[pos] == ")":
                pos += 1
            return ok
        ok = t in OK
        if pos < len(toks) and toks[pos] == "WITH":
            pos += 2  # WITH <exceção>
        return ok

    resultado = ou()
    return resultado and pos == len(toks)

# Extensão FFmpeg do Media3: AAR pré-compilado do projeto Jellyfin no Maven Central. O POM declara GPL-3.0;
# os componentes internos são o código da extensão Media3 (Apache-2.0) e as bibliotecas FFmpeg 6.0 (Lavc60.3.100)
# compiladas SEM `--enable-gpl`/`--enable-version3`, só com decodificadores de áudio (LGPL-2.1-or-later).
# Apenas este item pode declarar GPL-3.0-only/GPL-3.0 no POM (validado junto aos componentes por `item_licenca_ok`).
FFMPEG_DECODER = "org.jellyfin.media3:media3-ffmpeg-decoder"
FFMPEG_LICENCA_DECLARADA = "GPL-3.0-only"
FFMPEG_LICENCA_COMPONENTES = "Apache-2.0 AND LGPL-2.1-or-later"
FFMPEG_JELLYFIN_TAG = "v1.5.0+1"
FFMPEG_COMMIT = "831958d0b1f000cfd297847561071c5e43903331"


def item_licenca_ok(nome: str, expr: str) -> bool:
    """Aceita GPL-3.0/-only somente para o item declarado da extensão FFmpeg; demais deps seguem `licenca_ok`."""
    if nome == FFMPEG_DECODER and expr in ("GPL-3.0-only", "GPL-3.0"):
        return True
    return licenca_ok(expr)


def ffmpeg_decoder_versao() -> str:
    """Versão declarada em `build.gradle.kts` (fonte única; o Gradle e este arquivo não podem divergir)."""
    gradle = RAIZ / "apps" / "android_tv" / "app" / "build.gradle.kts"
    m = re.search(re.escape(FFMPEG_DECODER) + r":([0-9][0-9A-Za-z.+_-]*)\"", gradle.read_text(encoding="utf-8"))
    if not m:
        raise SystemExit(f"{FFMPEG_DECODER} não declarado em {gradle}")
    return m.group(1)


def rust() -> list[tuple[str, str, str]]:
    cmd = ["cargo", "metadata", "--format-version", "1", "--locked"]
    r = subprocess.run(cmd + ["--offline"], cwd=RAIZ / "codigo", capture_output=True)
    if r.returncode != 0:
        r = subprocess.run(cmd, cwd=RAIZ / "codigo", capture_output=True)
    if r.returncode != 0:
        raise SystemExit("cargo metadata falhou: " + r.stderr.decode("utf-8", "replace")[-400:])
    m = json.loads(r.stdout)
    pacotes = {p["id"]: p for p in m["packages"]}
    nos = {n["id"]: n for n in m["resolve"]["nodes"]}
    ws = set(m["workspace_members"])
    vistos, fila = set(ws), list(ws)
    while fila:
        for d in nos[fila.pop()]["deps"]:
            if any(k["kind"] in (None, "build") for k in d["dep_kinds"]) and d["pkg"] not in vistos:
                vistos.add(d["pkg"])
                fila.append(d["pkg"])
    saida = []
    for pid in vistos - ws:
        p = pacotes[pid]
        saida.append((p["name"], p["version"], p.get("license") or "SEE-LICENSE-FILE"))
    return sorted(saida)


def npm(caminho: Path, producao: bool) -> list[tuple[str, str, str]]:
    lock = json.loads(caminho.read_text(encoding="utf-8"))
    saida = []
    for chave, v in lock["packages"].items():
        if not chave or (producao and v.get("dev")):
            continue
        nome = chave.split("node_modules/")[-1]
        saida.append((nome, v.get("version", "?"), v.get("license") or "SEE-LICENSE-FILE"))
    return sorted(saida)


def tabela(itens: list[tuple[str, str, str]]) -> str:
    linhas = ["| Package | Version | License |", "| --- | --- | --- |"]
    linhas += [f"| {n} | {v} | {l} |" for n, v, l in itens]
    return "\n".join(linhas)


def resumo(itens: list[tuple[str, str, str]]) -> str:
    c = collections.Counter(l for _, _, l in itens)
    return "\n".join(f"- {l}: {n} packages" for l, n in c.most_common())


CABECALHO = """# Third-party notices

Copyright (C) 2026 gustavohpinheiro.

Tarsio is licensed under **GPL-3.0-or-later** (see [LICENSE](LICENSE)). It includes or builds against the
third-party components below, each under its own license. Every license listed here is compatible with the
GPL-3.0-or-later (permissive licenses, MPL-2.0 and the LGPL; dual-licensed packages are used under the
alternative marked in bold). This file is generated by `tools/gerar_third_party_notices.py` from `Cargo.lock` and
`package-lock.json`; do not edit the tables by hand.

## Not covered by these tables

- **TMDB**: this product uses the TMDB API but is not endorsed or certified by TMDB. Metadata and images come from
  [TMDB](https://www.themoviedb.org/) and remain under its terms; they are fetched only when the user enables the
  option with their own API key (or through a relay without server-side caching). The official TMDB SVG logo in
  `apps/tizen_web/src/assets/brand/tmdb-logo.svg` comes from <https://www.themoviedb.org/about/logos-attribution> and
  remains a trademark of TMDB.
- **IMDb**: ratings use the [IMDb non-commercial datasets](https://developer.imdb.com/non-commercial-datasets/),
  downloaded by the user for personal, non-commercial use. The datasets and the derived ratings are not part of
  this repository and must not be redistributed. Information courtesy of IMDb (<https://www.imdb.com>). Used with
  permission.
- **Nunito** (interface font, SIL Open Font License 1.1): Copyright 2014 The Nunito Project Authors. License text in
  `apps/tizen_web/src/assets/fonts/OFL-Nunito.txt`.
- **Demo playlist**: see [CREDITS.md](CREDITS.md) (Blender Foundation open movies under CC BY; public-domain films
  referenced by title only; all artwork is original).
- **Trademarks**: Samsung, Tizen, Android, Android TV, Google Play, TMDB and IMDb belong to their owners; this
  project is not affiliated with them.

## Android app (Gradle)

The Android build defines two product flavors: **`foss`** (100% open-source, GPL-3.0-compatible dependencies only;
Chromecast disabled via `UnavailableCastGateway`) and **`gms`** (adds Chromecast support via Google Play Services).

Direct dependencies in both flavors (`foss` and `gms`; transitive ones follow the same licenses; the Gradle build
resolves them from Google Maven and Maven Central):

| Component | License |
| --- | --- |
| AndroidX (core, activity, lifecycle, profileinstaller, Compose, TV Material) | Apache-2.0 |
| AndroidX Media3 (ExoPlayer, HLS, DASH, RTSP, UI, OkHttp data source) | Apache-2.0 |
| AndroidX Media3 FFmpeg extension (`org.jellyfin.media3:media3-ffmpeg-decoder` {ffmpeg_versao}, prebuilt by the Jellyfin project, Maven Central): software audio decoding (AC-3, E-AC-3, DTS, MLP/TrueHD, AAC, MP3, FLAC, ALAC, PCM A-law/µ-law) | Declared **GPL-3.0** (POM); components: extension code **Apache-2.0** + bundled FFmpeg 6.0 (`Lavc60.3.100`, `libavcodec`, `libavutil`, `libswresample`) **LGPL-2.1-or-later** |
| Kotlin standard library, kotlinx.coroutines | Apache-2.0 |
| OkHttp (including DNS over HTTPS) | Apache-2.0 |
| Coil | Apache-2.0 |
| ZXing core | Apache-2.0 |
| JNA 5.14.0 (needed by the UniFFI bindings) | **Apache-2.0** (dual-licensed LGPL-2.1-or-later OR Apache-2.0) |
| JUnit 4, Robolectric, org.json, MockWebServer, kotlinx-coroutines-test (tests only, not shipped) | EPL-1.0 / MIT / JSON / Apache-2.0 |

FFmpeg notice: the FFmpeg libraries inside `media3-ffmpeg-decoder` are built from FFmpeg 6.0 (`Lavc60.3.100`,
pinned `release/6.0` submodule commit `831958d0b1f000cfd297847561071c5e43903331` of <https://git.ffmpeg.org/ffmpeg.git>
in Jellyfin tag `v1.5.0+1` at <https://github.com/jellyfin/jellyfin-androidx-media/releases/tag/v1.5.0+1>) with only the
audio decoders listed above and **without** `--enable-gpl` or `--enable-version3` (LGPL-2.1-or-later). They are shipped
as a separate shared library (`libffmpegJNI.so`) loaded at run time. Because the POM metadata of `media3-ffmpeg-decoder`
declares **GPL-3.0**, every release distributing the APK must archive the corresponding source tarball (Jellyfin tag
`v1.5.0+1` + FFmpeg commit `831958d0b1f000cfd297847561071c5e43903331`) alongside the release artifacts to satisfy the
GPL-3.0 corresponding source offer. FFmpeg is used only as fallback when the device has no decoder (or when
`sw_audio_decoder` is enabled); no video decoder of the extension is enabled.

Additional dependencies included **only** in the **`gms`** flavor:

| Component | License |
| --- | --- |
| AndroidX Media3 Cast (`media3-cast`), AppCompat, MediaRouter | Apache-2.0 |
| Google Play Services Cast Framework (`com.google.android.gms:play-services-cast-framework`) | Proprietary (Android Software Development Kit License; excluded from `foss`) |

## Web / Samsung Tizen app (npm, production dependencies)

{npm_prod}

Development-only dependencies (TypeScript, Vite, Vitest, binaryen, type packages) are not shipped:

{npm_dev}

## Relay (Cloudflare Worker, npm, development tooling only)

The relay has no production npm dependencies. Its tooling (Wrangler, Miniflare, Vitest and their transitive
packages) is used only to develop and deploy it and is not distributed with the apps:

{npm_relay}

## Rust core (Cargo, normal and build dependencies)

{rust}
"""


def gerar() -> str:
    web = RAIZ / "apps" / "tizen_web" / "package-lock.json"
    rel = RAIZ / "apps" / "relay" / "package-lock.json"
    r = rust()
    prod = npm(web, True)
    dev = [x for x in npm(web, False) if x not in prod]
    relay = npm(rel, False)
    ffmpeg_v = ffmpeg_decoder_versao()
    ffmpeg_itens = [
        (FFMPEG_DECODER, ffmpeg_v, FFMPEG_LICENCA_DECLARADA),
        (FFMPEG_DECODER, ffmpeg_v, FFMPEG_LICENCA_COMPONENTES),
    ]
    ruins = [(n, v, l) for n, v, l in r + prod + dev + relay + ffmpeg_itens if not item_licenca_ok(n, l)]
    if ruins:
        print("LICENÇAS NÃO RECONHECIDAS COMO COMPATÍVEIS:", file=sys.stderr)
        for n, v, l in ruins:
            print(f"  {n} {v}: {l}", file=sys.stderr)
        raise SystemExit(2)
    return (CABECALHO
            .replace("{ffmpeg_versao}", ffmpeg_v)
            .replace("{npm_prod}", tabela(prod))
            .replace("{npm_dev}", resumo(dev))
            .replace("{npm_relay}", resumo(relay))
            .replace("{rust}", tabela(r)))


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--verificar", action="store_true")
    a = ap.parse_args()
    texto = gerar()
    alvo = RAIZ / "THIRD_PARTY_NOTICES.md"
    if a.verificar:
        if not alvo.is_file() or alvo.read_text(encoding="utf-8").replace("\r\n", "\n") != texto:
            print("THIRD_PARTY_NOTICES.md está desatualizado", file=sys.stderr)
            return 2
        return 0
    alvo.write_text(texto, encoding="utf-8", newline="\n")
    print(f"escrito {alvo}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
