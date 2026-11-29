"""Génère assets/icon.ico (tête de mort rouge) à partir de la même forme que
l'icône dessinée par l'app (src/system.rs), en haute résolution.

Usage : python assets/make_icon.py
"""
from pathlib import Path

from PIL import Image

N = 1024  # résolution de travail, réduite ensuite pour chaque taille
RED = (239, 83, 80, 255)
DARK = (24, 24, 32, 255)

img = Image.new("RGBA", (N, N), (0, 0, 0, 0))
px = img.load()
for y in range(N):
    fy = (y + 0.5) / N * 32 - 16
    for x in range(N):
        fx = (x + 0.5) / N * 32 - 16
        if (fx * fx + fy * fy) ** 0.5 > 15.5:
            continue
        skull = (fx * fx + ((fy + 3) * 1.15) ** 2) ** 0.5 < 10.5 or (abs(fx) < 6 and 3 < fy < 11)
        eye = ((abs(fx) - 4) ** 2 + (fy + 2) ** 2) ** 0.5 < 2.8
        px[x, y] = RED if skull and not eye else DARK

out = Path(__file__).with_name("icon.ico")
sizes = [16, 24, 32, 48, 64, 128, 256]
img.resize((256, 256), Image.LANCZOS).save(out, sizes=[(s, s) for s in sizes])
img.resize((256, 256), Image.LANCZOS).save(out.with_name("icon.png"))
print(out)
