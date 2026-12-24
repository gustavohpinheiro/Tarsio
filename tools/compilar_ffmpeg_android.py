#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 gustavohpinheiro
"""Baixa e compila o FFmpeg (LGPL-2.1-or-later) e a ponte JNI do Media3 para Android.

Uso:
    python tools/compilar_ffmpeg_android.py [--destino PASTA] [--cache-dir PASTA]
        [--ndk-dir PASTA] [--sem-rede] [--forcar]

Compila as bibliotecas estáticas mínimas do FFmpeg (`libavutil`, `libavcodec`, `libswresample`)
apenas em modo LGPL (sem flags GPL, nonfree ou version3) e gera a biblioteca compartilhada
`libffmpegJNI.so` (alinhada a 16 KB) para `armeabi-v7a`, `arm64-v8a`, `x86` e `x86_64`.

Os tarballs e artefatos compilados ficam em cache fora do Git (`~/.cache/tarsio/ffmpeg-android`
por padrão) e são copiados para `--destino` (`apps/android_tv/decoder_ffmpeg/build/generated/ffmpegJniLibs`).
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import re
import shutil
import struct
import subprocess
import sys
import tarfile
import urllib.request
from pathlib import Path

FFMPEG_VERSION = "6.0.1"
FFMPEG_TARBALL = f"ffmpeg-{FFMPEG_VERSION}.tar.xz"
FFMPEG_URLS = (
    f"https://ffmpeg.org/releases/{FFMPEG_TARBALL}",
)
FFMPEG_SHA256 = "9b16b8731d78e596b4be0d720428ca42df642bb2d78342881ff7f5bc29fc9623"
FFMPEG_LICENSE = "LGPL-2.1-or-later"

NDK_VERSION_PADRAO = "26.1.10909125"
ANDROID_API = 23
ABIS = ("armeabi-v7a", "arm64-v8a", "x86", "x86_64")

# Apenas decodificadores de áudio LGPL necessários ao Media3 decoder_ffmpeg.
DECODERS = (
    "ac3",
    "eac3",
    "dca",
    "truehd",
    "mlp",
    "aac",
    "mp3",
    "flac",
    "alac",
    "opus",
    "vorbis",
)

COMMON_OPTIONS = (
    "--target-os=android",
    "--enable-static",
    "--disable-shared",
    "--disable-doc",
    "--disable-programs",
    "--disable-network",
    "--disable-everything",
    "--disable-avdevice",
    "--disable-avformat",
    "--disable-swscale",
    "--disable-postproc",
    "--disable-avfilter",
    "--disable-symver",
    "--enable-swresample",
    "--extra-ldexeflags=-pie",
    "--disable-v4l2-m2m",
    "--disable-vulkan",
)


def achar_raiz() -> Path:
    p = Path(__file__).resolve().parent
    while p != p.parent:
        if (p / "apps" / "android_tv" / "settings.gradle.kts").is_file():
            return p
        p = p.parent
    raise RuntimeError("não foi possível localizar a raiz com apps/android_tv/settings.gradle.kts")


def opcoes_comuns() -> list[str]:
    return [*COMMON_OPTIONS, *(f"--enable-decoder={d}" for d in DECODERS)]


# O APK não leva a libc++_shared.so (o FFmpeg é a única biblioteca C++ do app): sem a STL estática o
# Android não carrega a libffmpegJNI.so e o áudio AC-3/E-AC-3/DTS por software para de existir.
LINK_STL = "-static-libstdc++"


def verificar_stl_estatica(so: Path) -> None:
    if b"libc++_shared.so" in so.read_bytes():
        raise RuntimeError(f"{so}: depende da libc++_shared.so, que não vai no APK")


def chave_config() -> str:
    payload = json.dumps(
        {
            "ffmpeg": FFMPEG_VERSION,
            "sha256": FFMPEG_SHA256,
            "api": ANDROID_API,
            "abis": list(ABIS),
            "opcoes": opcoes_comuns(),
            "stl": LINK_STL,
        },
        sort_keys=True,
    ).encode("utf-8")
    return hashlib.sha256(payload).hexdigest()[:12]


def cache_padrao() -> Path:
    env = os.environ.get("TARSIO_FFMPEG_CACHE")
    if env:
        return Path(env).expanduser()
    return Path.home() / ".cache" / "tarsio" / "ffmpeg-android"


def destino_padrao(raiz: Path) -> Path:
    return raiz / "apps" / "android_tv" / "decoder_ffmpeg" / "build" / "generated" / "ffmpegJniLibs"


def jni_source_padrao(raiz: Path) -> Path:
    return raiz / "apps" / "android_tv" / "decoder_ffmpeg" / "src" / "main" / "jni" / "ffmpeg_jni.cc"


def sha256_arquivo(caminho: Path) -> str:
    h = hashlib.sha256()
    with caminho.open("rb") as f:
        for bloco in iter(lambda: f.read(1 << 20), b""):
            h.update(bloco)
    return h.hexdigest()


def validar_tarball_ffmpeg(caminho: Path) -> None:
    if not caminho.is_file() or caminho.stat().st_size == 0:
        raise RuntimeError(f"tarball do FFmpeg ausente ou vazio: {caminho}")
    obtido = sha256_arquivo(caminho)
    if obtido != FFMPEG_SHA256:
        raise RuntimeError(
            f"SHA-256 inválido para {caminho.name}: esperado {FFMPEG_SHA256}, obtido {obtido}"
        )


def obter_tarball_ffmpeg(cache_dir: Path, sem_rede: bool) -> Path:
    cache_dir.mkdir(parents=True, exist_ok=True)
    tarball = cache_dir / FFMPEG_TARBALL
    if tarball.is_file():
        validar_tarball_ffmpeg(tarball)
        return tarball
    if sem_rede:
        raise RuntimeError(
            f"tarball oficial do FFmpeg ({FFMPEG_TARBALL}) ausente em {cache_dir} no modo --sem-rede"
        )
    tmp = tarball.with_suffix(".tmp")
    ultimo_erro: Exception | None = None
    for url in FFMPEG_URLS:
        try:
            req = urllib.request.Request(url, headers={"User-Agent": "tarsio-ffmpeg-build/1.0"})
            with urllib.request.urlopen(req, timeout=180) as resp, tmp.open("wb") as out:
                shutil.copyfileobj(resp, out)
            validar_tarball_ffmpeg(tmp)
            tmp.replace(tarball)
            return tarball
        except Exception as e:  # noqa: BLE001
            ultimo_erro = e
            tmp.unlink(missing_ok=True)
    raise RuntimeError(f"falha ao baixar {FFMPEG_TARBALL}: {ultimo_erro}")


def achar_sdk_dir(raiz: Path) -> Path | None:
    lp = raiz / "apps" / "android_tv" / "local.properties"
    if lp.is_file():
        for linha in lp.read_text(encoding="utf-8").splitlines():
            if linha.startswith("sdk.dir="):
                bruto = linha.split("=", 1)[1].replace("\\:", ":").replace("\\\\", "\\").strip()
                if bruto:
                    p = Path(bruto)
                    if p.is_dir():
                        return p
    for var in ("ANDROID_HOME", "ANDROID_SDK_ROOT"):
        val = os.environ.get(var, "").strip()
        if val and Path(val).is_dir():
            return Path(val)
    return None


def achar_ndk(raiz: Path, ndk_arg: Path | None) -> Path:
    candidatos: list[Path] = []
    if ndk_arg is not None:
        candidatos.append(ndk_arg)
    for var in ("ANDROID_NDK_HOME", "ANDROID_NDK_ROOT", "NDK_PATH"):
        val = os.environ.get(var, "").strip()
        if val:
            candidatos.append(Path(val))
    sdk = achar_sdk_dir(raiz)
    if sdk is not None:
        candidatos.append(sdk / "ndk" / NDK_VERSION_PADRAO)
        ndk_base = sdk / "ndk"
        if ndk_base.is_dir():
            candidatos.extend(sorted(ndk_base.iterdir(), reverse=True))
    for cand in candidatos:
        if (cand / "toolchains" / "llvm" / "prebuilt").is_dir():
            if cand.name != NDK_VERSION_PADRAO:
                print(
                    f"AVISO: usando Android NDK '{cand.name}' diferente do esperado '{NDK_VERSION_PADRAO}'.",
                    file=sys.stderr,
                )
            return cand
    raise RuntimeError(
        "Android NDK não encontrado; defina ANDROID_NDK_HOME, ANDROID_HOME ou passe --ndk-dir"
    )


def host_tag_ndk(ndk_dir: Path) -> str:
    prebuilt = ndk_dir / "toolchains" / "llvm" / "prebuilt"
    sis = platform.system().lower()
    if sis == "windows":
        preferidos = ["windows-x86_64"]
    elif sis == "darwin":
        preferidos = ["darwin-arm64", "darwin-x86_64"]
    else:
        preferidos = ["linux-x86_64"]
    for tag in preferidos:
        if (prebuilt / tag / "bin").is_dir():
            return tag
    dirs = [d.name for d in prebuilt.iterdir() if d.is_dir()]
    if dirs:
        return dirs[0]
    raise RuntimeError(f"nenhum toolchain LLVM encontrado em {prebuilt}")


def caminho_posix(p: Path, bash_exe: Path) -> str:
    s = p.resolve().as_posix()
    if os.name != "nt":
        return s
    # Converte C:/... para /c/... (formato POSIX do MSYS2).
    if len(s) >= 2 and s[1] == ":":
        drive = s[0].lower()
        rest = s[2:]
        return f"/{drive}{rest}"
    return s


def achar_bash_e_path() -> tuple[Path, list[Path]]:
    if os.name != "nt":
        bash = shutil.which("bash")
        if not bash:
            raise RuntimeError("bash não encontrado no PATH")
        if not shutil.which("make"):
            raise RuntimeError("make não encontrado no PATH")
        return Path(bash), []
    candidatos: list[Path] = []
    msys_env = os.environ.get("MSYS2_DIR", "").strip()
    if msys_env:
        candidatos.append(Path(msys_env) / "usr" / "bin")
    candidatos.append(Path(r"C:\msys64\usr\bin"))
    for usr_bin in candidatos:
        bash = usr_bin / "bash.exe"
        make = usr_bin / "make.exe"
        if bash.is_file() and make.is_file():
            return bash, [usr_bin]
    raise RuntimeError(
        "MSYS2 com 'make' não encontrado no Windows (esperado C:\\msys64\\usr\\bin\\bash.exe e make.exe; "
        "defina MSYS2_DIR se instalado em outra pasta). O Git Bash não inclui 'make'. "
        "Instale o MSYS2 e o pacote 'make' (pacman -S make)."
    )


def rodar_bash(bash: Path, extra_paths: list[Path], cwd: Path, script: str, tmp_dir: Path | None = None) -> None:
    env = os.environ.copy()
    if extra_paths:
        prefixo = os.pathsep.join(str(p) for p in extra_paths)
        env["PATH"] = prefixo + os.pathsep + env.get("PATH", "")
    if tmp_dir is not None:
        tmp_dir.mkdir(parents=True, exist_ok=True)
        tmp_win = tmp_dir.resolve().as_posix()
        env["TMPDIR"] = tmp_win
        env["TEMP"] = tmp_win
        env["TMP"] = tmp_win
    # Remove MSYS2_ARG_CONV_EXCL se existir, para que caminhos /c/... passem convertidos para clang.exe.
    env.pop("MSYS2_ARG_CONV_EXCL", None)
    r = subprocess.run([str(bash), "-c", script], cwd=cwd, env=env)
    if r.returncode != 0:
        raise RuntimeError(f"comando de build falhou (código {r.returncode})")


def verificar_config_h_lgpl(config_h: Path) -> None:
    texto = config_h.read_text(encoding="utf-8", errors="replace")
    checks = {
        "CONFIG_GPL": "0",
        "CONFIG_NONFREE": "0",
        "CONFIG_GPLV3": "0",
        "CONFIG_LGPLV3": "0",
        "CONFIG_NETWORK": "0",
        "CONFIG_FFMPEG": "0",
        "CONFIG_FFPLAY": "0",
        "CONFIG_FFPROBE": "0",
    }
    for chave, esperado in checks.items():
        m = re.search(rf"^#define\s+{chave}\s+(\d+)\s*$", texto, re.MULTILINE)
        if not m or m.group(1) != esperado:
            raise RuntimeError(f"{config_h}: {chave} esperado={esperado}, obtido={m.group(1) if m else 'ausente'}")
    cfg = re.search(r'^#define\s+FFMPEG_CONFIGURATION\s+"([^"]*)"', texto, re.MULTILINE)
    if not cfg:
        raise RuntimeError(f"{config_h}: FFMPEG_CONFIGURATION ausente")
    if re.search(r"--enable-(?:gpl|nonfree|version3)\b", cfg.group(1)):
        raise RuntimeError(f"{config_h}: flag não-LGPL encontrada em FFMPEG_CONFIGURATION")


def verificar_elf_16kb(so_path: Path, esperado_64bit: bool) -> None:
    b = so_path.read_bytes()
    if len(b) < 64 or b[:4] != b"\x7fELF":
        raise RuntimeError(f"{so_path} não é um ELF válido")
    classe64 = b[4] == 2
    if classe64 != esperado_64bit:
        raise RuntimeError(f"{so_path}: classe ELF inesperada (64bit={classe64})")
    endian = ">" if b[5] == 2 else "<"
    phoff = struct.unpack_from(endian + ("Q" if classe64 else "I"), b, 0x20 if classe64 else 0x1C)[0]
    phentsize = struct.unpack_from(endian + "H", b, 0x36 if classe64 else 0x2A)[0]
    phnum = struct.unpack_from(endian + "H", b, 0x38 if classe64 else 0x2C)[0]
    min_align = None
    for i in range(phnum):
        off = phoff + i * phentsize
        p_type = struct.unpack_from(endian + "I", b, off)[0]
        if p_type != 1:  # PT_LOAD
            continue
        p_align = struct.unpack_from(endian + ("Q" if classe64 else "I"), b, off + (48 if classe64 else 28))[0]
        min_align = p_align if min_align is None else min(min_align, p_align)
    if esperado_64bit and (min_align is None or min_align < 16384):
        raise RuntimeError(f"{so_path}: alinhamento LOAD {min_align} < 16384")


def specs_abi(abi: str, toolchain_bin: Path, api: int) -> dict[str, object]:
    api64 = max(api, 21)
    if abi == "armeabi-v7a":
        return {
            "arch": "arm",
            "cpu": "armv7-a",
            "cross_prefix": toolchain_bin / f"armv7a-linux-androideabi{api}-",
            "clangxx": toolchain_bin / f"armv7a-linux-androideabi{api}-clang++",
            "extra_cflags": "-march=armv7-a -mfloat-abi=softfp",
            "extra_ldflags": "-Wl,--fix-cortex-a8",
            "disable_asm": False,
            "is_64": False,
            "bsymbolic": False,
        }
    if abi == "arm64-v8a":
        return {
            "arch": "aarch64",
            "cpu": "armv8-a",
            "cross_prefix": toolchain_bin / f"aarch64-linux-android{api64}-",
            "clangxx": toolchain_bin / f"aarch64-linux-android{api64}-clang++",
            "extra_cflags": "",
            "extra_ldflags": "",
            "disable_asm": False,
            "is_64": True,
            "bsymbolic": True,
        }
    if abi == "x86":
        return {
            "arch": "x86",
            "cpu": "i686",
            "cross_prefix": toolchain_bin / f"i686-linux-android{api}-",
            "clangxx": toolchain_bin / f"i686-linux-android{api}-clang++",
            "extra_cflags": "",
            "extra_ldflags": "",
            "disable_asm": True,
            "is_64": False,
            "bsymbolic": False,
        }
    if abi == "x86_64":
        return {
            "arch": "x86_64",
            "cpu": "x86-64",
            "cross_prefix": toolchain_bin / f"x86_64-linux-android{api64}-",
            "clangxx": toolchain_bin / f"x86_64-linux-android{api64}-clang++",
            "extra_cflags": "",
            "extra_ldflags": "",
            "disable_asm": True,
            "is_64": True,
            "bsymbolic": False,
        }
    raise RuntimeError(f"ABI desconhecida: {abi}")


def compilar_ffmpeg(
    raiz: Path,
    destino: Path,
    cache_dir: Path,
    ndk_arg: Path | None = None,
    jni_src: Path | None = None,
    sem_rede: bool = False,
    forcar: bool = False,
) -> Path:
    jni_cc = jni_src or jni_source_padrao(raiz)
    if not jni_cc.is_file():
        raise RuntimeError(f"arquivo JNI não encontrado: {jni_cc}")
    jni_hash = sha256_arquivo(jni_cc)[:12]

    ndk_dir = achar_ndk(raiz, ndk_arg)
    tag = host_tag_ndk(ndk_dir)
    toolchain_bin = ndk_dir / "toolchains" / "llvm" / "prebuilt" / tag / "bin"

    build_id = f"ffmpeg-{FFMPEG_VERSION}-ndk{ndk_dir.name}-api{ANDROID_API}-{chave_config()}-{jni_hash}"
    build_cache = cache_dir / "builds" / build_id
    cache_jni = build_cache / "jniLibs"
    cache_cfg = build_cache / "config"
    manifesto = build_cache / "manifest.json"

    pronto = (
        not forcar
        and manifesto.is_file()
        and all((cache_jni / abi / "libffmpegJNI.so").is_file() for abi in ABIS)
        and all((cache_cfg / abi / "config.h").is_file() for abi in ABIS)
    )

    if not pronto:
        tarball = obter_tarball_ffmpeg(cache_dir, sem_rede=sem_rede)
        bash, extra_paths = achar_bash_e_path()
        work = cache_dir / "work" / build_id
        src_dir = work / f"ffmpeg-{FFMPEG_VERSION}"
        if forcar or not src_dir.is_dir():
            if work.exists():
                shutil.rmtree(work)
            work.mkdir(parents=True, exist_ok=True)
            with tarfile.open(tarball, "r:xz") as tf:
                if sys.version_info >= (3, 12):
                    tf.extractall(work, filter="data")
                else:
                    tf.extractall(work)
        if not src_dir.is_dir():
            raise RuntimeError(f"diretório extraído inesperado em {work}")
        tmp_dir = work / "tmp"

        jobs = max(1, min(os.cpu_count() or 4, 8))
        staging = build_cache.with_name(build_id + ".staging")
        if forcar and staging.exists():
            shutil.rmtree(staging)
        staging_jni = staging / "jniLibs"
        staging_cfg = staging / "config"
        staging_jni.mkdir(parents=True, exist_ok=True)
        staging_cfg.mkdir(parents=True, exist_ok=True)

        src_posix = caminho_posix(src_dir, bash)
        tc_posix = caminho_posix(toolchain_bin, bash)
        jni_posix = caminho_posix(jni_cc, bash)
        comuns_str = " ".join(opcoes_comuns())

        for abi in ABIS:
            out_so_dir = staging_jni / abi
            out_so = out_so_dir / "libffmpegJNI.so"
            cfg_dst_abi = staging_cfg / abi / "config.h"
            spec = specs_abi(abi, toolchain_bin, ANDROID_API)
            if not forcar and out_so.is_file() and cfg_dst_abi.is_file():
                verificar_config_h_lgpl(cfg_dst_abi)
                verificar_elf_16kb(out_so, esperado_64bit=bool(spec["is_64"]))
                continue

            cross_posix = caminho_posix(Path(str(spec["cross_prefix"])), bash)
            # No Windows, wrappers clang sem extensão funcionam direto no bash; clang++ também.
            clangxx_posix = caminho_posix(Path(str(spec["clangxx"])), bash)
            libdir_rel = f"android-libs/{abi}"
            cfg_h = src_dir / "config.h"
            libs_ok = all(
                (src_dir / libdir_rel / f"lib{lib}.a").is_file()
                for lib in ("avcodec", "swresample", "avutil")
            )
            cfg_matches = (
                not forcar
                and libs_ok
                and cfg_h.is_file()
                and f"--libdir={libdir_rel}" in cfg_h.read_text(encoding="utf-8", errors="replace")
            )
            if not cfg_matches:
                extra_cfg: list[str] = []
                if spec["disable_asm"]:
                    extra_cfg.append("--disable-asm")
                if spec["extra_cflags"]:
                    extra_cfg.append(f'--extra-cflags="{spec["extra_cflags"]}"')
                if spec["extra_ldflags"]:
                    extra_cfg.append(f'--extra-ldflags="{spec["extra_ldflags"]}"')

                cmd_ff = f"""set -eu
