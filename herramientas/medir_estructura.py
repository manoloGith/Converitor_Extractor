#!/usr/bin/env python3
"""Mide el acierto de la estructura con las páginas revisadas a mano.

Uso: medir_estructura.py CARPETA_DE_ANALISIS [--detalle] [--lista] [--titulos]

`CARPETA_DE_ANALISIS` es la salida del ejemplo `estructura` de ce-nucleo. Con
`--lista` escribe las páginas que hay que analizar, en el formato de ese ejemplo.
Con `--titulos` usa las páginas de `corpus/titulos.json`, que solo sirven para eso.

- Títulos: uno está acertado si el 70 % de sus palabras salen como título, y uno
  sobra si menos de la mitad de sus palabras son de un título de verdad.
- Tablas: acertada si coincide al menos la mitad de la superficie conjunta.
- Celdas: correcta si lleva justo las palabras que tiene que llevar.
- Columnas: páginas con el número correcto de columnas de texto.
"""

import argparse
import json
from pathlib import Path

CORPUS = Path(__file__).parent.parent / "corpus"


def caja(c):
    return c["x"], c["y"], c["x"] + c["ancho"], c["y"] + c["alto"]


def dentro(p, c):
    return c[0] <= p[0] < c[2] and c[1] <= p[1] < c[3]


def palabras(lineas):
    for l in lineas:
        for p in l["palabras"]:
            x0, y0, x1, y1 = caja(p["caja"])
            yield (x0 + x1) / 2, (y0 + y1) / 2


def comun(a, b):
    i = max(0, min(a[2], b[2]) - max(a[0], b[0])) * max(0, min(a[3], b[3]) - max(a[1], b[1]))
    area = lambda c: (c[2] - c[0]) * (c[3] - c[1])
    return i, area(a), area(b)


def medir_tabla(real, bloque):
    """Celdas acertadas, celdas de verdad y celdas que salen, sin contar las vacías."""
    xs, ys = real["xs"], real["ys"]
    celdas = [(xs[c], ys[f], xs[c + an], ys[f + al]) for f, c, al, an in real["celdas"]]
    marco = (xs[0], ys[0], xs[-1], ys[-1])
    salen, son = [], {}
    if bloque:
        for c in bloque["tabla"]["celdas"]:
            suyas = [p for p in palabras(c.get("lineas", [])) if dentro(p, marco)]
            if suyas:
                salen.append(frozenset(suyas))
            for p in suyas:
                donde = next((i for i, r in enumerate(celdas) if dentro(p, r)), None)
                son.setdefault(donde, set()).add(p)
    son = {frozenset(v) for v in son.values()}
    return len(son & set(salen)), son, len(salen)


