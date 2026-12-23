#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 gustavohpinheiro
"""Gera THIRD_PARTY_NOTICES.md a partir dos arquivos de bloqueio (Cargo.lock, package-lock.json).

Uso: python tools/gerar_third_party_notices.py [--verificar]

- Rust: `cargo metadata` (só dependências normais e de build, alcançáveis dos crates do projeto).
- npm: `package-lock.json` do app web (dependências de produção) e do relay (resumo).
- Android/Gradle, fontes e dados: seção fixa abaixo (mantida à mão), exceto as versões do Media3
  (`apps/android_tv/app/build.gradle.kts`) e do FFmpeg LGPL (`tools/compilar_ffmpeg_android.py`).
- Falha (código 2) se encontrar qualquer dependência GPL/incompatível junto ao flavor `gms`,
  ou flags GPL/nonfree no script de build do FFmpeg.
- Com --verificar não escreve; falha se o arquivo estiver desatualizado ou se alguma verificação falhar.
"""
from __future__ import annotations

import argparse
import ast
import collections
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compilar_ffmpeg_android as cfa  # noqa: E402


def achar_raiz() -> Path:
    p = Path(__file__).resolve().parent
    while p != p.parent:
        if (p / "codigo" / "Cargo.toml").is_file():
            return p
        p = p.parent
    raise SystemExit("não achei a pasta com codigo/Cargo.toml")


RAIZ = achar_raiz()