cd "{src_posix}"
if [ -f ffbuild/config.mak ]; then make distclean >/dev/null 2>&1 || true; fi
./configure \\
  --libdir="{libdir_rel}" \\
  --arch={spec["arch"]} \\
  --cpu={spec["cpu"]} \\
  --cross-prefix="{cross_posix}" \\
  --nm="{tc_posix}/llvm-nm" \\
  --ar="{tc_posix}/llvm-ar" \\
  --ranlib="{tc_posix}/llvm-ranlib" \\
  --strip="{tc_posix}/llvm-strip" \\
  {" ".join(extra_cfg)} \\
  {comuns_str}
make -j{jobs}
make install-libs
"""
                print(f"[ffmpeg-lgpl] Compilando FFmpeg {FFMPEG_VERSION} ({abi})...")
                rodar_bash(bash, extra_paths, src_dir, cmd_ff, tmp_dir=tmp_dir)

            verificar_config_h_lgpl(cfg_h)
            (staging_cfg / abi).mkdir(parents=True, exist_ok=True)
            shutil.copy2(cfg_h, cfg_dst_abi)

            out_so_dir.mkdir(parents=True, exist_ok=True)
            out_so_posix = caminho_posix(out_so, bash)
            libdir_posix = f"{src_posix}/{libdir_rel}"

            link_opts = [LINK_STL, "-Wl,-z,max-page-size=16384", "-Wl,--exclude-libs,ALL"]
            if spec["bsymbolic"]:
                link_opts.append("-Wl,-Bsymbolic")
            cmd_jni = f"""set -eu
