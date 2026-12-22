# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 gustavohpinheiro
"""Galeria original: uma mesma composição para SVG e VectorDrawable."""
from pathlib import Path
from xml.sax.saxutils import escape

root = Path(__file__).resolve().parents[2]
web = root / 'tizen_web/public/avatars'
android = root / 'android_tv/app/src/main/res/drawable'
web.mkdir(parents=True, exist_ok=True)
android.mkdir(parents=True, exist_ok=True)
# Ordem persistida nos perfis: nunca alterar os identificadores numéricos.
# espécie, acessório, fundo claro, fundo escuro, pelagem, focinho
personagens = [
 ('tarsio','classico','#67D8E9','#176386','#C98E5C','#F9D8A6'),
 ('tarsio','oculos','#C0A9EC','#5B4089','#D5A06D','#FFE0B5'),
 ('tarsio','fone','#ED8AAB','#78386F','#BE8559','#F5D19E'),
 ('tarsio','sono','#7084C5','#292B60','#CA986A','#F7DCB4'),
 ('coala','flor','#A6D7CD','#407D83','#A9B7BD','#E4E8DF'),
 ('canguru','laco','#F4BD84','#A85A63','#C99168','#F6D8AC'),
 ('petauro','estrelas','#B7BCEB','#55528A','#B3A9A4','#F3E4CF'),
 ('possum','coroa','#F0B8C8','#925978','#C4B1B0','#F7DFD9'),
 ('vombate','cachecol','#C2D99E','#5A8165','#A88670','#E4CEB3'),
 ('quokka','flor','#F6D981','#C37B54','#C79A68','#F8DFAC'),
 ('diabo','capa','#AE8BC7','#4C315E','#625567','#DBC7B5'),
 ('numbat','gravata','#F7B578','#A45349','#C47C51','#F8D9B1'),
 ('bilby','gorro','#98D8D9','#447A92','#9BAAB7','#F4DAD3'),
 ('cuscuz','coracao','#E8B5CF','#97568F','#D6B79B','#F8E5CB'),
 ('lemure','oculos_escuros','#F3C381','#A85C63','#B9B5AB','#EDE4D5'),
 ('galago','estrelas','#7999D5','#343E76','#B69070','#F5D3A8'),
 ('loris','laco','#C8D99E','#628361','#A98769','#F2D8B4'),
 ('tarsio','mago','#8E80D5','#393267','#CA9364','#F9DBAC'),
 ('coala','fone','#70C8D5','#325578','#AABCC2','#E9ECE2'),
 ('quokka','coroa','#F4B7A3','#B35F72','#C69A67','#F9DEAD'),
 ('petauro','bone','#92D9B9','#35777C','#B0A6A1','#F1E0CF'),
 ('possum','cachecol','#A5B4E0','#4E5F95','#BAA6A6','#F5DAD6'),
 ('bilby','gravata','#F4C990','#BD6F6B','#AAB5BF','#F7E3DA'),
 ('galago','halo','#F5D987','#B38579','#C49C75','#F8DBB1'),
]

def oval(cx, cy, rx, ry):
    return f'M{cx-rx} {cy}a{rx} {ry} 0 1 0 {2*rx} 0a{rx} {ry} 0 1 0 -{2*rx} 0z'

