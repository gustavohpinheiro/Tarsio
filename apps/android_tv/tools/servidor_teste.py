#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 gustavohpinheiro
"""Servidor de teste LOCAL para medir memória. Nada aqui toca um provedor real.

  python servidor_teste.py gerar  <pasta> [--canais 24000 --filmes 186000 --series 15833]
  python servidor_teste.py servir <pasta> [--porta 8099]

`gerar` cria lista.m3u (nomes fictícios; capas em http://10.0.2.2:PORTA/c/<n>.jpg), 300 capas JPEG
300x450 distintas, 40 logos de canal e um vídeo H.264 720p de 2 min (precisa do ffmpeg).
`servir` escuta so em 127.0.0.1 (o emulador alcanca por 10.0.2.2) e atende a pasta com Range (vídeo) e responde /c/<n>.jpg com a capa n % 300, de modo que
cada item tem uma URL própria (cache e decodificação por URL, como num provedor real).
"""
import argparse, os, random, re, subprocess, sys
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer

SIL = ["Aurora", "Bruma", "Cinza", "Delta", "Eclipse", "Farol", "Gelo", "Horizonte", "Ilha", "Jade", "Kairos", "Lume",
       "Maré", "Névoa", "Oásis", "Prisma", "Quartzo", "Ruína", "Sombra", "Tundra", "Umbra", "Vento", "Xisto", "Zênite"]
SUB = ["do Norte", "Perdido", "Final", "Distante", "de Vidro", "Selvagem", "Eterno", "Invisível", "Dourado", "Azul"]


def titulo(rng, i):
    return f"{rng.choice(SIL)} {rng.choice(SUB)} {i}"


def gerar(pasta, canais, filmes, series, porta, video=True):
    from PIL import Image, ImageDraw
    os.makedirs(os.path.join(pasta, "capas"), exist_ok=True)
    rng = random.Random(7)
    for n in range(300):
        img = Image.new("RGB", (300, 450))
        d = ImageDraw.Draw(img)
        c1 = (rng.randrange(256), rng.randrange(256), rng.randrange(256))
        c2 = (rng.randrange(256), rng.randrange(256), rng.randrange(256))
        for y in range(450):
            t = y / 449
            d.line([(0, y), (300, y)], fill=tuple(int(c1[k] * (1 - t) + c2[k] * t) for k in range(3)))
        for _ in range(40):  # ruído de formas: JPEG realista (~40 KB)
            x, y = rng.randrange(300), rng.randrange(450)
            r = rng.randrange(8, 70)
            d.ellipse([x - r, y - r, x + r, y + r], outline=tuple(rng.randrange(256) for _ in range(3)), width=2)
        d.text((20, 200), f"CAPA {n}", fill=(255, 255, 255))
        img.save(os.path.join(pasta, "capas", f"{n}.jpg"), quality=82)
    for n in range(40):
        img = Image.new("RGB", (96, 96), tuple(rng.randrange(256) for _ in range(3)))
        ImageDraw.Draw(img).text((30, 40), f"TV{n}", fill=(255, 255, 255))
        img.save(os.path.join(pasta, "capas", f"l{n}.png"))
    base = f"http://10.0.2.2:{porta}"
    with open(os.path.join(pasta, "lista.m3u"), "w", encoding="utf-8") as f:
        f.write("#EXTM3U\n")
        for i in range(canais):
            f.write(f'#EXTINF:-1 tvg-id="c{i}" tvg-logo="{base}/c/l{i % 40}.png" group-title="Canais {i % 60}",{titulo(rng, i)} TV\n{base}/live/u/p/{i}.ts\n')
        for i in range(filmes):
            f.write(f'#EXTINF:-1 tvg-logo="{base}/c/{i}.jpg" group-title="Filmes {i % 80}",{titulo(rng, i)} ({1980 + i % 45})\n{base}/movie/u/p/{i}.mp4\n')
        for i in range(series):
            s, e = 1 + i % 3, 1 + i % 8
            f.write(f'#EXTINF:-1 tvg-logo="{base}/c/{i + 1000}.jpg" group-title="Séries {i % 40}",{titulo(rng, i)} S{s:02d}E{e:02d}\n{base}/series/u/p/{i}.mkv\n')
    if video:
        subprocess.run(["ffmpeg", "-y", "-f", "lavfi", "-i", "testsrc2=size=1280x720:rate=25", "-f", "lavfi", "-i", "sine=frequency=440",
                        "-t", "120", "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-c:a", "aac",
                        os.path.join(pasta, "video.mp4")], check=True)


class H(SimpleHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def translate_path(self, path):
        m = re.match(r"^/c/(l?)(\d+)\.(jpg|png)", path)
        if m:
            n = int(m.group(2)) % (40 if m.group(1) else 300)
            return os.path.join(self.directory, "capas", f"{m.group(1)}{n}.{m.group(3)}")
        if re.match(r"^/(live|movie|series)/", path):
            return os.path.join(self.directory, "video.mp4")
        return super().translate_path(path)

    def send_head(self):  # Range para o vídeo
        rng = self.headers.get("Range")
        path = self.translate_path(self.path)
        if not rng or not os.path.isfile(path):
            return super().send_head()
        m = re.match(r"^bytes=(\d+)-(\d*)$", rng)
        size = os.path.getsize(path)
        if not m:  # Range malformado ou nao suportado (varias faixas, sufixo): serve o arquivo inteiro
            return super().send_head()
        a = int(m.group(1)); b = int(m.group(2)) if m.group(2) else size - 1
        b = min(b, size - 1)
        if a > b or a >= size:
            self.send_error(416, "Range Not Satisfiable")
            return None
        f = open(path, "rb"); f.seek(a)
        self.send_response(206)
        self.send_header("Content-Type", self.guess_type(path))
        self.send_header("Content-Range", f"bytes {a}-{b}/{size}")
        self.send_header("Content-Length", str(b - a + 1))
        self.send_header("Accept-Ranges", "bytes")
        self.end_headers()
        self._left = b - a + 1
        return f

    def copyfile(self, source, outputfile):
        left = getattr(self, "_left", None)
        try:
            if left is None:
                return super().copyfile(source, outputfile)
            while left > 0:
                chunk = source.read(min(65536, left))
                if not chunk: break
                outputfile.write(chunk); left -= len(chunk)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def log_message(self, *a):
        pass


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("cmd", choices=["gerar", "servir"])
    ap.add_argument("pasta")
    ap.add_argument("--canais", type=int, default=24000)
    ap.add_argument("--filmes", type=int, default=186000)
    ap.add_argument("--series", type=int, default=15833)
    ap.add_argument("--porta", type=int, default=8099)
    ap.add_argument("--sem-video", action="store_true")
    a = ap.parse_args()
    if a.cmd == "gerar":
        gerar(a.pasta, a.canais, a.filmes, a.series, a.porta, not a.sem_video)
    else:
        H.directory = os.path.abspath(a.pasta)
        ThreadingHTTPServer(("127.0.0.1", a.porta), lambda *x, **k: H(*x, directory=a.pasta, **k)).serve_forever()
