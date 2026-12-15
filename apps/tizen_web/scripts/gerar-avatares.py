"""Gera as mesmas ilustrações vetoriais para web e Android."""
from pathlib import Path

root = Path(__file__).resolve().parents[2]
web = root / "tizen_web/public/avatars"
android = root / "android_tv/app/src/main/res/drawable"
web.mkdir(parents=True, exist_ok=True)
android.mkdir(parents=True, exist_ok=True)

colors = [("#13345B", "#58C8E8"), ("#542A61", "#F0A7D9"),
          ("#604220", "#F6C75F"), ("#174D43", "#7FDEAC")]
heads = [
    "M20 31 L16 15 L29 22 Q48 13 67 22 L80 15 L76 31 Q82 39 80 53 Q78 76 48 79 Q18 76 16 53 Q14 39 20 31 Z",
    "M22 27 Q22 19 30 19 L66 19 Q74 19 74 27 L74 67 Q74 77 64 77 L32 77 Q22 77 22 67 Z",
    "M48 15 C69 15 80 30 80 49 C80 68 67 79 48 79 C29 79 16 68 16 49 C16 30 27 15 48 15 Z",
    "M48 12 L77 31 L72 68 L48 82 L24 68 L19 31 Z",
    "M23 33 Q15 16 28 14 Q37 13 37 24 Q48 19 59 24 Q59 13 68 14 Q81 16 73 33 Q82 43 77 61 Q71 78 48 79 Q25 78 19 61 Q14 43 23 33 Z",
    "M48 14 Q60 14 66 24 Q80 23 81 40 Q82 52 74 57 Q75 76 58 78 L38 78 Q21 76 22 57 Q14 52 15 40 Q16 23 30 24 Q36 14 48 14 Z",
]
details = [
    "M30 44 A4 4 0 1 0 38 44 A4 4 0 1 0 30 44 M58 44 A4 4 0 1 0 66 44 A4 4 0 1 0 58 44 M42 59 Q48 65 54 59 L57 62 Q48 71 39 62 Z",
    "M29 40 L39 40 L39 48 L29 48 Z M57 40 L67 40 L67 48 L57 48 Z M34 61 L62 61 L62 65 L34 65 Z M46 11 L50 11 L50 20 L46 20 Z",
    "M30 44 A4 4 0 1 0 38 44 A4 4 0 1 0 30 44 M58 44 A4 4 0 1 0 66 44 A4 4 0 1 0 58 44 M38 59 Q48 69 58 59 L58 63 Q48 73 38 63 Z",
    "M28 42 L39 38 L39 45 L28 49 Z M57 38 L68 42 L68 49 L57 45 Z M41 59 L55 59 L48 67 Z",
    "M29 44 A4 4 0 1 0 37 44 A4 4 0 1 0 29 44 M59 44 A4 4 0 1 0 67 44 A4 4 0 1 0 59 44 M43 56 L53 56 L48 62 Z",
    "M30 44 A4 4 0 1 0 38 44 A4 4 0 1 0 30 44 M58 44 A4 4 0 1 0 66 44 A4 4 0 1 0 58 44 M40 58 Q48 66 56 58 L56 62 Q48 70 40 62 Z",
]
for i in range(24):
    bg, fg = colors[i // 6]
    shape, face = heads[i % 6], details[i % 6]
    svg = f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 96 96"><path fill="{bg}" d="M0 0h96v96H0z"/><path fill="{fg}" d="{shape}"/><path fill="{bg}" d="{face}"/></svg>'
    vector = f'<vector xmlns:android="http://schemas.android.com/apk/res/android" android:width="96dp" android:height="96dp" android:viewportWidth="96" android:viewportHeight="96"><path android:fillColor="{bg}" android:pathData="M0 0h96v96H0z"/><path android:fillColor="{fg}" android:pathData="{shape}"/><path android:fillColor="{bg}" android:pathData="{face}"/></vector>'
    (web / f"{i:02}.svg").write_text(svg, encoding="utf-8")
    (android / f"avatar_{i:02}.xml").write_text(vector, encoding="utf-8")
