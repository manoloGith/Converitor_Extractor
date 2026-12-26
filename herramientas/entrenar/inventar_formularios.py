#!/usr/bin/env python3
"""Inventa formularios rellenos, impresos como imagen, para entrenar a ce-estructura.

Uso: inventar_formularios.py CARPETA [--paginas 600] [--semilla 1]

Cada PDF es una página con recuadros, casillas, líneas de puntos, tablas, firmas,
dibujos y párrafos, colocados al azar y estropeados como al escanear. A su lado
queda un JSON con la caja de cada palabra y el bloque al que pertenece. Todos los
datos son inventados. Necesita `pip install pillow pypdfium2` y Node con Playwright.
"""

import argparse
import io
import json
import random
import subprocess
from html import escape
from pathlib import Path

import numpy as np
import pypdfium2
from PIL import Image, ImageFilter

FRASES = """Los datos personales facilitados mediante este formulario serán tratados por la unidad gestora con la única finalidad de resolver la solicitud.
La persona interesada declara, bajo su responsabilidad, que son ciertos los datos consignados en la presente solicitud.
El plazo máximo para resolver y notificar será de tres meses, contados desde la fecha de entrada en el registro.
Transcurrido dicho plazo sin que se haya notificado resolución expresa, la solicitud podrá entenderse desestimada por silencio administrativo.
Deberá presentarse un ejemplar por cada uno de los miembros de la unidad familiar mayores de 16 años.
En caso de actuar mediante representante, se acompañará documento que acredite la representación.
Rellenar solamente si es distinto del anterior.
De conformidad con lo establecido en el artículo 28 de la Ley 39/2015, de 1 de octubre, no será necesario aportar documentos que ya se encuentren en poder de la Administración.
Marque con una X la opción que corresponda en cada caso.
Los ingresos anuales del solicitante no podrán superar 1,5 veces el salario mínimo interprofesional.
Importante: solo podrán cumplimentar este apartado quienes hayan adquirido su vivienda habitual antes de 1 de enero de 2013.
El importe de la ayuda será de 1.200,00 euros por hijo y se abonará en un único pago.
Quedo enterado de la obligación de comunicar cualquier variación que pudiera producirse en lo sucesivo.
Puede presentar la solicitud en cualquier oficina de registro, por correo certificado o a través de la sede electrónica.
Autorizo a la consulta de mis datos fiscales, a los solos efectos de comprobar los requisitos exigidos.
Con hijos solteros menores de 18 años o incapacitados judicialmente que convivan exclusivamente con usted.
Cuya situación familiar es distinta de las dos anteriores, o que no desee manifestarla.
Teléfono gratuito de información: 900 00 00 00, de lunes a viernes, de 9:00 a 17:30 horas.
La falta de cualquiera de estos documentos supondrá un requerimiento de subsanación en el plazo de diez días.
Se adjunta fotocopia del documento nacional de identidad y certificado de empadronamiento.""".splitlines()
DATOS = {
    "NOMBRE": ["Begoña", "Óscar", "Lucía", "Íñigo", "María José", "Hugo", "Ángela", "Ramón"],
    "PRIMER APELLIDO": ["Íñiguez", "Peña", "Yáñez", "García", "López", "Muñoz"],
    "SEGUNDO APELLIDO": ["Gutiérrez", "Ibáñez", "Ruiz", "Núñez", "Santos"],
    "NOMBRE Y APELLIDOS": ["Begoña Íñiguez Peña", "Óscar Yáñez Gutiérrez", "Lucía Muñoz de la Torre"],
    "NÚM. DNI/NIF/NIE": ["12345678Z", "87654321X", "X1234567L", "00000000T"],
    "SEXO": ["Mujer", "Hombre", "M", "H"],
    "NACIONALIDAD": ["Española", "Francesa", "Italiana"],
    "ESTADO CIVIL": ["Casada", "Soltero", "Viuda", "Divorciado"],
    "NÚM. TELÉFONO": ["976 000 111", "974000333", "600000222"],
    "TFNO. MÓVIL": ["600000444", "600 000 666"],
    "DOMICILIO (Calle, Número, Piso y Puerta)": ["Calle Cigüeña, 17, 2.º izquierda", "Plaza del Olmo, 4, 1.º C", "Avenida del Puerto, 28"],
    "LOCALIDAD": ["Zaragoza", "Huesca", "Teruel", "La Coruña", "Alcalá de Henares"],
    "C. POSTAL": ["50001", "22002", "44001", "28804"],
    "PROVINCIA": ["Zaragoza", "Madrid", "Ávila", "Cádiz"],
    "PAÍS": ["España", "Francia"],
    "CORREO ELECTRÓNICO": ["begona@ejemplo.es", "oscar.y@ejemplo.com"],
    "FECHA DE NACIMIENTO": ["14/03/1958", "01-02-1970", "7 de mayo de 1985"],
    "IBAN": ["ES00 0000 0000 0000 0000 0000"],
    "IMPORTE": ["1.200,00 €", "312,50", "2.400,00 €"],
    "ORGANISMO": ["Mutua Inventada", "Organismo Ficticio"],
    "REFERENCIA CATASTRAL": ["0000000AA0000A0000AA"],
    "Nº DE EXPEDIENTE": ["2026/00123", "EXP-778"],
    "PROFESIÓN": ["Maestra", "Conductor", "Administrativo"],
    "MATRÍCULA": ["0000 BBB", "1234 CDF"],
}
TITULOS = ["DATOS DEL SOLICITANTE", "DATOS DEL REPRESENTANTE", "DOMICILIO A EFECTOS DE NOTIFICACIONES", "DECLARACIONES DEL INTERESADO",
    "DATOS A EFECTOS FISCALES", "PROCEDIMIENTO DE PAGO", "DOCUMENTACIÓN QUE SE ADJUNTA", "DATOS DEL VEHÍCULO", "UNIDAD FAMILIAR", "Situación familiar", "Pago en el exterior"]
