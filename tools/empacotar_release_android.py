#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 gustavohpinheiro
"""Empacota os artefatos de release Android (APKs/AABs) junto da fonte do FFmpeg LGPL.

Uso:
    python tools/empacotar_release_android.py [--pular-build] [--destino PASTA]
        [--fonte-ffmpeg CAMINHO] [--cache-fontes PASTA] [--sem-rede]

Para cumprir a LGPL-2.1-or-later do FFmpeg (oferta de fonte correspondente e possibilidade de
recompilar/trocar a biblioteca dinâmica `libffmpegJNI.so`, LGPL-2.1 §6), arquiva junto dos APKs/AABs:
  - `source/ffmpeg-<versao>.tar.xz` (tarball oficial conferido pelo SHA-256 fixo)
  - `source/COPYING.LGPLv2.1` (texto da licença LGPL-2.1 extraído do tarball oficial)
  - `source/ffmpeg_jni.cc` (ponte JNI Media3 `decoder_ffmpeg` necessária para religar `libffmpegJNI.so`)
  - `source/compilar_ffmpeg_android.py` (script de compilação usado no projeto)
  - `source/BUILD_FFMPEG.txt` (instruções de recompilação e troca da `.so`)
  - `THIRD_PARTY_NOTICES.md`, `LICENSE`, `SOURCE_OFFER.txt` e `SHA256SUMS.txt`.
"""
from __future__ import annotations

import argparse
import hashlib
import os
import shutil
import subprocess
import sys
import tarfile
import urllib.request
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compilar_ffmpeg_android as cfa  # noqa: E402
import gerar_third_party_notices as gtp  # noqa: E402


def validar_tarball_ffmpeg(caminho: Path) -> None:
    if not caminho.is_file() or caminho.stat().st_size == 0:
        raise RuntimeError(f"tarball ausente ou vazio: {caminho}")
    obtido = sha256_arquivo(caminho)
    if obtido != cfa.FFMPEG_SHA256:
        raise RuntimeError(
            f"SHA-256 inválido para {caminho.name}: esperado {cfa.FFMPEG_SHA256}, obtido {obtido}"
        )
    try:
        with tarfile.open(caminho, "r:*") as tf:
            if tf.next() is None:
                raise RuntimeError(f"tarball sem arquivos: {caminho}")
    except tarfile.TarError as e:
        raise RuntimeError(f"tarball inválido ({caminho}): {e}") from e


def baixar_tar_ffmpeg(urls: tuple[str, ...] | list[str], destino: Path) -> None:
    destino.parent.mkdir(parents=True, exist_ok=True)
    ultimo_erro: Exception | None = None
    tmp = destino.with_suffix(".tmp")
    for url in urls:
        try:
            req = urllib.request.Request(url, headers={"User-Agent": "tarsio-release/1.0"})
            with urllib.request.urlopen(req, timeout=180) as resp, tmp.open("wb") as out:
                shutil.copyfileobj(resp, out)
            validar_tarball_ffmpeg(tmp)
            tmp.replace(destino)
            return
        except Exception as e:  # noqa: BLE001
            ultimo_erro = e
            tmp.unlink(missing_ok=True)
    raise RuntimeError(f"falha ao baixar tarball oficial do FFmpeg: {ultimo_erro}")


def obter_tarball_ffmpeg(
    fonte_local: Path | None,
    destino: Path,
    cache_dir: Path | None,
    sem_rede: bool,
) -> Path:
    destino.parent.mkdir(parents=True, exist_ok=True)
    if fonte_local is not None:
        if not fonte_local.is_file():
            raise RuntimeError(f"tarball local do FFmpeg não encontrado: {fonte_local}")
        validar_tarball_ffmpeg(fonte_local)
        shutil.copy2(fonte_local, destino)
        return destino

    for pasta_cache in [c for c in (cache_dir, cfa.cache_padrao()) if c is not None]:
        em_cache = pasta_cache / cfa.FFMPEG_TARBALL
        if em_cache.is_file():
            validar_tarball_ffmpeg(em_cache)
            shutil.copy2(em_cache, destino)
            return destino

    if sem_rede:
        raise RuntimeError(
            f"tarball oficial do FFmpeg ausente offline ({cfa.FFMPEG_TARBALL}); passe --fonte-ffmpeg ou --cache-fontes"
        )

    baixar_tar_ffmpeg(cfa.FFMPEG_URLS, destino)
    if cache_dir is not None:
        cache_dir.mkdir(parents=True, exist_ok=True)
        shutil.copy2(destino, cache_dir / cfa.FFMPEG_TARBALL)
    return destino


