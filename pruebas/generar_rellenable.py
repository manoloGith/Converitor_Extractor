"""Genera los PDF con campos rellenables: uno en blanco y otro relleno.

Uso: python3 pruebas/generar_rellenable.py   (necesita reportlab)
"""
from pathlib import Path
from reportlab.lib.pagesizes import A4
from reportlab.pdfgen import canvas

BASE = Path(__file__).parent / "pdf"
DATOS = {"nombre": "Óscar Yáñez Gutiérrez", "nif": "12345678Z", "fecha_alta": "02/09/2026", "cuota": "745,00",
         "notas": "Avisar por la tarde.\nPortal sin timbre."}


def crear(ruta, datos, marcadas, opcion):
    c = canvas.Canvas(str(ruta), pagesize=A4, invariant=1)
    f = c.acroForm
    c.setTitle("Ficha de socio")
    c.setFont("Helvetica-Bold", 16)
    c.drawString(60, 770, "Ficha de socio")
    c.setFont("Helvetica", 10)
    c.drawString(60, 745, "Referencia interna del club: S-2041")
    filas = [("Nombre y apellidos:", "nombre", 300, 18), ("NIF:", "nif", 120, 18), ("Fecha de alta:", "fecha_alta", 120, 18),
             ("Cuota mensual:", "cuota", 120, 18), ("Observaciones:", "notas", 300, 50)]
    y = 700
    for etiqueta, nombre, ancho, alto in filas:
        y -= alto - 18
        c.drawString(60, y + alto - 13, etiqueta)
        f.textfield(name=nombre, x=170, y=y, width=ancho, height=alto, value=datos.get(nombre, ""), fontSize=10,
                    borderWidth=1, fieldFlags="multiline" if nombre == "notas" else "")
        y -= 34
    for nombre, etiqueta, x in [("boletin", "Quiero recibir el boletín", 60), ("fotos", "Autorizo el uso de fotografías", 260)]:
        f.checkbox(name=nombre, x=x, y=y, size=12, checked=nombre in marcadas)
        c.drawString(x + 18, y + 2, etiqueta)
    y -= 34
    c.drawString(60, y + 2, "Forma de pago:")
    for valor, x in [("Domiciliado", 170), ("Efectivo", 270), ("Tarjeta", 360)]:
        f.radio(name="pago", value=valor, x=x, y=y, size=12, selected=valor == opcion)
        c.drawString(x + 18, y + 2, valor)
    c.save()


crear(BASE / "rellenable.pdf", {}, set(), None)
crear(BASE / "rellenable_relleno.pdf", DATOS, {"boletin"}, "Efectivo")