OPCIONES = ["Sí", "No", "Soltero/a", "Casado/a", "Sector público", "Sector privado", "Pensión de jubilación", "Alta", "Baja", "Modificación",
    "Igual o superior al 33 % e inferior al 65 %", "Transferencia", "Cheque nominativo"]
LETRAS = ["Liberation Sans", "Liberation Serif", "Carlito", "Caladea", "DejaVu Sans", "FreeSans", "Inter", "Bitstream Charter"]
RELLENO = ["Liberation Mono", "Courier 10 Pitch", "FreeMono", "Liberation Sans", "Liberation Serif", "DejaVu Sans Mono", "Carlito"]
ANCHO, ALTO = 794, 1123


class Pagina:
    """HTML de una página; cada texto lleva el número de su bloque."""

    def __init__(self, r):
        self.r, self.n, self.html = r, 0, []
        self.letra, self.relleno = r.choice(LETRAS), r.choice(RELLENO)
        self.cuerpo = r.uniform(9.5, 13.5)
        self.lleno = r.choice([0, 0.6, 0.85, 1])
        self.mayusculas = r.random() < 0.6
        self.etiqueta = self.cuerpo * r.uniform(0.68, 1)
        self.negrita = r.random() < 0.7
        self.borde = f"{r.choice([1, 1, 1.5])}px solid {r.choice(['#000', '#000', '#444', '#777'])}"

    def bloque(self, dentro, estilo="", tipo="", etiqueta="div"):
        self.n += 1
        return f'<{etiqueta} data-b="{tipo}{self.n}" style="{estilo}">{dentro}</{etiqueta}>'

    def frases(self, n):
        return " ".join(self.r.sample(FRASES, n))

    def dato(self, etiqueta=None):
        etiqueta = etiqueta or self.r.choice(list(DATOS))
        valor = self.r.choice(DATOS[etiqueta]) if self.r.random() < self.lleno else ""
        texto = etiqueta if self.mayusculas else etiqueta.capitalize()
        return escape(texto) + self.r.choice([":", ":", ""]), escape(valor)

    def valor(self, texto, sube=0.0):
        r = self.r
        fuerte = "bold" if self.negrita else "normal"
        return (f'<span style="font:{fuerte} {self.cuerpo * r.uniform(1, 1.25):.1f}px \'{self.relleno}\';'
                f'position:relative;top:{sube:.1f}px;left:{r.uniform(0, 8):.1f}px">{texto}</span>')

    def titulo(self):
        r = self.r
        numero = f'<span style="font-size:{r.uniform(1, 1.7):.2f}em">{r.randint(1, 9)}</span>&nbsp; ' if r.random() < 0.5 else ""
        return self.bloque(numero + r.choice(TITULOS) + r.choice([":", "", ""]), f"font-weight:bold;font-size:{self.cuerpo * r.uniform(1, 1.3):.1f}px;margin:6px 0")

    def parrafo(self, n=None):
        r = self.r
        return self.bloque(self.frases(n or r.randint(1, 4)), f"text-align:{r.choice(['justify', 'left'])};margin:{r.randint(3, 10)}px 0;line-height:{r.uniform(1.05, 1.4):.2f}")

    def recuadros(self):
        """Filas de recuadros con la etiqueta arriba y el dato debajo."""
        r, filas = self.r, []
        hueco, alto = r.choice([0, 4, 10, 14]), r.uniform(2.1, 3.2) * self.cuerpo
        for _ in range(r.randint(1, 5)):
            celdas = []
            for _ in range(r.randint(1, 5)):
                e, v = self.dato()
                sube = r.uniform(-0.25, 0.15) * self.cuerpo
                texto = f'<div style="font-size:{self.etiqueta:.1f}px;line-height:1.1;white-space:nowrap">{e}</div>' + (f'<div style="line-height:1.05;white-space:nowrap">{self.valor(v, sube)}</div>' if v else "")
                celdas.append(f'<div style="flex:{r.randint(1, 4)} 1 auto;border:{self.borde};margin-left:{hueco if celdas else (0 if hueco else 0)}px;padding:1px {r.randint(2, 6)}px;min-height:{alto:.0f}px;{"margin-left:-1px;" if not hueco and celdas else ""}">{self.bloque(texto)}</div>')
            filas.append(f'<div style="display:flex;margin:{hueco // 2}px 0 {"-1px" if not hueco else f"{hueco // 2}px"}">{"".join(celdas)}</div>')
        return "<div style='margin:6px 0'>" + "".join(filas) + "</div>"

    def lineas(self):
        """Etiqueta y dato en el mismo renglón, sobre una línea de puntos o subrayada."""
        r, filas = self.r, []
        for _ in range(r.randint(1, 5)):
            trozos = []
            for _ in range(r.randint(1, 3)):
                e, v = self.dato()
                if r.random() < 0.4:
                    puntos = "." * r.randint(12, 40)
                    hueco = f'<span style="position:relative">{puntos}<span style="position:absolute;left:4px;bottom:1px;white-space:nowrap">{self.valor(v)}</span></span>'
                else:
                    raya = r.choice(["1px solid #000", "1px dotted #000", "none"])
                    hueco = f'<span style="display:inline-block;min-width:{r.randint(50, 200)}px;border-bottom:{raya};line-height:1.1;white-space:nowrap">{self.valor(v) if v else "&nbsp;"}</span>'
                trozos.append(self.bloque(f"{e} {hueco}", "white-space:nowrap"))
            filas.append(f'<div style="display:flex;gap:{r.randint(20, 60)}px;margin:{r.randint(2, 8)}px 0">{"".join(trozos)}</div>')
        return "".join(filas)

    def casilla(self):
        r, lado = self.r, self.cuerpo * self.r.uniform(0.8, 1.5)
        marca = f'<svg width="{lado:.0f}" height="{lado:.0f}" style="display:block"><path d="M2 2L{lado - 4:.0f} {lado - 4:.0f}M{lado - 4:.0f} 2L2 {lado - 4:.0f}" stroke="#000" stroke-width="1.5"/></svg>' if r.random() < 0.35 else ""
        return f'<span style="flex:none;width:{lado:.0f}px;height:{lado:.0f}px;border:1.3px solid #000;margin-right:{r.randint(2, 10)}px">{marca}</span>'

    def opciones(self):
        """Casillas con su texto: en fila si son cortas o una debajo de otra si son párrafos."""
        r = self.r
        if r.random() < 0.5:
            piezas = [f'<div style="display:flex;align-items:center">{self.casilla()}{self.bloque(t, "white-space:nowrap")}</div>' for t in r.sample(OPCIONES, r.randint(2, 4))]
            return f'<div style="display:flex;gap:{r.randint(18, 60)}px;margin:6px 0;flex-wrap:wrap">{"".join(piezas)}</div>'
        letra = self.cuerpo * r.uniform(0.75, 1)
        margen, salida = r.randint(0, 160), []
        for i in range(r.randint(2, 4)):
            texto = r.choice(FRASES)
            if r.random() < 0.3:
                e, v = self.dato()
                texto += f' {e} <span style="position:relative">{"." * 40}<span style="position:absolute;left:4px;bottom:1px;white-space:nowrap">{self.valor(v)}</span></span>'
            numero = f'<b style="border:1.5px solid #000;padding:0 2px">{i + 1}</b>' if margen > 80 else ""
            salida.append(f'<div style="display:flex;margin:{r.randint(1, 7)}px 0 0 {margen}px;font-size:{letra:.1f}px;line-height:1.15">{numero}{self.casilla()}{self.bloque(texto)}</div>')
        return "".join(salida)

    def tabla(self):
        r = self.r
        nombres = r.sample(list(DATOS), r.randint(3, 5))
        con = r.random() < 0.7
        estilo = f"border:{self.borde if con else 'none'};padding:2px 6px;text-align:{r.choice(['left', 'center'])}"
        filas = ["<tr>" + "".join(f'<td style="{estilo}">{self.bloque(escape(n.capitalize()), "font-weight:bold")}</td>' for n in nombres) + "</tr>"]
        for _ in range(r.randint(2, 5)):
            filas.append("<tr>" + "".join(f'<td style="{estilo}">{self.bloque(escape(r.choice(DATOS[n])) if r.random() < 0.8 else "&nbsp;")}</td>' for n in nombres) + "</tr>")
        return f'<table style="border-collapse:collapse;margin:8px 0;width:{r.randint(60, 100)}%">{"".join(filas)}</table>'

    def garabato(self, ancho, alto):
        r = self.r
        x, y, camino = 10, alto / 2, []
        for _ in range(r.randint(4, 9)):
            camino.append(f"q{r.randint(5, 25)} {r.randint(-40, 40)} {r.randint(8, 30)} {r.randint(-12, 12)}")
        return f'<svg width="{ancho}" height="{alto}"><path d="M{x} {y:.0f}{"".join(camino)}" fill="none" stroke="{r.choice(["#000", "#123a8a"])}" stroke-width="1.8"/></svg>'

    def firma(self):
        r = self.r
        fecha = f"En {r.choice(DATOS['LOCALIDAD'])}, a {r.randint(1, 28)} de {r.choice(['enero', 'abril', 'octubre'])} de 2026"
        rubrica = self.garabato(150, 60) if r.random() < 0.6 else '<div style="height:50px"></div>'
        marco = f"border:{self.borde};" if r.random() < 0.5 else ""
        return (f'<div style="{marco}text-align:center;margin:10px {r.randint(0, 200)}px;padding:6px">{self.bloque(fecha)}{rubrica}'
                f'{self.bloque(r.choice(["(Firma del interesado)", "Fdo.: " + r.choice(DATOS["NOMBRE Y APELLIDOS"]), "El/la solicitante"]))}</div>')

    def dibujo(self):
        """Una gráfica, un plano o un organigrama: su texto es parte de la imagen."""
        r, ancho, alto = self.r, self.r.randint(180, 420), self.r.randint(110, 220)
        clase, piezas = r.choice(["barras", "plano", "organigrama", "foto"]), []
        rotulo = lambda x, y, t, m=9: f'<text x="{x:.0f}" y="{y:.0f}" font-size="{m}" font-family="{self.letra}">{escape(t)}</text>'
        color = lambda: f"rgb({r.randint(40, 230)},{r.randint(40, 230)},{r.randint(40, 230)})"
        if clase == "barras":
            n = r.randint(4, 8)
            for i in range(n):
                h, x = r.uniform(0.1, 0.75) * alto, 30 + i * (ancho - 40) / n
                piezas.append(f'<rect x="{x:.0f}" y="{alto - 20 - h:.0f}" width="{(ancho - 60) / n:.0f}" height="{h:.0f}" fill="{color()}"/>' + rotulo(x, alto - 6, str(2010 + i)))
            piezas += [f'<path d="M26 5V{alto - 20}H{ancho}" stroke="#000" fill="none"/>'] + [rotulo(2, 14 + k * (alto - 40) / 4, str(100 - 25 * k)) for k in range(5)]
        elif clase == "organigrama":
            for i in range(r.randint(3, 6)):
                x, y = (i % 3) * ancho / 3 + 4, (i // 3) * alto / 2 + 10
                piezas.append(f'<rect x="{x:.0f}" y="{y:.0f}" width="{ancho / 3 - 14:.0f}" height="34" rx="6" fill="{color()}" stroke="#000"/>' + rotulo(x + 5, y + 20, r.choice(["Dirección", "Registro", "Gestión", "Archivo", "Pagos"])))
            piezas.append(f'<path d="M20 44V{alto / 2 + 10:.0f}M{ancho / 2:.0f} 44V{alto / 2 + 10:.0f}" stroke="#000"/>')
        else:
            for _ in range(r.randint(10, 40)):
                if clase == "plano":
                    piezas.append(f'<path d="M{r.randint(0, ancho)} {r.randint(0, alto)}L{r.randint(0, ancho)} {r.randint(0, alto)}" stroke="{color()}" stroke-width="{r.choice([1, 2, 5])}"/>')
                else:
                    piezas.append(f'<ellipse cx="{r.randint(0, ancho)}" cy="{r.randint(0, alto)}" rx="{r.randint(8, 80)}" ry="{r.randint(8, 60)}" fill="{color()}"/>')
            piezas += [rotulo(r.randint(5, ancho - 60), r.randint(15, alto - 5), r.choice(["Calle Mayor", "Río Ebro", "Parque", "N-232", "OFERTA", "2x1"]), r.choice([9, 11, 18])) for _ in range(r.randint(1, 6))]
        return self.bloque(f'<svg width="{ancho}" height="{alto}" style="background:{r.choice(["#fff", "#eee", "#cfe3f3"])}">{"".join(piezas)}</svg>', f"margin:8px {r.randint(0, 200)}px", "imagen")

    def columnas(self):
        return f'<div style="display:flex;gap:24px">' + "".join(f'<div style="flex:1">{self.titulo() if self.r.random() < 0.5 else ""}{self.parrafo(3)}</div>' for _ in range(2)) + "</div>"

    def hacer(self):
        r = self.r
        cabecera = f'<div style="display:flex;gap:20px;align-items:center;margin-bottom:12px">{self.bloque(self.garabato(60, 50), "", "imagen") if r.random() < 0.3 else ""}{self.bloque("GOBIERNO DE EJEMPLO<br>MINISTERIO DE ASUNTOS INVENTADOS", "font-size:11px")}</div>'
        cabecera += self.bloque("SOLICITUD DE " + r.choice(["AYUDA AL ALQUILER", "PENSIÓN DE JUBILACIÓN", "LICENCIA DE OBRAS", "BECA DE ESTUDIOS"]), f"font-weight:bold;font-size:{r.randint(14, 20)}px;text-align:center;margin:8px 0")
        partes = [cabecera]
        cosas = [(self.recuadros, 6), (self.lineas, 3), (self.opciones, 4), (self.parrafo, 5), (self.tabla, 1.5), (self.firma, 1.2), (self.dibujo, 1.2), (self.columnas, 0.8)]
        for _ in range(r.randint(3, 7)):
            dentro = [self.titulo()] + [r.choices([c for c, _ in cosas], [p for _, p in cosas])[0]() for _ in range(r.randint(1, 3))]
            marco = f"border:{self.borde};padding:6px 12px;" if r.random() < 0.6 else ""
            partes.append(f'<div class="parte" style="{marco}margin:{r.randint(6, 16)}px 0">{"".join(dentro)}</div>')
        return f'<div class="hoja" style="font:{self.cuerpo:.1f}px \'{self.letra}\';padding:{r.randint(30, 60)}px {r.randint(36, 70)}px">{"".join(partes)}</div>'


PINTAR = r"""
const { chromium } = require('playwright'), fs = require('fs');
(async () => {
  const carpeta = process.argv[2], navegador = await chromium.launch(), p = await navegador.newPage({ viewport: { width: 794, height: 1123 } });
  for (const f of fs.readdirSync(carpeta).filter(f => f.endsWith('.html'))) {
    await p.goto('file://' + carpeta + '/' + f);
    const palabras = await p.evaluate(() => {
      // Lo que no cabe entero en la página se quita.
      const hoja = document.querySelector('.hoja');
      [...document.querySelectorAll('.parte')].forEach(e => { if (e.getBoundingClientRect().bottom > 1085) e.remove(); });
      const salida = [], paseo = document.createTreeWalker(hoja, NodeFilter.SHOW_TEXT);
      while (paseo.nextNode()) {
        const n = paseo.currentNode, b = n.parentElement.closest('[data-b]');
        for (const m of n.data.matchAll(/\S+/g)) {
          const r = document.createRange(); r.setStart(n, m.index); r.setEnd(n, m.index + m[0].length);
          const c = r.getBoundingClientRect();
          if (b && c.width) salida.push([m[0], b.dataset.b, ...[c.x, c.y, c.width, c.height].map(v => +(v * 0.75).toFixed(1))]);
        }
      }
      return salida;
    });
    const base = carpeta + '/' + f.replace('.html', '');
    fs.writeFileSync(base + '.verdad', JSON.stringify(palabras));
    await p.pdf({ path: base + '.limpio', width: '794px', height: '1123px', printBackground: true, pageRanges: '1' });
  }
  await navegador.close();
})();
"""


def estropear(ruta, r):
    """Convierte la página en imagen con los defectos de un escáner."""
    ppp = r.choice([110, 150, 150, 200, 200, 200, 300])
    pdf = pypdfium2.PdfDocument(ruta)
    imagen = pdf[0].render(scale=ppp / 72).to_pil().convert("RGB")
    if r.random() < 0.5:
        imagen = imagen.rotate(r.uniform(-1, 1), Image.BICUBIC, fillcolor="white")
    if r.random() < 0.5:
        imagen = imagen.filter(ImageFilter.GaussianBlur(r.uniform(0.2, 0.8) * ppp / 200))
    if r.random() < 0.5:
        ruido = np.random.default_rng(r.randrange(2**32)).normal(r.uniform(-12, 0), r.uniform(1, 9), (imagen.height, imagen.width, 1))
        imagen = Image.fromarray(np.clip(np.asarray(imagen, dtype=np.int16) + ruido.astype(np.int16), 0, 255).astype(np.uint8))
    clase = r.random()
    if clase < 0.15:
        imagen = imagen.convert("L").point(lambda v: 255 if v > 150 else 0).convert("1")
    elif clase < 0.4:
        imagen = imagen.convert("L")
    salida = io.BytesIO()
    if imagen.mode == "1":
        imagen.save(salida, "PDF", resolution=ppp)
    else:
        imagen.save(salida, "PDF", resolution=ppp, quality=r.randint(45, 92))
    ruta.with_suffix(".pdf").write_bytes(salida.getvalue())
    ruta.unlink()


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("carpeta", type=Path)
    a.add_argument("--paginas", type=int, default=600)
    a.add_argument("--semilla", type=int, default=1)
    a = a.parse_args()
    a.carpeta.mkdir(parents=True, exist_ok=True)
    cabeza = "<!doctype html><meta charset=utf-8><style>*{box-sizing:border-box}body{margin:0}.hoja{width:794px;height:1122px;overflow:hidden}@page{margin:0}</style>"
    for i in range(a.paginas):
        (a.carpeta / f"{i:04}.html").write_text(cabeza + Pagina(random.Random(a.semilla * 100_000 + i)).hacer())
    guion = a.carpeta / "pintar.js"
    guion.write_text(PINTAR)
    subprocess.run(["node", guion, a.carpeta.resolve()], check=True)
    guion.unlink()
    for ruta in sorted(a.carpeta.glob("*.limpio")):
        estropear(ruta, random.Random(int(ruta.stem) + a.semilla))
        ruta.with_suffix(".html").unlink()


if __name__ == "__main__":
    main()
