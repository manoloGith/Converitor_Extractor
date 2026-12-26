"""Crea las imágenes y los PostScript de prueba a partir de los PDF.

Uso: python3 pruebas/generar_entradas.py   (necesita pypdfium2, Pillow y pdftops, de Poppler)
"""
import subprocess
from pathlib import Path
import pypdfium2 as pdfium
from PIL import Image

PDF = Path(__file__).parent / "pdf"
SALIDA = Path(__file__).parent / "entradas"
SALIDA.mkdir(exist_ok=True)


def paginas(nombre, ppp):
    return [p.render(scale=ppp / 72).to_pil() for p in pdfium.PdfDocument(PDF / f"{nombre}.pdf")]


# Como sale de un móvil: tumbada, con el giro apuntado aparte y sin una resolución útil.
foto = paginas("factura_malo", 170)[0].convert("RGB")
exif = Image.Exif()
exif[0x0112] = 6
foto.transpose(Image.ROTATE_90).save(SALIDA / "factura_foto.jpg", quality=70, exif=exif, dpi=(72, 72))

# Como sale de un escáner de oficina: varias páginas en blanco y negro.
hojas = [p.convert("L").point(lambda v: 255 * (v > 150)).convert("1") for p in paginas("contrato", 200)]
hojas[0].save(SALIDA / "contrato_varias_paginas.tif", save_all=True, append_images=hojas[1:], compression="group4", dpi=(200, 200))

paginas("articulo", 150)[0].convert("L").save(SALIDA / "articulo_captura.png", optimize=True)

for orden, nombre in ((["pdftops"], "contrato.ps"), (["pdftops", "-eps", "-f", "1", "-l", "1"], "factura.eps")):
    subprocess.run([*orden, str(PDF / Path(nombre).with_suffix(".pdf").name), str(SALIDA / nombre)], check=True)
