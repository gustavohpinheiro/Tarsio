"""Desenha a galeria original nas versões SVG e VectorDrawable."""
from pathlib import Path
from xml.sax.saxutils import escape

root = Path(__file__).resolve().parents[2]
web = root / 'tizen_web/public/avatars'
android = root / 'android_tv/app/src/main/res/drawable'
web.mkdir(parents=True, exist_ok=True)
android.mkdir(parents=True, exist_ok=True)

# Nome, fundo claro, fundo escuro, pelagem, focinho. A ordem é persistida nos perfis.
personagens = [
 ('tarsio','#287F96','#123C60','#C8976C','#F4D2A5'),
 ('raposa','#AD6553','#5A3050','#E58C55','#FFE1B7'),
 ('gato','#7977AA','#343969','#B4A9C8','#EEE0E1'),
 ('panda','#638B83','#284C5D','#F4EDE0','#FFFFFF'),
 ('coruja','#A58055','#51465C','#BA8C67','#F5D2A4'),
 ('coelho','#A46E8D','#543E68','#E8C7C4','#FFF0DC'),
 ('pinguim','#528DAC','#273C68','#435C73','#F8EEE0'),
 ('urso','#A8765C','#51405A','#B9815E','#EBC49C'),
 ('sapo','#779D62','#315A58','#91C56E','#D8ECA8'),
 ('coala','#768FAD','#3B4C70','#A9BAC2','#E3E7DE'),
 ('guaxinim','#777E99','#363F59','#A7A9AC','#E6DED1'),
 ('cachorro','#B38C59','#634B50','#D5A36E','#FFE0B0'),
 ('leao','#B4934A','#69495A','#E0AB52','#F8D889'),
 ('polvo','#A36992','#543965','#D996B6','#F7C9D5'),
 ('preguica','#8C9573','#45565C','#B49C7D','#E9D7B7'),
 ('baleia','#568FA2','#294C6A','#6BB6CA','#D2F1EA'),
 ('dinossauro','#719E86','#345762','#83BD99','#CBE6B2'),
 ('unicornio','#9B80B2','#51486F','#F3E3E8','#FFFFFF'),
 ('lontra','#8F7866','#40565F','#987762','#EBCBA6'),
 ('capivara','#A68A65','#5A5355','#C5A177','#EED1A7'),
 ('tucano','#7A9877','#344E5C','#344B59','#F1E5CD'),
 ('robo','#638EA0','#314760','#9FC4CB','#DDF5ED'),
 ('alien','#858DAD','#3D416B','#A9D99C','#D5F4BA'),
 ('fantasma','#8B83A8','#414367','#E9E5EF','#FFFFFF'),
]

def oval(cx, cy, rx, ry):
    return f'M{cx-rx} {cy}a{rx} {ry} 0 1 0 {2*rx} 0a{rx} {ry} 0 1 0 -{2*rx} 0z'

