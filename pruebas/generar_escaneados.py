"""Convierte los PDF digitales en escaneados simulados, sin capa de texto.

Uso: python3 pruebas/generar_escaneados.py   (necesita pypdfium2, Pillow y numpy)
Variantes: «escaneado» (300 ppp, giro leve) y «malo» (150 ppp, giro, ruido y JPEG).
"""
import io
from pathlib import Path
import numpy as np
import pypdfium2 as pdfium
from PIL import Image, ImageFilter

BASE = Path(__file__).parent / "pdf"
VARIANTES = {"escaneado": (300, 0.4, 5, 0.6, 80), "malo": (150, -1.3, 14, 0.7, 45)}

for origen in sorted(BASE.glob("*.pdf")):
    # Los campos de un rellenable solo existen en el PDF digital.
    if "_" in origen.stem or origen.stem == "rellenable":
        continue
    for nombre, (ppp, giro, ruido, desenfoque, calidad) in VARIANTES.items():
        azar = np.random.default_rng(7)
        paginas = []
        for pagina in pdfium.PdfDocument(origen):
            im = pagina.render(scale=ppp / 72).to_pil().convert("L")
            im = im.rotate(giro, resample=Image.BICUBIC, fillcolor=255)
            im = im.filter(ImageFilter.GaussianBlur(desenfoque))
            a = np.asarray(im, dtype=np.float32) * 0.86 + 28
            a += azar.normal(0, ruido, a.shape)
            im = Image.fromarray(a.clip(0, 255).astype(np.uint8))
            jpg = io.BytesIO()
            im.save(jpg, "JPEG", quality=calidad)
            paginas.append(Image.open(jpg))
        paginas[0].save(BASE / f"{origen.stem}_{nombre}.pdf", save_all=True,
                        append_images=paginas[1:], resolution=ppp, quality=calidad)