# Licenças SPDX aceitas em dependências de terceiros compatíveis com o APK completo (incluindo o
# flavor `gms`, que carrega o SDK proprietário do Google Cast). Nenhuma dependência GPL de terceiros
# é aceita aqui; bibliotecas dinâmicas LGPL-2.1-or-later / LGPL-3.0-or-later e permissivas/MPL-2.0 passam.
OK = {
    "MIT", "Apache-2.0", "ISC", "BSD-2-Clause", "BSD-3-Clause", "Zlib", "Unlicense", "0BSD", "CC0-1.0",
    "Unicode-3.0", "Unicode-DFS-2016", "MPL-2.0", "CDLA-Permissive-2.0", "LGPL-2.1-or-later", "LGPL-3.0-or-later",
    "LLVM-exception", "BSL-1.0",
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


FFMPEG_DECODER_MODULO = ":decoder_ffmpeg"
FFMPEG_DECODER_LICENCA = "Apache-2.0"
FFMPEG_LICENCA = cfa.FFMPEG_LICENSE


def item_licenca_ok(nome: str, expr: str) -> bool:
    """Valida a licença SPDX de um componente de terceiro (sem exceções GPL)."""
    return licenca_ok(expr)


def media3_versao(raiz: Path = RAIZ) -> str:
    """Versão única do Media3 declarada em `apps/android_tv/gradle.properties`."""
    props = raiz / "apps" / "android_tv" / "gradle.properties"
    if not props.is_file():
        raise SystemExit(f"gradle.properties ausente: {props}")
    m = re.search(r"^\s*tarsio\.media3Version\s*=\s*([0-9][0-9A-Za-z.+_-]*)\s*$", props.read_text(encoding="utf-8"), re.MULTILINE)
    if not m:
        raise SystemExit(f"tarsio.media3Version não encontrado em {props}")
    return m.group(1)


def verificar_fontes_media3(raiz: Path = RAIZ) -> list[str]:
    """Confere que app, decoder_ffmpeg e fontes copiados usam a mesma `tarsio.media3Version`."""
    erros: list[str] = []
    esperada = media3_versao(raiz)
    for rel in ("apps/android_tv/app/build.gradle.kts", "apps/android_tv/decoder_ffmpeg/build.gradle.kts"):
        arq = raiz / rel
        if not arq.is_file():
            erros.append(f"arquivo Gradle ausente: {arq}")
            continue
        txt = arq.read_text(encoding="utf-8")
        if 'gradleProperty("tarsio.media3Version")' not in txt:
            erros.append(f"{arq}: deve ler tarsio.media3Version de gradle.properties")
    manifesto = raiz / "apps" / "android_tv" / "decoder_ffmpeg" / "MEDIA3_SOURCE.json"
    if not manifesto.is_file():
        erros.append(f"manifesto de fontes Media3 ausente: {manifesto}")
        return erros
    try:
        dados = json.loads(manifesto.read_text(encoding="utf-8"))
    except json.JSONDecodeError as e:
        erros.append(f"{manifesto}: JSON inválido: {e}")
        return erros
    if dados.get("version") != esperada:
        erros.append(
            f"{manifesto}: versão dos fontes copiados ({dados.get('version')}) != tarsio.media3Version ({esperada})"
        )
    dec_dir = manifesto.parent
    arquivos = dados.get("files") or {}
    if not arquivos:
        erros.append(f"{manifesto}: lista files vazia")
    for rel, sha_esp in arquivos.items():
        p = dec_dir / rel
        if not p.is_file():
            erros.append(f"{manifesto}: arquivo ausente: {rel}")
            continue
        norm = p.read_text(encoding="utf-8").replace("\r\n", "\n").encode("utf-8")
        obt = hashlib.sha256(norm).hexdigest()
        if obt != sha_esp:
            erros.append(f"{manifesto}: SHA-256 divergente em {rel} ({obt} != {sha_esp})")
    return erros


def verificar_conformidade_gms_sem_gpl(raiz: Path = RAIZ) -> list[str]:
    """Falha se houver flavor `gms` junto com dependência GPL ou `--enable-gpl` no build do FFmpeg."""
    erros: list[str] = []
    app_gradle = raiz / "apps" / "android_tv" / "app" / "build.gradle.kts"
    dec_gradle = raiz / "apps" / "android_tv" / "decoder_ffmpeg" / "build.gradle.kts"
    script_ffmpeg = raiz / "tools" / "compilar_ffmpeg_android.py"

    app_txt = app_gradle.read_text(encoding="utf-8") if app_gradle.is_file() else ""
    tem_gms = '"gms"' in app_txt or "gmsImplementation" in app_txt
    if not tem_gms:
        return erros

    for arq, txt in ((app_gradle, app_txt), (dec_gradle, dec_gradle.read_text(encoding="utf-8") if dec_gradle.is_file() else "")):
        sem_coment = "\n".join(l for l in txt.splitlines() if not l.lstrip().startswith("//"))
        if "org.jellyfin.media3:media3-ffmpeg-decoder" in sem_coment:
            erros.append(f"{arq}: dependência GPL de terceiros (org.jellyfin.media3:media3-ffmpeg-decoder) incompatível com o flavor gms")
        if re.search(r"\bGPL[-_ ]?[23]\b", sem_coment, re.IGNORECASE):
            erros.append(f"{arq}: menção a dependência GPL incompatível com o flavor gms")

    if not script_ffmpeg.is_file():
        erros.append(f"script de build do FFmpeg ausente: {script_ffmpeg}")
        return erros

    src_script = script_ffmpeg.read_text(encoding="utf-8")
    # Verifica strings literais no AST do script (detecta `--enable-gpl`, `--enable-nonfree`, `--enable-version3` em qualquer lugar do script).
    try:
        tree = ast.parse(src_script)
        for node in ast.walk(tree):
            if isinstance(node, ast.Constant) and isinstance(node.value, str):
                for flag in ("--enable-gpl", "--enable-nonfree", "--enable-version3"):
                    if flag in node.value:
                        erros.append(f"{script_ffmpeg}: flag proibida junto ao flavor gms encontrada: {flag}")
    except SyntaxError as e:
        erros.append(f"{script_ffmpeg}: erro de sintaxe: {e}")

    for linha in src_script.splitlines():
        cod = linha.split("#", 1)[0]
        for flag in ("--enable-gpl", "--enable-nonfree", "--enable-version3"):
            if flag in cod:
                msg = f"{script_ffmpeg}: flag proibida em linha ativa: {flag}"
                if msg not in erros:
                    erros.append(msg)

    if raiz == RAIZ:
        for opt in cfa.opcoes_comuns():
            if opt in ("--enable-gpl", "--enable-nonfree", "--enable-version3"):
                erros.append(f"opcoes_comuns() contém flag proibida junto ao flavor gms: {opt}")
        cfg_dir = raiz / "apps" / "android_tv" / "decoder_ffmpeg" / "build" / "generated" / "ffmpeg-config"
        if cfg_dir.is_dir():
            for cfg in sorted(cfg_dir.glob("config-*.h")):
                try:
                    cfa.verificar_config_h_lgpl(cfg)
                except RuntimeError as e:
                    erros.append(str(e))
    return erros


def rust(pasta: str = "codigo") -> list[tuple[str, str, str]]:
    cmd = ["cargo", "metadata", "--format-version", "1", "--locked"]
    r = subprocess.run(cmd + ["--offline"], cwd=RAIZ / pasta, capture_output=True)
    if r.returncode != 0:
        r = subprocess.run(cmd, cwd=RAIZ / pasta, capture_output=True)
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
        if p.get("source") is None:
            continue  # own crates reached by path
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


def libmpv_tabelas(raiz: Path = RAIZ) -> tuple[str, str]:
    """Componentes fixados do libmpv: Windows (commits) e macOS (bottles), dos arquivos de bloqueio."""
    app = raiz / "apps" / "desktop"
    win = json.loads((app / "libmpv-sources.lock.json").read_text(encoding="utf-8"))
    linhas = ["| Component | Source | Version or commit | How it is known |", "| --- | --- | --- | --- |"]
    for c in sorted(win["components"], key=lambda c: c["name"]):
        if "commit" in c:
            linhas.append(f"| {c['name']} | {c['git']} | `{c['commit'][:12]}` | {c['how']} |")
        else:
            linhas.append(f"| {c['name']} | {c['url']} | `{c['url'].rsplit('/', 1)[-1]}` | pinned by the build |")
    mac = json.loads((app / "macos-libmpv.lock.json").read_text(encoding="utf-8"))
    bottles = ", ".join(f"{n} {f['version']}" for n, f in sorted(mac["formulae"].items()))
    return "\n".join(linhas), bottles


def tabela(itens: list[tuple[str, str, str]]) -> str:
    linhas = ["| Package | Version | License |", "| --- | --- | --- |"]
    linhas += [f"| {n} | {v} | {l} |" for n, v, l in itens]
    return "\n".join(linhas)


def resumo(itens: list[tuple[str, str, str]]) -> str:
    c = collections.Counter(l for _, _, l in itens)
    return "\n".join(f"- {l}: {n} packages" for l, n in c.most_common())


CABECALHO = """# Third-party notices

Copyright (C) 2026 gustavohpinheiro.

Tarsio is licensed under **GPL-3.0-or-later** (see [LICENSE](LICENSE)), with an additional permission under GPLv3
section 7 in [LICENSE-EXCEPTION](LICENSE-EXCEPTION) for linking project code with Google Play Services / Google Cast
SDK in the `gms` flavor. It includes or builds against the
third-party components below, each under its own license. Every third-party license listed here is permissive,
MPL-2.0 or LGPL (dual-licensed packages are used under the alternative marked in bold), with no third-party GPL
dependencies alongside the `gms` flavor; the only third-party GPL component is libmpv in the desktop app. This file is
generated by `tools/gerar_third_party_notices.py` from `Cargo.lock` and `package-lock.json`; do not edit the tables by
hand.

## Not covered by these tables

- **TMDB**: this product uses the TMDB API but is not endorsed or certified by TMDB. Metadata and images come from
  [TMDB](https://www.themoviedb.org/) and remain under its terms; they are fetched only when the user enables the
  option with their own API key (or through a relay without server-side caching). The official TMDB SVG logo in
  `apps/tizen_web/src/assets/brand/tmdb-logo.svg` comes from <https://www.themoviedb.org/about/logos-attribution> and
  remains a trademark of TMDB.
- **IMDb**: ratings use the [IMDb non-commercial datasets](https://data.imdb.com/non-commercial-datasets/),
  downloaded by the user for personal, non-commercial use. The datasets and the derived ratings are not part of
  this repository and must not be redistributed. Information courtesy of IMDb (<https://www.imdb.com>). Used with
  permission.
- **Nunito** (interface font, SIL Open Font License 1.1): Copyright 2014 The Nunito Project Authors. License text in
  `apps/tizen_web/src/assets/fonts/OFL-Nunito.txt`. The dashboard uses the same file, and the phone page
  embeds a Latin subset of it.
- **Demo playlist**: see [CREDITS.md](CREDITS.md) (Blender Foundation open movies under CC BY; public-domain films
  referenced by title only; all artwork is original).
- **Trademarks**: Samsung, Tizen, Android, Android TV, Google Play, TMDB and IMDb belong to their owners; this
  project is not affiliated with them.

## Android app (Gradle)

The Android build defines two product flavors: **`foss`** (100% open-source, no proprietary Google Play Services;
Chromecast disabled via `UnavailableCastGateway`) and **`gms`** (adds Chromecast support via Google Play Services).
Neither flavor includes any third-party GPL dependencies.

Direct dependencies in both flavors (`foss` and `gms`; transitive ones follow the same licenses; the Gradle build
resolves them from Google Maven and Maven Central):

| Component | License |
| --- | --- |
| AndroidX (core, activity, lifecycle, profileinstaller, Compose, TV Material) | Apache-2.0 |
| AndroidX Media3 (ExoPlayer, HLS, DASH, RTSP, UI, OkHttp data source, video effects) | Apache-2.0 |
| AndroidX Media3 FFmpeg extension (`:decoder_ffmpeg` {media3_versao}, built from official Media3 source): software audio decoding (AC-3, E-AC-3, DTS, MLP/TrueHD, AAC, MP3, FLAC, ALAC, Opus, Vorbis) | Apache-2.0 |
| FFmpeg {ffmpeg_versao} (official tarball `{ffmpeg_tarball}`, SHA-256 `{ffmpeg_sha256}`, built with `tools/compilar_ffmpeg_android.py` into `libffmpegJNI.so`; audio decoders only, no GPL/nonfree options) | **LGPL-2.1-or-later** |
| Kotlin standard library, kotlinx.coroutines | Apache-2.0 |
| OkHttp (including DNS over HTTPS) | Apache-2.0 |
| Coil | Apache-2.0 |
| ZXing core | Apache-2.0 |
| JNA 5.14.0 (needed by the UniFFI bindings) | **Apache-2.0** (dual-licensed LGPL-2.1-or-later OR Apache-2.0) |
| JUnit 4, Robolectric, org.json, MockWebServer, kotlinx-coroutines-test (tests only, not shipped) | EPL-1.0 / MIT / JSON / Apache-2.0 |

FFmpeg notice: the FFmpeg native libraries (`libavcodec`, `libavutil`, `libswresample`) are compiled from the official
FFmpeg **{ffmpeg_versao}** source tarball (`https://ffmpeg.org/releases/{ffmpeg_tarball}`, SHA-256
`{ffmpeg_sha256}`) by `tools/compilar_ffmpeg_android.py` with `--disable-everything`, `--disable-programs`,
`--disable-network`, only the audio decoders listed above (`ac3`, `eac3`, `dca`, `truehd`, `mlp`, `aac`, `mp3`, `flac`,
`alac`, `opus`, `vorbis`), and **without** GPL, nonfree, or version3 options (**LGPL-2.1-or-later**). They are linked
into the dynamic shared library `libffmpegJNI.so` loaded at run time by the Media3 `:decoder_ffmpeg` extension
(Apache-2.0). To satisfy the LGPL-2.1-or-later requirements (source offer and ability to replace/relink the library),
release packages created with `tools/empacotar_release_android.py` archive the official FFmpeg tarball alongside the
build script and relinking instructions. FFmpeg is used only as fallback when the device has no decoder (or when
`sw_audio_decoder` is enabled); no video decoder of the extension is enabled.

Additional dependencies included **only** in the **`gms`** flavor:

| Component | License |
| --- | --- |
| AndroidX Media3 Cast (`media3-cast`), AppCompat, MediaRouter | Apache-2.0 |
| Google Play Services Cast Framework (`com.google.android.gms:play-services-cast-framework`) | Proprietary (Android Software Development Kit License; excluded from `foss`) |

## Desktop app (Windows, Linux, macOS)

| Component | License |
| --- | --- |
| [mpv](https://mpv.io) / libmpv with [FFmpeg](https://ffmpeg.org) and the libraries they link | **GPL** (mpv GPL-2.0-or-later; the Windows build includes GPL parts of FFmpeg) |
| Tauri (crates below and the `@tauri-apps/cli` build tool) | MIT OR Apache-2.0 |
| Microsoft Edge WebView2 runtime (Windows; installed by the system or by the installer, not part of the packages) | Microsoft terms |

libmpv sources: the Windows packages ship `libmpv-2.dll` from
<https://github.com/shinchiro/mpv-winbuild-cmake/releases> (listed on <https://mpv.io/installation/>; version and
SHA-256 pinned in `apps/desktop/scripts/fetch-libmpv.mjs`). `apps/desktop/scripts/libmpv_sources.py bundle <folder>`
downloads that package, the build scripts that produced it and the sources of the components below, to be attached to
every release that carries the packages (GPL section 6). The builder publishes no list of commits: those marked as a
best estimate were taken from the head of the branch when the build ran, and may differ from what was compiled. From
`amf-headers` and `angle-headers` the bundle takes the headers and licence only; `subrandr` comes with its Rust crates. Toolchain run-time libraries (mingw-w64, LLVM) are not
included. Linux packages use the distribution's libmpv.

{libmpv_windows}

macOS packages (Apple Silicon) bundle the libraries of these Homebrew bottles, pinned by SHA-256 in
`apps/desktop/macos-libmpv.lock.json`; their sources are those of the same versions in Homebrew
(<https://github.com/Homebrew/homebrew-core>): {libmpv_macos}.

Rust crates of `apps/desktop` (all platforms, normal and build dependencies) that the core table below does not list:

{desktop}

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
    desktop = [x for x in rust("apps/desktop") if x not in r]
    prod = npm(web, True)
    dev = [x for x in npm(web, False) if x not in prod]
    relay = npm(rel, False)
    m3_v = media3_versao()
    ffmpeg_itens = [
        (FFMPEG_DECODER_MODULO, m3_v, FFMPEG_DECODER_LICENCA),
        ("ffmpeg", cfa.FFMPEG_VERSION, FFMPEG_LICENCA),
    ]
    ruins = [(n, v, l) for n, v, l in r + desktop + prod + dev + relay + ffmpeg_itens if not item_licenca_ok(n, l)]
    if ruins:
        print("LICENÇAS NÃO RECONHECIDAS OU INCOMPATÍVEIS (GPL de terceiros proibida no flavor gms):", file=sys.stderr)
        for n, v, l in ruins:
            print(f"  {n} {v}: {l}", file=sys.stderr)
        raise SystemExit(2)
    erros_gms = verificar_conformidade_gms_sem_gpl(RAIZ)
    if erros_gms:
        print("CONFORMIDADE LGPL/GMS FALHOU:", file=sys.stderr)
        for err in erros_gms:
            print(f"  {err}", file=sys.stderr)
        raise SystemExit(2)
    erros_m3 = verificar_fontes_media3(RAIZ)
    if erros_m3:
        print("CONFORMIDADE DE VERSÃO MEDIA3 FALHOU:", file=sys.stderr)
        for err in erros_m3:
            print(f"  {err}", file=sys.stderr)
        raise SystemExit(2)
    return (CABECALHO
            .replace("{media3_versao}", m3_v)
            .replace("{ffmpeg_versao}", cfa.FFMPEG_VERSION)
            .replace("{ffmpeg_tarball}", cfa.FFMPEG_TARBALL)
            .replace("{ffmpeg_sha256}", cfa.FFMPEG_SHA256)
            .replace("{npm_prod}", tabela(prod))
            .replace("{npm_dev}", resumo(dev))
            .replace("{npm_relay}", resumo(relay))
            .replace("{rust}", tabela(r))
            .replace("{desktop}", tabela(desktop))
            .replace("{libmpv_windows}", libmpv_tabelas()[0])
            .replace("{libmpv_macos}", libmpv_tabelas()[1]))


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