for index, (name, light, dark, fur, muzzle) in enumerate(personagens):
    shapes = []
    def path(d, color, opacity=None):
        shapes.append((d, color, opacity))
    def ellipse(x, y, rx, ry, color, opacity=None):
        path(oval(x,y,rx,ry), color, opacity)

    # Silhuetas e orelhas são desenhadas atrás do rosto.
    if name in ('tarsio','coala','urso','panda','guaxinim','cachorro','lontra'):
        ellipse(22,33,13,15,fur); ellipse(74,33,13,15,fur)
        ellipse(22,33,7,9,'#E8A7A0'); ellipse(74,33,7,9,'#E8A7A0')
    if name in ('raposa','gato','unicornio'):
        path('M19 39 L19 13 Q20 10 25 14 L38 25 L58 25 L72 14 Q77 10 77 16 L77 39 Z',fur)
        path('M23 29 L23 18 L32 26 Z M64 26 L73 18 L73 30 Z','#EFADAC')
    if name == 'coelho':
        ellipse(31,21,9,20,fur); ellipse(65,21,9,20,fur)
        ellipse(31,20,4,14,'#E9A7AD'); ellipse(65,20,4,14,'#E9A7AD')
    if name == 'leao':
        ellipse(48,48,37,38,'#A96643')
        for x,y in [(22,26),(74,26),(17,47),(79,47),(25,70),(71,70)]: ellipse(x,y,10,11,'#A96643')
    if name == 'sapo':
        ellipse(27,28,12,12,fur); ellipse(69,28,12,12,fur)
    if name == 'alien':
        path('M32 29 Q24 13 19 13 L21 10 Q30 12 35 25 M64 29 Q72 13 77 13 L75 10 Q66 12 61 25',fur)
        ellipse(19,12,4,4,'#D9ED98'); ellipse(77,12,4,4,'#D9ED98')
    if name == 'robo':
        path('M46 26 L46 15 L50 15 L50 26 Z','#D5E9DD'); ellipse(48,13,5,5,'#FFCF72')
        ellipse(17,48,7,11,'#6C929E'); ellipse(79,48,7,11,'#6C929E')
    if name == 'fantasma':
        path('M17 57 Q15 19 48 17 Q81 19 79 57 L79 77 Q74 81 69 75 Q64 83 58 76 Q51 83 45 76 Q38 83 32 76 Q25 82 19 77 Z',fur)
    elif name == 'polvo':
        for x in (22,35,48,61,74): ellipse(x,70,9,10,fur)
        ellipse(48,47,32,30,fur)
    elif name == 'baleia':
        path('M18 61 Q8 52 17 39 Q25 24 52 27 Q77 27 80 47 Q85 66 69 73 Q40 84 18 61 Z',fur)
        path('M70 30 Q76 19 85 25 Q79 29 78 36 Z',fur)
    elif name == 'robo':
        path('M25 25 Q18 25 18 33 L18 67 Q18 76 27 76 L69 76 Q78 76 78 67 L78 33 Q78 25 69 25 Z',fur)
    else:
        ellipse(48,51,32,29,fur)

    if name in ('panda','guaxinim','preguica'):
        ellipse(33,47,12,14,'#53616A'); ellipse(63,47,12,14,'#53616A')
    if name in ('pinguim','coruja'):
        ellipse(35,48,17,21,muzzle); ellipse(61,48,17,21,muzzle)
    if name in ('raposa','gato','cachorro','urso','tarsio','koala','lontra','capivara','leao','unicornio'):
        ellipse(48,62,19,13,muzzle)
    if name == 'dinossauro':
        path('M31 27 L36 16 L43 24 L49 14 L55 24 L62 17 L67 30 Z','#438D78')
        ellipse(48,62,20,12,muzzle)
    if name == 'unicornio':
        path('M42 26 L48 7 L54 26 Z','#FFD578'); path('M29 28 Q32 15 47 24 Q56 14 68 28 Q58 22 51 32 Q43 24 35 34 Z','#8A9CDC')
    if name == 'tucano':
        ellipse(48,49,27,25,'#EDF0DB')
    # Olhos grandes, pequenas luzes e bochechas mantêm a leitura em 40 px.
    for x in (35,61):
        if name == 'tarsio':
            ellipse(x,48,12,13,'#80543D'); ellipse(x,48,10,11,'#F4B852')
            ellipse(x,48,7,9,'#273847')
        else:
            ellipse(x,48,7,9,'#273847')
        ellipse(x-2,45,2.5,3,'#FFFFFF'); ellipse(x+2,51,1,1,'#BDEBEB')
    ellipse(26,59,5,2.5,'#F18F98',.55); ellipse(70,59,5,2.5,'#F18F98',.55)
    if name in ('coruja','pinguim','tucano'):
        path('M41 58 Q48 54 55 58 L48 66 Z','#F4B957')
    elif name == 'robo':
        path('M40 62 Q48 68 56 62 L56 65 Q48 71 40 65 Z','#466570')
    else:
        ellipse(48,59,3,2,'#664C4C')
        path('M42 64 Q48 70 54 64 L54 66 Q48 72 42 66 Z','#664C4C')
    # Pequenos acessórios e marcas próprios de cada personagem.
    if name == 'tarsio':
        path('M35 27 Q48 15 61 27 Q54 24 48 30 Q42 24 35 27 Z','#805C4E')
        path('M36 76 Q48 81 60 76 L59 84 Q48 88 37 84 Z','#00C2FF')
    if name == 'gato':
        path('M57 24 Q66 13 71 21 L68 28 Q75 24 77 30 Q72 35 64 30 L58 33 Z','#F28F9E')
    if name == 'urso':
        path('M28 29 Q30 14 48 14 Q66 14 68 29 Z','#4A93AD'); path('M25 28 Q48 24 71 28 L71 32 Q48 29 25 32 Z','#75C4CC')
    if name == 'coala':
        ellipse(48,59,5,7,'#53616A')
    if name == 'sapo':
        path('M22 34 Q20 17 33 14 Q48 8 63 14 Q76 17 74 34 L70 34 Q70 20 60 18 Q48 13 36 18 Q26 20 26 34 Z','#EAB875')
        ellipse(22,36,4,7,'#F2CB87'); ellipse(74,36,4,7,'#F2CB87')
    if name == 'gato':
        path('M19 58 L29 60 L19 61 Z M67 60 L77 58 L77 61 Z','#785F68')
    if name == 'coruja':
        path('M19 31 Q25 17 36 24 L48 31 L60 24 Q71 17 77 31 Q64 27 48 37 Q32 27 19 31 Z','#86604F')
    if name == 'cachorro':
        path('M21 29 Q10 33 14 57 Q17 65 23 58 L28 34 Z M75 29 Q86 33 82 57 Q79 65 73 58 L68 34 Z','#987051')
    if name == 'pinguim':
        path('M27 72 Q48 79 69 72 L71 79 Q48 87 25 79 Z','#F18C80'); path('M56 77 L65 77 L67 88 L59 88 Z','#F18C80')
    if name == 'leao': path('M37 24 Q48 15 59 24 L55 31 Q48 26 41 31 Z','#C07A45')
    if name == 'polvo': ellipse(23,70,2,2,'#F4CAD7'); ellipse(73,70,2,2,'#F4CAD7')
    if name == 'baleia': path('M43 25 Q37 19 40 13 Q43 18 46 20 Q48 12 52 10 Q53 19 50 24 Z','#B9E9EA')
    if name == 'tucano': path('M43 57 Q61 49 69 55 Q63 70 47 68 Q53 64 43 63 Z','#F7B650')
    if name == 'fantasma': path('M59 24 Q66 17 70 22 Q70 27 65 29 Z','#F2A9B7'); ellipse(59,26,3,3,'#F8CCD0')
    if name == 'alien': ellipse(48,33,4,4,'#E0F5C6')

    svg = [f'<svg xmlns="http://www.w3.org/2000/svg" width="96" height="96" viewBox="0 0 96 96"><defs><clipPath id="c"><circle cx="48" cy="48" r="48"/></clipPath><linearGradient id="g" x2="0" y2="1"><stop stop-color="{light}"/><stop offset="1" stop-color="{dark}"/></linearGradient></defs>', f'<path fill="url(#g)" d="{oval(48,48,48,48)}"/>']
    vector = ['<vector xmlns:android="http://schemas.android.com/apk/res/android" xmlns:aapt="http://schemas.android.com/aapt" android:width="96dp" android:height="96dp" android:viewportWidth="96" android:viewportHeight="96">', f'<path android:pathData="{oval(48,48,48,48)}"><aapt:attr name="android:fillColor"><gradient android:startX="0" android:startY="0" android:endX="0" android:endY="96" android:startColor="{light}" android:endColor="{dark}" android:type="linear"/></aapt:attr></path>']
    for d, color, opacity in shapes:
        svg.append(f'<path clip-path="url(#c)" fill="{color}"{f" fill-opacity={chr(34)}{opacity}{chr(34)}" if opacity is not None else ""} d="{escape(d)}"/>')
        vector.append(f'<path android:fillColor="{color}"{f" android:fillAlpha={chr(34)}{opacity}{chr(34)}" if opacity is not None else ""} android:pathData="{escape(d)}"/>')
    (web / f'{index:02}.svg').write_text(''.join(svg) + '</svg>\n', encoding='utf-8')
    (android / f'avatar_{index:02}.xml').write_text(''.join(vector) + '</vector>\n', encoding='utf-8')
