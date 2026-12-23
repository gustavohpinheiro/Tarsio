#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 gustavohpinheiro
"""Embute a fonte Nunito (recorte latino) e o mascote do app em public/index.html.

A CSP da página bloqueia fontes e imagens por URL; o phone.js lê estes blocos de dados e os usa por
`FontFace` (bytes) e `<canvas>`, sem requisição nenhuma. Requer fonttools e brotli.
Depois de rodar, atualize os hashes com `node scripts/integrity.mjs`.
"""
import base64
import io
import re
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

RAIZ = Path(__file__).resolve().parents[3]
FONTE = RAIZ / "apps/tizen_web/src/assets/fonts/Nunito-wght.ttf"
MASCOTE = RAIZ / "apps/tizen_web/src/assets/brand/mascot.png"
PAGINA = RAIZ / "apps/relay/public/index.html"


def fonte_recortada() -> bytes:
    fonte = TTFont(FONTE, recalcTimestamp=False)
    fonte = instancer.instantiateVariableFont(fonte, {"wght": (400, 800)})
    # o recorte precisa da fonte relida: a instância em memória ainda tem tabelas carregadas sob demanda
    temporaria = io.BytesIO()
    fonte.save(temporaria)
    temporaria.seek(0)
    fonte = TTFont(temporaria, recalcTimestamp=False)
    opcoes = subset.Options(flavor="woff2", layout_features=["kern", "liga"], name_IDs=["*"])
    recorte = subset.Subsetter(opcoes)
    recorte.populate(unicodes=[*range(0x20, 0x7F), *range(0xA0, 0x100), 0x2013, 0x2014, 0x2018, 0x2019,
                               0x201C, 0x201D, 0x2022, 0x2026, 0x2212])
    recorte.subset(fonte)
    saida = io.BytesIO()
    fonte.flavor = "woff2"
    fonte.save(saida)
    return saida.getvalue()


def main() -> None:
    pagina = PAGINA.read_text(encoding="utf-8")
    for ident, dados in (("asset-font", fonte_recortada()), ("asset-mascot", MASCOTE.read_bytes())):
        bloco = f'<script type="text/plain" id="{ident}">{base64.b64encode(dados).decode()}</script>'
        pagina, trocas = re.subn(f'<script type="text/plain" id="{ident}">[^<]*</script>', lambda _: bloco, pagina)
        if trocas != 1:
            raise SystemExit(f"bloco {ident} ausente em {PAGINA}")
    PAGINA.write_text(pagina, encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