def achar_artefatos_release(outputs_dir: Path) -> list[Path]:
    achados = []
    for base in (outputs_dir / "apk", outputs_dir / "bundle"):
        if not base.is_dir():
            continue
        for arq in sorted(base.rglob("*")):
            if (
                arq.is_file()
                and arq.suffix.lower() in (".apk", ".aab")
                and "release" in arq.parent.as_posix().lower()
            ):
                achados.append(arq)
    return achados


def sha256_arquivo(caminho: Path) -> str:
    h = hashlib.sha256()
    with caminho.open("rb") as f:
        for bloco in iter(lambda: f.read(1 << 20), b""):
            h.update(bloco)
    return h.hexdigest()


def rodar_gradle_release(raiz: Path, offline: bool) -> None:
    android_dir = raiz / "apps" / "android_tv"
    gradlew = android_dir / ("gradlew.bat" if os.name == "nt" else "gradlew")
    cmd = [str(gradlew), "assembleRelease", "bundleRelease", "--no-daemon", "--max-workers=2"]
    if offline:
        cmd.append("--offline")
    r = subprocess.run(cmd, cwd=android_dir)
    if r.returncode != 0:
        raise RuntimeError(f"build release do Gradle falhou (código {r.returncode})")


def destino_padrao(raiz: Path) -> Path:
    return raiz / "apps" / "android_tv" / "build" / "release"


def pode_limpar_destino(destino: Path, raiz: Path) -> bool:
    """Só limpa o destino padrão ou um diretório marcado por um release anterior.

    Exige as duas marcas juntas: um SHA256SUMS.txt sozinho é comum em pastas de downloads.
    """
    if (destino / "SHA256SUMS.txt").is_file() and (destino / "SOURCE_OFFER.txt").is_file():
        return True
    return (
        Path(os.path.abspath(destino)) == Path(os.path.abspath(destino_padrao(raiz)))
        and destino.resolve() == destino_padrao(raiz.resolve())
    )


def extrair_lgpl_do_tarball(tarball: Path, destino: Path) -> Path:
    destino.parent.mkdir(parents=True, exist_ok=True)
    with tarfile.open(tarball, "r:*") as tf:
        membro = next(
            (m for m in tf.getmembers() if m.isfile() and m.name.rsplit("/", 1)[-1] == "COPYING.LGPLv2.1"),
            None,
        )
        if membro is None:
            raise RuntimeError(f"COPYING.LGPLv2.1 não encontrado dentro de {tarball.name}")
        stream = tf.extractfile(membro)
        if stream is None:
            raise RuntimeError(f"falha ao extrair COPYING.LGPLv2.1 de {tarball.name}")
        with stream, destino.open("wb") as out:
            shutil.copyfileobj(stream, out)
    return destino


