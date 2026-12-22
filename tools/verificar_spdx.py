#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 gustavohpinheiro
"""Verifica o cabeçalho SPDX e de copyright em todos os arquivos-fonte próprios do Tarsio.

Uso:
    python tools/verificar_spdx.py [--raiz PASTA]
"""
from __future__ import annotations

import argparse
import re
import subprocess
import sys
from pathlib import Path

RAIZ_PADRAO = Path(__file__).resolve().parents[1]

EXTENSOES = {".rs", ".ts", ".js", ".mjs", ".cjs", ".mts", ".kt", ".kts", ".py", ".css", ".html"}
IGNORAR_CAMINHOS = (
    r"(^|/)(node_modules|target|target-legacy|dist|build|\.gradle|\.kotlin|\.git|jniLibs)/",
    r"(^|/)apps/tizen_web/(src/wasm(-legacy)?|tests/wasm-node)/",
    r"(^|/)painel/(src/wasm|tests/wasm-node)/",
    r"(^|/)apps/android_tv/decoder_ffmpeg/src/",
)
IGNORAR_RX = re.compile("|".join(IGNORAR_CAMINHOS))

SPDX_LINE = "SPDX-License-Identifier: GPL-3.0-or-later"
COPY_LINE = "Copyright (C) 2026 gustavohpinheiro"


def listar_arquivos(raiz: Path) -> list[Path]:
    """Lista arquivos-fonte rastreados pelo Git (ou via varredura se fora de repositório git)."""
    try:
        r = subprocess.run(
            ["git", "ls-files", "--cached", "--others", "--exclude-standard", "-z", "."],
            cwd=raiz,
            capture_output=True,
            check=True,
        )
        rels = [p for p in r.stdout.decode("utf-8").split("\0") if p]
        candidatos = [raiz / p for p in rels]
    except (OSError, subprocess.CalledProcessError):
        candidatos = [p for p in raiz.rglob("*") if p.is_file()]

    saida: list[Path] = []
    for p in sorted(candidatos):
        if not p.is_file():
            continue
        rel = p.relative_to(raiz).as_posix()
        if IGNORAR_RX.search(rel):
            continue
        if p.suffix.lower() in EXTENSOES:
            saida.append(p)
    return saida


def verificar_arquivo(caminho: Path) -> bool:
    """Confere que as primeiras linhas do arquivo contêm o identificador SPDX e o copyright."""
    try:
        texto = caminho.read_text(encoding="utf-8")
    except UnicodeDecodeError:
        return False
    cabecalho = "\n".join(texto.splitlines()[:10])
    return SPDX_LINE in cabecalho and COPY_LINE in cabecalho


def verificar_raiz(raiz: Path) -> list[str]:
    """Devolve caminhos relativos (POSIX) sem cabeçalho SPDX/copyright válido."""
    faltando: list[str] = []
    for arq in listar_arquivos(raiz):
        if not verificar_arquivo(arq):
            faltando.append(arq.relative_to(raiz).as_posix())
    return faltando


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description="Verifica cabeçalhos SPDX nos fontes do Tarsio.")
    ap.add_argument("--raiz", type=Path, default=RAIZ_PADRAO, help="Raiz dos fontes (padrão: projeto)")
    args = ap.parse_args(argv)
    raiz = args.raiz.resolve()
    arquivos = listar_arquivos(raiz)
    faltando = [a.relative_to(raiz).as_posix() for a in arquivos if not verificar_arquivo(a)]
    if faltando:
        print(f"ERRO: {len(faltando)} arquivo(s) sem cabeçalho SPDX/copyright:", file=sys.stderr)
        for rel in faltando[:100]:
            print(f"  {rel}", file=sys.stderr)
        if len(faltando) > 100:
            print(f"  ... e mais {len(faltando) - 100}", file=sys.stderr)
        return 1
    print(f"OK: {len(arquivos)} arquivo(s)-fonte verificados com SPDX GPL-3.0-or-later.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