def medir(real, pagina):
    m = dict.fromkeys(NOMBRES, 0)
    bloques = pagina["bloques"]
    texto = [(p, b) for b in bloques for p in palabras(b.get("lineas", []))]
    texto += [(p, b) for b in bloques if b.get("tabla") for c in b["tabla"]["celdas"] for p in palabras(c.get("lineas", []))]
    fallos = []
    for t in real["titulos"]:
        suyas = [b["tipo"] == "titulo" for p, b in texto if dentro(p, t)]
        if not suyas:
            continue
        bien = sum(suyas) >= 0.7 * len(suyas)
        m["titulos"] += 1
        m["titulos_bien"] += bien
        if not bien:
            fallos.append(f"falta título {t}")
    for i, b in enumerate(bloques, 1):
        if b["tipo"] != "titulo":
            continue
        suyas = list(palabras(b.get("lineas", [])))
        n = lambda cajas: sum(any(dentro(p, c) for c in cajas) for p in suyas)
        if not suyas or n(real["dudosos"]) >= 0.5 * len(suyas):
            continue
        m["titulos_salen"] += 1
        if n(real["titulos"]) < 0.5 * len(suyas):
            m["titulos_sobran"] += 1
            fallos.append(f"sobra título {i}")

    tablas = [b for b in bloques if b.get("tabla")]
    usadas = set()
    for t in real["tablas"]:
        marco = (t["xs"][0], t["ys"][0], t["xs"][-1], t["ys"][-1])
        parecido = lambda b: (lambda i, a, c: i / (a + c - i))(*comun(marco, caja(b["caja"])))
        mejor = max(tablas, key=parecido, default=None)
        hallada = mejor is not None and parecido(mejor) >= 0.5
        if hallada:
            usadas.add(id(mejor))
        else:
            mejor = None
        # Las celdas de una tabla que no sale cuentan como falladas.
        bien, son, salen = medir_tabla(t, mejor)
        if mejor is None:
            celdas = [(t["xs"][c], t["ys"][f], t["xs"][c + an], t["ys"][f + al]) for f, c, al, an in t["celdas"]]
            son = {next((i for i, r in enumerate(celdas) if dentro(p, r)), None) for p, _ in texto if dentro(p, marco)}
        rejilla = hallada and mejor["tabla"]["filas"] == len(t["ys"]) - 1 and mejor["tabla"]["columnas"] == len(t["xs"]) - 1
        m["tablas"] += 1
        m["tablas_bien"] += hallada
        m["rejilla"] += rejilla
        m["perfectas"] += rejilla and bien == len(son) == salen
        m["celdas"] += len(son)
        m["celdas_salen"] += salen
        m["celdas_bien"] += bien
        if bien < len(son) or not rejilla:
            medidas = f"{mejor['tabla']['filas']}x{mejor['tabla']['columnas']}" if mejor else "no sale"
            fallos.append(f"tabla {[round(v) for v in marco]} {len(t['ys']) - 1}x{len(t['xs']) - 1}, {medidas}: {bien}/{len(son)} celdas")
    for i, b in enumerate(bloques, 1):
        if not b.get("tabla") or id(b) in usadas:
            continue
        sobre = lambda c: (lambda i, a, _: i / max(a, 1))(*comun(caja(b["caja"]), c))
        if not any(sobre(c) > 0.5 for c in real["tablas_dudosas"]):
            m["tablas_sobran"] += 1
            fallos.append(f"sobra tabla {i}")
    if real["columnas"]:
        m["paginas"] += 1
        m["columnas_bien"] += pagina["columnas"] == real["columnas"]
        if pagina["columnas"] != real["columnas"]:
            fallos.append(f"{pagina['columnas']} columnas y son {real['columnas']}")
    return m, fallos


NOMBRES = (
    "titulos titulos_bien titulos_salen titulos_sobran tablas tablas_bien tablas_sobran rejilla perfectas "
    "celdas celdas_salen celdas_bien paginas columnas_bien"
).split()


def parte(a, b):
    return f"{a}/{b} ({100 * a / max(b, 1):.0f} %)"


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("analisis", type=Path, nargs="?")
    a.add_argument("--detalle", action="store_true", help="fallos de cada página de ajuste")
    a.add_argument("--lista", action="store_true")
    a.add_argument("--titulos", action="store_true", help="mide solo los títulos, con titulos.json")
    a = a.parse_args()
    verdad = json.loads((CORPUS / ("titulos.json" if a.titulos else "estructura.json")).read_text())
    if a.titulos:
        nada = {"grupo": "todas", "columnas": None, "tablas": [], "tablas_dudosas": []}
        verdad = [nada | v for v in verdad]
    if a.lista:
        print("\n".join(f"{v['archivo']} {v['pagina']}" for v in verdad))
        return
    sumas = {}
    for i, v in enumerate(verdad):
        doc = json.loads((a.analisis / f"{v['archivo'][:-4]}-{v['pagina']}.json").read_text())
        m, fallos = medir(v, doc["paginas"][0])
        for clave in {"todas", v["parte"], v["grupo"]}:
            s = sumas.setdefault(clave, dict.fromkeys(NOMBRES, 0))
            for n in NOMBRES:
                s[n] += m[n]
        # Mirar los fallos de las de prueba sería ajustar con ellas.
        if a.detalle and fallos and v["parte"] == "ajuste":
            print(f"{i:3} {v['archivo']} {v['pagina']}: " + "; ".join(fallos))
    for clave, s in sorted(sumas.items(), reverse=True):
        titulos = f"{clave:7} títulos hallados {parte(s['titulos_bien'], s['titulos'])}, sobran {parte(s['titulos_sobran'], s['titulos_salen'])}"
        if a.titulos:
            print(titulos)
            continue
        print(
            f"{titulos} | tablas halladas {parte(s['tablas_bien'], s['tablas'])}, sobran {s['tablas_sobran']},"
            f" filas y columnas exactas {parte(s['rejilla'], s['tablas'])}, perfectas {parte(s['perfectas'], s['tablas'])}"
            f" | celdas bien {parte(s['celdas_bien'], s['celdas'])}, de las que salen {parte(s['celdas_bien'], s['celdas_salen'])}"
            f" | columnas {parte(s['columnas_bien'], s['paginas'])}"
        )


if __name__ == "__main__":
    main()