def instrucoes_ffmpeg_lgpl(media3_ver: str) -> str:
    return "\n".join([
        f"FFmpeg {cfa.FFMPEG_VERSION} (LGPL-2.1-or-later) — Build & Relink Instructions",
        "=" * 68,
        "",
        f"Component: FFmpeg {cfa.FFMPEG_VERSION} ({cfa.FFMPEG_LICENSE})",
        f"License Text: source/COPYING.LGPLv2.1",
        f"Tarball: source/{cfa.FFMPEG_TARBALL}",
        f"Expected SHA-256: {cfa.FFMPEG_SHA256}",
        f"Media3 Extension: :decoder_ffmpeg ({media3_ver}, Apache-2.0)",
        "Media3 JNI Source: source/ffmpeg_jni.cc",
        "Dynamic JNI Library: lib/<abi>/libffmpegJNI.so (armeabi-v7a, arm64-v8a, x86, x86_64)",
        "",
        "1. Prerequisites:",
        "   - Python 3.10+",
        f"   - Android NDK {cfa.NDK_VERSION_PADRAO} (or compatible LLVM NDK)",
        "   - POSIX bash + make (on Windows: MSYS2 with 'make'; Git Bash does not include make)",
        "",
        "2. Verify tarball integrity:",
        f"   sha256sum source/{cfa.FFMPEG_TARBALL}",
        f"   # Must match: {cfa.FFMPEG_SHA256}",
        "",
        "3. Rebuild libffmpegJNI.so standalone from this release package (LGPL-2.1 §6):",
        "   Using the archived tarball, JNI bridge (source/ffmpeg_jni.cc) and build script:",
        f"   mkdir -p ~/.cache/tarsio/ffmpeg-android && cp source/{cfa.FFMPEG_TARBALL} ~/.cache/tarsio/ffmpeg-android/",
        "   python source/compilar_ffmpeg_android.py --ndk-dir <PATH_TO_NDK> --jni-src source/ffmpeg_jni.cc --destino ./out_jniLibs --sem-rede",
        "   (Or inside the Tarsio source repository: python tools/compilar_ffmpeg_android.py)",
        "",
        "   The script configures FFmpeg with --disable-everything, --disable-programs, --disable-network,",
        f"   audio decoders ({', '.join(cfa.DECODERS)}), and without GPL/nonfree/version3 options.",
        "   It links libavcodec.a, libswresample.a, libavutil.a and source/ffmpeg_jni.cc into a 16 KB-aligned",
        "   shared library `libffmpegJNI.so` per ABI.",
        "",
        "4. Replace the shared library in an APK/AAB (LGPL-2.1 relinking):",
        "   - Inside the Tarsio source tree: rebuild `:app` after updating `decoder_ffmpeg` or placing",
        "     custom `libffmpegJNI.so` files under the Gradle jniLibs output.",
        "   - Directly in an APK: replace `lib/<abi>/libffmpegJNI.so` with your rebuilt library",
        "     (using zipalign -p 4 and apksigner to re-sign).",
        "",
        "5. License:",
        "   See source/COPYING.LGPLv2.1 for the full GNU Lesser General Public License v2.1 text.",
        "",
    ])