for index, (species, accessory, light, dark, fur, muzzle) in enumerate(personagens):
    shapes = []
    def path(d, color, opacity=None): shapes.append((d, color, opacity))
    def ellipse(x,y,rx,ry,color,opacity=None): path(oval(x,y,rx,ry),color,opacity)
    ink = '#26384A'
    # Os elementos são limitados ao círculo, que é compartilhado pelos dois formatos.
    if accessory == 'capa':
        path('M27 67 Q12 72 13 89 L83 89 Q84 72 69 67 Z','#E75869')
    # Orelhas externas com contorno, internas em pêssego.
    if species in ('bilby','canguru'):
        path('M23 43 Q8 25 17 8 Q23 2 34 29 L38 39 Z M73 43 Q88 25 79 8 Q73 2 62 29 L58 39 Z',ink)
        path('M23 35 Q15 22 19 12 Q23 10 31 32 Z M73 35 Q81 22 77 12 Q73 10 65 32 Z',fur)
        path('M23 30 Q19 21 20 16 Q23 16 28 30 Z M73 30 Q77 21 76 16 Q73 16 68 30 Z','#F0A49D')
    elif species in ('possum','numbat','lemure'):
        path('M15 42 L15 13 Q16 9 21 12 L38 27 L58 27 L75 12 Q80 9 81 13 L81 42 Z',ink)
        path('M19 36 L19 17 L33 29 Z M77 36 L77 17 L63 29 Z',fur)
        path('M22 29 L22 21 L29 28 Z M74 29 L74 21 L67 28 Z','#EFA9A4')
    else:
        ellipse(20,32,16,18,ink); ellipse(76,32,16,18,ink)
        ellipse(20,32,13,15,fur); ellipse(76,32,13,15,fur)
        ellipse(20,32,9,11,'#EDA49A'); ellipse(76,32,9,11,'#EDA49A')
        if species == 'coala':
            ellipse(20,32,10,12,'#D5DFDF'); ellipse(76,32,10,12,'#D5DFDF')
    # Cabeça, topete e faces arredondadas.
    ellipse(48,53,34,32,ink); ellipse(48,51,31,29,fur)
    path('M29 29 Q37 21 43 23 L48 17 L49 23 Q57 20 66 29 Q56 27 48 32 Q39 27 29 29 Z',fur)
    if species in ('lemure','loris','petauro','numbat'):
        ellipse(34,48,14,16,'#795D57'); ellipse(62,48,14,16,'#795D57')
        path('M46 25 L50 25 L51 44 L45 44 Z','#F2DFCA')
    ellipse(48,62,20,14,muzzle)
    # Olhos grandes com íris dourada e dois brilhos; a expressão sonolenta fecha-os.
    if accessory == 'sono':
        path('M23 49 Q34 58 44 49 L44 53 Q34 62 23 53 Z M52 49 Q62 58 73 49 L73 53 Q62 62 52 53 Z',ink)
    else:
        for x in (34,62):
            ellipse(x,48,13,14,ink); ellipse(x,48,10.5,11.5,'#EFAE47')
            ellipse(x,48,8,9,ink); ellipse(x-3,44,3,3.5,'#FFFFFF'); ellipse(x+3,52,1.3,1.4,'#B6E9F2')
    ellipse(23,61,4.5,2.5,'#EF8F91',.65); ellipse(73,61,4.5,2.5,'#EF8F91',.65)
    if species == 'coala': ellipse(48,60,5,7,'#495B64')
    else: ellipse(48,59,3,2.5,'#A96157')
    path('M47 61 L49 61 L49 64 Q52 67 56 63 L57 65 Q52 70 48 66 Q44 70 39 65 L40 63 Q44 67 47 64 Z',ink)
    if species == 'quokka': path('M39 66 Q48 75 57 66 Q55 74 48 74 Q41 74 39 66 Z',ink)
    if species == 'canguru':
        # Filhote visível na bolsa.
        path('M29 78 Q48 73 67 78 L64 91 L32 91 Z','#9F674D')
        ellipse(48,79,10,8,ink); ellipse(48,78,8,6,fur)
        ellipse(45,77,1.5,2,ink); ellipse(51,77,1.5,2,ink); ellipse(48,80,1,1,ink)
        path('M32 83 Q48 89 64 83 L62 91 L34 91 Z','#EAB88E')
    # Adereços sem fontes, filtros ou imagens externas.
    if accessory == 'classico':
        path('M29 78 Q48 84 67 78 L65 87 Q48 92 31 87 Z','#05B8E5')
    if accessory in ('laco','gravata'):
        y=26 if accessory=='laco' else 78
        path(f'M38 {y} Q29 {y-8} 28 {y-5} L28 {y+5} Q30 {y+8} 38 {y+2} Q46 {y+8} 48 {y+5} L48 {y-5} Q45 {y-8} 38 {y} Z','#EE728A' if accessory=='laco' else '#44BBD1')
        ellipse(38,y,3,3,'#FFD6A5')
    if accessory == 'flor':
        for x,y in [(70,20),(76,20),(73,16),(73,24)]: ellipse(x,y,4,4,'#FFF0D6')
        ellipse(73,20,3,3,'#EBAF46')
    if accessory == 'coroa':
        path('M32 27 L29 13 L38 20 L48 11 L58 20 L67 13 L64 27 Z','#F9CF5E'); path('M32 25 L64 25 L64 28 L32 28 Z','#BE803D')
    if accessory in ('fone',):
        path('M17 43 Q15 15 48 13 Q81 15 79 43 L75 43 Q76 20 48 19 Q20 20 21 43 Z','#E5E8F3')
        ellipse(18,45,5,8,'#47B5D3'); ellipse(78,45,5,8,'#47B5D3')
        path('M78 51 Q78 62 70 64 L66 64 L66 61 Q75 61 75 51 Z','#E5E8F3')
    if accessory in ('oculos','oculos_escuros'):
        for x in (34,62):
            path(f'M{x-14} 48a14 14 0 1 0 28 0a14 14 0 1 0 -28 0z M{x-11} 48a11 11 0 1 1 22 0a11 11 0 1 1 -22 0z',ink)
            ellipse(x,48,11,11,'#38465C' if accessory=='oculos_escuros' else '#D6F3EF',.88 if accessory=='oculos_escuros' else .18)
        path('M46 46 Q48 44 50 46 L50 49 Q48 47 46 49 Z',ink)
    if accessory == 'cachecol':
        path('M27 76 Q48 82 69 76 L70 83 Q48 90 26 83 Z M55 83 L64 82 L65 94 L57 94 Z','#E46C6C')
    if accessory in ('gorro','bone'):
        path('M23 31 Q25 11 48 11 Q70 11 73 31 Z','#599DCC')
        path('M22 28 Q48 25 74 28 L74 33 Q48 30 22 33 Z','#C3E8E7')
        if accessory=='gorro': ellipse(48,11,5,5,'#F4E6D7')
        else: path('M52 29 Q72 27 81 34 Q73 37 57 34 Z','#376F9B')
    if accessory == 'mago':
        path('M23 30 Q33 26 36 24 L48 3 L58 24 Q67 27 73 30 Q48 35 23 30 Z','#6655A6')
        path('M47 12 L49 16 L53 17 L50 19 L50 23 L47 21 L44 23 L45 19 L42 17 L46 16 Z','#F9D575')
    if accessory == 'halo':
        path('M31 14 Q48 5 65 14 Q68 19 63 20 Q48 14 33 20 Q28 19 31 14 Z','#FFE58B')
    if accessory in ('estrelas','coracao','sono'):
        if accessory=='coracao': path('M13 65 Q8 60 11 56 Q14 53 17 57 Q20 53 23 56 Q26 60 17 67 Z','#FFB6C3')
        else:
            for x,y in [(12,59),(84,65)]: path(f'M{x} {y-5} L{x+1.5} {y-1.5} L{x+5} {y} L{x+1.5} {y+1.5} L{x} {y+5} L{x-1.5} {y+1.5} L{x-5} {y} L{x-1.5} {y-1.5} Z','#FFEA9D')
    svg=[f'<svg xmlns="http://www.w3.org/2000/svg" width="96" height="96" viewBox="0 0 96 96"><defs><clipPath id="c"><circle cx="48" cy="48" r="48"/></clipPath><linearGradient id="g" x2="0" y2="1"><stop stop-color="{light}"/><stop offset="1" stop-color="{dark}"/></linearGradient></defs>',f'<path fill="url(#g)" d="{oval(48,48,48,48)}"/><g clip-path="url(#c)">']
    vector=['<vector xmlns:android="http://schemas.android.com/apk/res/android" xmlns:aapt="http://schemas.android.com/aapt" android:width="96dp" android:height="96dp" android:viewportWidth="96" android:viewportHeight="96">',f'<path android:pathData="{oval(48,48,48,48)}"><aapt:attr name="android:fillColor"><gradient android:startX="0" android:startY="0" android:endX="0" android:endY="96" android:startColor="{light}" android:endColor="{dark}" android:type="linear"/></aapt:attr></path>',f'<group><clip-path android:pathData="{oval(48,48,48,48)}"/>']
    for d,color,opacity in shapes:
        svg.append(f'<path fill="{color}"{f" fill-opacity={chr(34)}{opacity}{chr(34)}" if opacity is not None else ""} d="{escape(d)}"/>')
        vector.append(f'<path android:fillColor="{color}"{f" android:fillAlpha={chr(34)}{opacity}{chr(34)}" if opacity is not None else ""} android:pathData="{escape(d)}"/>')
    (web / f'{index:02}.svg').write_text(''.join(svg)+'</g></svg>\n',encoding='utf-8')
    (android / f'avatar_{index:02}.xml').write_text(''.join(vector)+'</group></vector>\n',encoding='utf-8')