"{clangxx_posix}" -std=c++11 -O2 -fPIC -shared \\
  -idirafter "{src_posix}" \\
  "{jni_posix}" \\
  "{libdir_posix}/libswresample.a" \\
  "{libdir_posix}/libavcodec.a" \\
  "{libdir_posix}/libavutil.a" \\
  -landroid -llog -lm -lz \\
  {" ".join(link_opts)} \\
  -o "{out_so_posix}"
"{tc_posix}/llvm-strip" --strip-unneeded "{out_so_posix}"
"""
            print(f"[ffmpeg-lgpl] Linkando libffmpegJNI.so ({abi})...")
            rodar_bash(bash, extra_paths, src_dir, cmd_jni, tmp_dir=tmp_dir)
            verificar_elf_16kb(out_so, esperado_64bit=bool(spec["is_64"]))
            verificar_stl_estatica(out_so)

        shutil.rmtree(work, ignore_errors=True)
        (staging / "manifest.json").write_text(
            json.dumps(
                {
                    "ffmpeg_version": FFMPEG_VERSION,
                    "tarball": FFMPEG_TARBALL,
                    "sha256": FFMPEG_SHA256,
                    "license": FFMPEG_LICENSE,
                    "ndk": ndk_dir.name,
                    "android_api": ANDROID_API,
                    "decoders": list(DECODERS),
                    "options": opcoes_comuns(),
                },
                indent=2,
            )
            + "\n",
            encoding="utf-8",
        )
        if build_cache.exists():
            shutil.rmtree(build_cache)
        staging.replace(build_cache)

    # Copia para o destino usado pelo Gradle (apenas se ausente ou diferente).
    for abi in ABIS:
        src_so = cache_jni / abi / "libffmpegJNI.so"
        dst_so = destino / abi / "libffmpegJNI.so"
        dst_so.parent.mkdir(parents=True, exist_ok=True)
        if not dst_so.is_file() or dst_so.stat().st_size != src_so.stat().st_size or sha256_arquivo(dst_so) != sha256_arquivo(src_so):
            shutil.copy2(src_so, dst_so)
    # Grava metadados no diretório de destino sem incluir binários extras no APK (jniLibs só pega *.so).
    (destino.parent / "ffmpeg-lgpl-manifest.json").write_text(
        manifesto.read_text(encoding="utf-8"),
        encoding="utf-8",
    )
    cfg_dst = destino.parent / "ffmpeg-config"
    cfg_dst.mkdir(parents=True, exist_ok=True)
    for abi in ABIS:
        shutil.copy2(cache_cfg / abi / "config.h", cfg_dst / f"config-{abi}.h")
    return destino


def main(argv: list[str] | None = None) -> int:
    raiz = achar_raiz()
    ap = argparse.ArgumentParser(description="Compila o FFmpeg LGPL e libffmpegJNI.so para Android (4 ABIs).")
    ap.add_argument("--destino", type=Path, default=destino_padrao(raiz))
    ap.add_argument("--cache-dir", type=Path, default=cache_padrao())
    ap.add_argument("--ndk-dir", type=Path)
    ap.add_argument("--jni-src", type=Path)
    ap.add_argument("--sem-rede", action="store_true")
    ap.add_argument("--forcar", action="store_true")
    args = ap.parse_args(argv)

    try:
        out = compilar_ffmpeg(
            raiz=raiz,
            destino=args.destino,
            cache_dir=args.cache_dir,
            ndk_arg=args.ndk_dir,
            jni_src=args.jni_src,
            sem_rede=args.sem_rede,
            forcar=args.forcar,
        )
        print(f"FFmpeg {FFMPEG_VERSION} ({FFMPEG_LICENSE}) pronto em {out}")
        return 0
    except Exception as e:  # noqa: BLE001
        print(f"ERRO: {e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