def empacotar_release(
    raiz: Path,
    outputs_dir: Path,
    destino: Path,
    pular_build: bool = False,
    offline: bool = False,
    fonte_ffmpeg: Path | None = None,
    cache_fontes: Path | None = None,
    sem_rede: bool = False,
    jni_src: Path | None = None,
) -> Path:
    if not pular_build:
        rodar_gradle_release(raiz, offline=offline)

    artefatos = achar_artefatos_release(outputs_dir)
    if not artefatos:
        raise RuntimeError(f"nenhum APK/AAB de release encontrado em {outputs_dir}")

    media3_ver = gtp.media3_versao(raiz) if (raiz / "apps" / "android_tv" / "gradle.properties").is_file() else "1.5.1"
    script_compilar = raiz / "tools" / "compilar_ffmpeg_android.py"
    if not script_compilar.is_file():
        script_compilar = Path(__file__).resolve().parent / "compilar_ffmpeg_android.py"
    jni_origem = jni_src or cfa.jni_source_padrao(raiz)
    if not jni_origem.is_file():
        raise RuntimeError(f"arquivo JNI não encontrado para arquivar no release: {jni_origem}")

    if destino.exists():
        if not destino.is_dir():
            raise RuntimeError(f"destino existe e não é diretório: {destino}")
        if not pode_limpar_destino(destino, raiz):
            raise RuntimeError(
                f"recusando apagar destino existente sem SHA256SUMS.txt e SOURCE_OFFER.txt: {destino}"
            )
        shutil.rmtree(destino)
    destino.mkdir(parents=True, exist_ok=True)

    copiados: list[Path] = []
    for arq in artefatos:
        alvo = destino / arq.name
        shutil.copy2(arq, alvo)
        copiados.append(alvo)

    for doc in ("THIRD_PARTY_NOTICES.md", "LICENSE"):
        src = raiz / doc
        if src.is_file():
            alvo = destino / doc
            shutil.copy2(src, alvo)
            copiados.append(alvo)

    fontes_dir = destino / "source"
    fontes_dir.mkdir(parents=True, exist_ok=True)
    ffmpeg_tar = obter_tarball_ffmpeg(
        fonte_ffmpeg,
        fontes_dir / cfa.FFMPEG_TARBALL,
        cache_fontes,
        sem_rede,
    )
    lgpl_dst = extrair_lgpl_do_tarball(ffmpeg_tar, fontes_dir / "COPYING.LGPLv2.1")
    jni_dst = fontes_dir / "ffmpeg_jni.cc"
    shutil.copy2(jni_origem, jni_dst)
    script_dst = fontes_dir / "compilar_ffmpeg_android.py"
    shutil.copy2(script_compilar, script_dst)

    build_txt = fontes_dir / "BUILD_FFMPEG.txt"
    build_txt.write_text(instrucoes_ffmpeg_lgpl(media3_ver), encoding="utf-8", newline="\n")
    copiados.extend([ffmpeg_tar, lgpl_dst, jni_dst, script_dst, build_txt])

    oferta = destino / "SOURCE_OFFER.txt"
    oferta.write_text(
        "\n".join([
            f"Component: FFmpeg {cfa.FFMPEG_VERSION} (dynamically linked as libffmpegJNI.so)",
            f"License: {cfa.FFMPEG_LICENSE} (text in source/{lgpl_dst.name})",
            f"Media3 Extension: :decoder_ffmpeg {media3_ver} (Apache-2.0)",
            f"Official Source URL: {cfa.FFMPEG_URLS[0]}",
            f"Tarball SHA-256: {cfa.FFMPEG_SHA256}",
            "Archived Source & Build Files: "
            + ", ".join(
                f"source/{p.name}" for p in (ffmpeg_tar, lgpl_dst, jni_dst, script_dst, build_txt)
            ),
            "Relinking Notice: FFmpeg is dynamically loaded as libffmpegJNI.so; users may rebuild and replace",
            "libffmpegJNI.so standalone using the archived source tarball, source/ffmpeg_jni.cc, build script,",
            "and instructions in source/BUILD_FFMPEG.txt (LGPL-2.1 §6).",
            "",
        ]),
        encoding="utf-8",
        newline="\n",
    )
    copiados.append(oferta)

    linhas_sha = []
    for arq in sorted(copiados, key=lambda p: p.relative_to(destino).as_posix()):
        rel = arq.relative_to(destino).as_posix()
        linhas_sha.append(f"{sha256_arquivo(arq)}  {rel}")
    (destino / "SHA256SUMS.txt").write_text("\n".join(linhas_sha) + "\n", encoding="utf-8", newline="\n")
    return destino


def main(argv: list[str] | None = None) -> int:
    raiz = gtp.RAIZ
    ap = argparse.ArgumentParser(
        description="Empacota APKs/AABs de release junto do tarball, script, JNI e instruções LGPL do FFmpeg."
    )
    ap.add_argument("--outputs-dir", type=Path, default=raiz / "apps" / "android_tv" / "app" / "build" / "outputs")
    ap.add_argument("--destino", type=Path, default=destino_padrao(raiz))
    ap.add_argument("--pular-build", action="store_true", help="não executa o Gradle; empacota saídas já existentes")
    ap.add_argument("--offline", action="store_true", help="passa --offline ao Gradle")
    ap.add_argument("--fonte-ffmpeg", type=Path, help="tarball oficial .tar.xz local do FFmpeg")
    ap.add_argument("--cache-fontes", type=Path, help="pasta de cache para o tarball oficial do FFmpeg")
    ap.add_argument("--jni-src", type=Path, help="caminho alternativo para ffmpeg_jni.cc")
    ap.add_argument("--sem-rede", action="store_true", help="falha se o tarball não estiver disponível localmente")
    args = ap.parse_args(argv)

    try:
        out = empacotar_release(
            raiz=raiz,
            outputs_dir=args.outputs_dir,
            destino=args.destino,
            pular_build=args.pular_build,
            offline=args.offline,
            fonte_ffmpeg=args.fonte_ffmpeg,
            cache_fontes=args.cache_fontes,
            sem_rede=args.sem_rede,
            jni_src=args.jni_src,
        )
        print(f"Release empacotado com fonte/instruções LGPL-2.1 em {out}")
        return 0
    except Exception as e:  # noqa: BLE001
        print(f"ERRO: {e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
