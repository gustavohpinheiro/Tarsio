#!/usr/bin/env python3
"""Empacota os artefatos de release Android (APKs/AABs) junto do tarball da fonte do FFmpeg/extensão.

Uso:
    python tools/empacotar_release_android.py [--pular-build] [--destino PASTA]
        [--fonte-jellyfin CAMINHO] [--fonte-ffmpeg CAMINHO] [--cache-fontes PASTA] [--sem-rede]

Para cumprir a oferta de fonte correspondente da GPL-3.0 (`org.jellyfin.media3:media3-ffmpeg-decoder`),
arquiva junto dos APKs/AABs:
  - `jellyfin-androidx-media-<tag>.tar.gz` (tag registrada em `gerar_third_party_notices.py`)
  - `ffmpeg-<commit>.tar.gz` (commit exato do submódulo FFmpeg)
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
import gerar_third_party_notices as gtp  # noqa: E402


def urls_fonte(tag: str, commit: str) -> tuple[str, list[str]]:
    jellyfin_url = f"https://github.com/jellyfin/jellyfin-androidx-media/archive/refs/tags/{tag}.tar.gz"
    ffmpeg_urls = [
        f"https://github.com/FFmpeg/FFmpeg/archive/{commit}.tar.gz",
        f"https://git.ffmpeg.org/gitweb/ffmpeg.git/snapshot/{commit}.tar.gz",
    ]
    return jellyfin_url, ffmpeg_urls


def validar_tar_gz(caminho: Path) -> None:
    if not caminho.is_file() or caminho.stat().st_size == 0:
        raise RuntimeError(f"tarball ausente ou vazio: {caminho}")
    try:
        with tarfile.open(caminho, "r:gz") as tf:
            primeiro = tf.next()
            if primeiro is None:
                raise RuntimeError(f"tarball sem arquivos: {caminho}")
    except tarfile.TarError as e:
        raise RuntimeError(f"tarball inválido ({caminho}): {e}") from e


def empacotar_diretorio_tar_gz(origem: Path, destino: Path, prefixo: str, ref: str | None = None) -> None:
    destino.parent.mkdir(parents=True, exist_ok=True)
    if ref and (origem / ".git").exists():
        r = subprocess.run(
            ["git", "archive", "--format=tar.gz", f"--prefix={prefixo}/", "-o", str(destino), ref],
            cwd=origem,
            capture_output=True,
        )
        if r.returncode == 0:
            validar_tar_gz(destino)
            return
    with tarfile.open(destino, "w:gz") as tf:
        for item in sorted(origem.rglob("*")):
            rel = item.relative_to(origem)
            if ".git" in rel.parts:
                continue
            tf.add(item, arcname=f"{prefixo}/{rel.as_posix()}", recursive=False)
    validar_tar_gz(destino)


def baixar_tar_gz(urls: list[str], destino: Path) -> None:
    destino.parent.mkdir(parents=True, exist_ok=True)
    ultimo_erro: Exception | None = None
    tmp = destino.with_suffix(".tmp")
    for url in urls:
        try:
            req = urllib.request.Request(url, headers={"User-Agent": "tarsio-release/1.0"})
            with urllib.request.urlopen(req, timeout=120) as resp, tmp.open("wb") as out:
                shutil.copyfileobj(resp, out)
            validar_tar_gz(tmp)
            tmp.replace(destino)
            return
        except Exception as e:  # noqa: BLE001
            ultimo_erro = e
            tmp.unlink(missing_ok=True)
    raise RuntimeError(f"falha ao baixar fonte correspondente: {ultimo_erro}")


def obter_tarball(
    nome_arquivo: str,
    fonte_local: Path | None,
    ref_git: str,
    prefixo: str,
    urls: list[str],
    destino: Path,
    cache_dir: Path | None,
    sem_rede: bool,
) -> Path:
    destino.parent.mkdir(parents=True, exist_ok=True)
    if fonte_local is not None:
        if fonte_local.is_file():
            validar_tar_gz(fonte_local)
            shutil.copy2(fonte_local, destino)
            return destino
        if fonte_local.is_dir():
            empacotar_diretorio_tar_gz(fonte_local, destino, prefixo, ref=ref_git)
            return destino
        raise RuntimeError(f"fonte local não encontrada: {fonte_local}")

    if cache_dir is not None:
        em_cache = cache_dir / nome_arquivo
        if em_cache.is_file():
            validar_tar_gz(em_cache)
            shutil.copy2(em_cache, destino)
            return destino

    if sem_rede:
        raise RuntimeError(
            f"fonte correspondente ausente offline ({nome_arquivo}); passe --fonte-* ou --cache-fontes"
        )

    baixar_tar_gz(urls, destino)
    if cache_dir is not None:
        cache_dir.mkdir(parents=True, exist_ok=True)
        shutil.copy2(destino, cache_dir / nome_arquivo)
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


def empacotar_release(
    raiz: Path,
    outputs_dir: Path,
    destino: Path,
    pular_build: bool = False,
    offline: bool = False,
    fonte_jellyfin: Path | None = None,
    fonte_ffmpeg: Path | None = None,
    cache_fontes: Path | None = None,
    sem_rede: bool = False,
) -> Path:
    if not pular_build:
        rodar_gradle_release(raiz, offline=offline)

    artefatos = achar_artefatos_release(outputs_dir)
    if not artefatos:
        raise RuntimeError(f"nenhum APK/AAB de release encontrado em {outputs_dir}")

    ffmpeg_ver = gtp.ffmpeg_decoder_versao()
    tag = gtp.FFMPEG_JELLYFIN_TAG
    commit = gtp.FFMPEG_COMMIT
    jellyfin_url, ffmpeg_urls = urls_fonte(tag, commit)

    if destino.exists():
        if not destino.is_dir():
            raise RuntimeError(f"destino existe e não é diretório: {destino}")
        if not pode_limpar_destino(destino, raiz):
            raise RuntimeError(
                f"recusando apagar destino existente sem SHA256SUMS.txt ou SOURCE_OFFER.txt: {destino}"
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
    tag_limpa = tag.replace("/", "_")
    jellyfin_tar = obter_tarball(
        f"jellyfin-androidx-media-{tag_limpa}.tar.gz",
        fonte_jellyfin,
        tag,
        f"jellyfin-androidx-media-{tag_limpa}",
        [jellyfin_url],
        fontes_dir / f"jellyfin-androidx-media-{tag_limpa}.tar.gz",
        cache_fontes,
        sem_rede,
    )
    ffmpeg_tar = obter_tarball(
        f"ffmpeg-{commit}.tar.gz",
        fonte_ffmpeg,
        commit,
        f"ffmpeg-{commit}",
        ffmpeg_urls,
        fontes_dir / f"ffmpeg-{commit}.tar.gz",
        cache_fontes,
        sem_rede,
    )
    copiados.extend([jellyfin_tar, ffmpeg_tar])

    oferta = destino / "SOURCE_OFFER.txt"
    oferta.write_text(
        "\n".join([
            f"Component: {gtp.FFMPEG_DECODER}:{ffmpeg_ver}",
            f"Declared POM License: {gtp.FFMPEG_LICENCA_DECLARADA}",
            f"Internal Components License: {gtp.FFMPEG_LICENCA_COMPONENTES}",
            f"Jellyfin Extension Tag: {tag} ({jellyfin_url})",
            f"FFmpeg Submodule Commit: {commit}",
            f"Archived Tarballs: source/{jellyfin_tar.name}, source/{ffmpeg_tar.name}",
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
        description="Empacota APKs/AABs de release junto do tarball de fonte correspondente do FFmpeg/extensão."
    )
    ap.add_argument("--outputs-dir", type=Path, default=raiz / "apps" / "android_tv" / "app" / "build" / "outputs")
    ap.add_argument("--destino", type=Path, default=destino_padrao(raiz))
    ap.add_argument("--pular-build", action="store_true", help="não executa o Gradle; empacota saídas já existentes")
    ap.add_argument("--offline", action="store_true", help="passa --offline ao Gradle")
    ap.add_argument("--fonte-jellyfin", type=Path, help="tarball .tar.gz ou diretório/repo local da extensão Jellyfin")
    ap.add_argument("--fonte-ffmpeg", type=Path, help="tarball .tar.gz ou diretório/repo local do FFmpeg")
    ap.add_argument("--cache-fontes", type=Path, help="pasta de cache para os tarballs de fonte")
    ap.add_argument("--sem-rede", action="store_true", help="falha se os tarballs não estiverem disponíveis localmente")
    args = ap.parse_args(argv)

    try:
        out = empacotar_release(
            raiz=raiz,
            outputs_dir=args.outputs_dir,
            destino=args.destino,
            pular_build=args.pular_build,
            offline=args.offline,
            fonte_jellyfin=args.fonte_jellyfin,
            fonte_ffmpeg=args.fonte_ffmpeg,
            cache_fontes=args.cache_fontes,
            sem_rede=args.sem_rede,
        )
        print(f"Release empacotado com fontes GPL-3.0 em {out}")
        return 0
    except Exception as e:  # noqa: BLE001
        print(f"ERRO: {e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
