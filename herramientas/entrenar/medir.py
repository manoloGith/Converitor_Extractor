#!/usr/bin/env python3
"""Mide cómo queda en Word cada página de unos PDF con todas las formas de montarla.

Uso: medir.py LISTA SALIDA [--procesos 4]

Cada línea de LISTA es «documento.json original.pdf». Por documento se escriben
todas las formas (`converitor variantes`), se convierten a PDF con LibreOffice y
se compara dónde queda cada palabra con dónde estaba en el original. En SALIDA
queda un CSV por documento con los rasgos y el parecido; ningún texto.
Si se interrumpe, sigue por donde iba.
"""

import argparse
import csv
import html
import json
import math
import re
import shutil
import subprocess
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

RAIZ = Path(__file__).resolve().parents[2]
CERCA = 18.0  # Puntos a partir de los que una palabra se da por descolocada.
OTRA_PAGINA = 0.3
LADO_MAXIMO = 1584.0
PALABRA = re.compile(r'xMin="([-\d.]+)" yMin="([-\d.]+)" xMax="([-\d.]+)" yMax="([-\d.]+)">(.*?)</word>')


def palabras_del_original(pagina):
    escala = min(1.0, LADO_MAXIMO / max(pagina["ancho"], pagina["alto"]))
    salida = []
    for b in pagina["bloques"]:
        if b["tipo"] in ("imagen", "sello", "formula"):
            continue
        lineas = list(b.get("lineas") or [])
        for c in (b.get("tabla") or {}).get("celdas", []):
            lineas += c.get("lineas") or []
        for p in (p for l in lineas for p in l["palabras"]):
            c = p["caja"]
            salida.append((p["texto"], (c["x"] + c["ancho"] / 2) * escala, (c["y"] + c["alto"] / 2) * escala))
    return salida


def palabras_del_pdf(ruta):
    xml = subprocess.run(["pdftotext", "-bbox", ruta, "-"], capture_output=True, text=True).stdout
    paginas = []
    for trozo in xml.split("<page ")[1:]:
        donde = {}
        for x0, y0, x1, y1, texto in PALABRA.findall(trozo):
            centro = ((float(x0) + float(x1)) / 2, (float(y0) + float(y1)) / 2)
            donde.setdefault(html.unescape(texto).strip("\u00a0"), []).append(centro)
        paginas.append(donde)
    return paginas


def parecido(original, ruta):
    """De 0 a 1: 1 si cada palabra está en su sitio y no sobran páginas."""
    paginas = palabras_del_pdf(ruta)
    if not paginas or not original:
        return None
    puntos = 0.0
    for texto, x, y in original:
        if sitios := paginas[0].get(texto):
            d = min(math.hypot(x - a, y - b) for a, b in sitios)
            puntos += 1 - min(d, CERCA) / CERCA
    return puntos / len(original) - (OTRA_PAGINA if len(paginas) > 1 else 0)


def medir(lote, salida, numero):
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        hechos = []
        for n, (analisis, pdf) in enumerate(lote):
            orden = [RAIZ / "target/release/converitor", "--runtime", RAIZ / "runtime", "variantes", analisis, pdf, tmp / str(n)]
            if subprocess.run(orden, capture_output=True).returncode == 0:
                for docx in (tmp / str(n)).glob("*.docx"):
                    docx.rename(tmp / f"{n}-{docx.name}")
                hechos.append(n)
            else:
                print("No se pudo:", pdf, flush=True)
        documentos = sorted(tmp.glob("*.docx"))
        perfil = f"-env:UserInstallation=file://{tempfile.gettempdir()}/lo-medir-{numero}"
        for i in range(0, len(documentos), 60):
            orden = ["soffice", perfil, "--headless", "--convert-to", "pdf", "--outdir", tmp, *documentos[i : i + 60]]
            try:
                subprocess.run(orden, capture_output=True, timeout=300)
            except subprocess.TimeoutExpired:
                print("LibreOffice no termina:", documentos[i], flush=True)
        for n in hechos:
            analisis, pdf = lote[n]
            paginas = {str(p["numero"]): palabras_del_original(p) for p in json.loads(Path(analisis).read_text())["paginas"]}
            filas = list(csv.DictReader((tmp / str(n) / "rasgos.csv").open()))
            for f in filas:
                f["parecido"] = parecido(paginas[f["pagina"]], tmp / f"{n}-{f['pagina']}-{f['forma']}.pdf")
            filas = [f for f in filas if f["parecido"] is not None]
            destino = salida / f"{Path(pdf).stem}.csv"
            with destino.with_suffix(".parte").open("w", newline="") as archivo:
                if filas:
                    w = csv.DictWriter(archivo, filas[0].keys())
                    w.writeheader()
                    w.writerows(filas)
            destino.with_suffix(".parte").rename(destino)
            shutil.rmtree(tmp / str(n), ignore_errors=True)


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("lista", type=Path)
    a.add_argument("salida", type=Path)
    a.add_argument("--procesos", type=int, default=4)
    a = a.parse_args()
    a.salida.mkdir(parents=True, exist_ok=True)
    lista = [l.split(maxsplit=1) for l in a.lista.read_text().splitlines() if l.strip()]
    faltan = [d for d in lista if Path(d[0]).exists() and not (a.salida / f"{Path(d[1]).stem}.csv").exists()]
    lotes = [faltan[i : i + 8] for i in range(0, len(faltan), 8)]
    libres = list(range(a.procesos))

    def tarea(lote):
        numero = libres.pop()
        try:
            medir(lote, a.salida, numero)
        finally:
            libres.append(numero)

    with ThreadPoolExecutor(a.procesos) as grupo:
        for i, _ in enumerate(grupo.map(tarea, lotes)):
            print(f"{min(8 * (i + 1), len(faltan))} de {len(faltan)}", flush=True)


if __name__ == "__main__":
    main()
