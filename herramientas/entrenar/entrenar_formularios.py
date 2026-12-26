#!/usr/bin/env python3
"""Entrena los dos modelos de formularios de ce-estructura.

Uso: entrenar_formularios.py CARPETA [CARPETA...] [--imagenes imagenes.tsv] [--guardar]

Cada carpeta es de `inventar_formularios.py`, con los `.ejemplos` que deja
`converitor ejemplos NNNN.pdf NNNN.ejemplos`. Un modelo dice si dos trozos de
texto vecinos son del mismo bloque; el otro, si una zona tomada por imagen es texto.
El TSV añade zonas de documentos reales revisadas a mano: documento, 1 si es texto o
0 si es imagen, y sus rasgos.
Las cifras son de páginas que el modelo no ha visto: se entrena cinco veces,
apartando cada vez una quinta parte. Necesita `pip install lightgbm`.
"""

import argparse
import json
import re
from collections import Counter
from pathlib import Path

import lightgbm as lgb
import numpy as np

from entrenar import nodos

RAIZ = Path(__file__).resolve().parents[2] / "crates/ce-estructura/src"
AJUSTES = dict(objective="binary", learning_rate=0.08, num_leaves=16, feature_fraction=0.7,
    bagging_fraction=0.8, bagging_freq=1, lambda_l2=5.0, verbose=-1, seed=1)
ARBOLES = 150
# Hojas con pocos ejemplos en el segundo, que tiene muchos menos.
MINIMO = {"van_juntos": 30, "es_texto": 10}


def rasgos(nombre):
    texto = (RAIZ / "formularios.rs").read_text()
    return re.findall(r'"(\w+)"', re.search(rf"pub const {nombre}: .*?= \[(.*?)\];", texto, re.S).group(1))


def bloque_de(caja, verdad):
    """Bloque de la palabra real que está debajo de una caja leída."""
    x, y = caja["x"] + caja["ancho"] / 2, caja["y"] + caja["alto"] / 2
    fuera = np.maximum(np.maximum(verdad[:, 0] - x, x - verdad[:, 2]), 0) + 2 * np.maximum(np.maximum(verdad[:, 1] - y, y - verdad[:, 3]), 0)
    # A igual distancia, la de centro más cercano: el dato puede pisar su etiqueta.
    fuera = fuera + 0.01 * abs((verdad[:, 1] + verdad[:, 3]) / 2 - y)
    i = int(np.argmin(fuera))
    return i if fuera[i] < 4 else None


def leer(carpetas):
    juntos, textos = [], []
    for ruta in sorted(r for c in carpetas for r in c.glob("*.ejemplos")):
        palabras = json.loads(ruta.with_suffix(".verdad").read_text())
        if not palabras:
            continue
        verdad = np.array([[x, y, x + w, y + h] for _, _, x, y, w, h in palabras])
        de = [p[1] for p in palabras]
        for n, e in enumerate(json.loads(ruta.read_text())):
            clave = f"{ruta}#{n}"
            bloques = []
            for tramo in e["tramos"]:
                suyos = Counter(de[i] for i in (bloque_de(c, verdad) for c in tramo) if i is not None)
                bloques.append(suyos.most_common(1)[0][0] if suyos else None)
            for a, b, r in e["parejas"]:
                if bloques[a] and bloques[b]:
                    juntos.append((clave, r, bloques[a] == bloques[b]))
            for caja, r in e["imagenes"]:
                dentro = [d.startswith("imagen") for d, (x0, y0, x1, y1) in zip(de, verdad)
                    if caja["x"] < (x0 + x1) / 2 < caja["x"] + caja["ancho"] and caja["y"] < (y0 + y1) / 2 < caja["y"] + caja["alto"]]
                if dentro:
                    textos.append((clave, r, sum(dentro) * 2 < len(dentro)))
    return juntos, textos


def probar(nombre, nombres, filas):
    grupos = {d: i % 5 for i, d in enumerate(np.random.default_rng(1).permutation(sorted({f[0] for f in filas})))}
    g = np.array([grupos[f[0]] for f in filas])
    x, y = np.array([f[1] for f in filas], dtype=np.float32), np.array([f[2] for f in filas], dtype=int)
    p = np.zeros(len(y))
    for k in range(5):
        modelo = lgb.train(AJUSTES | dict(min_child_samples=MINIMO[nombre]), lgb.Dataset(x[g != k], y[g != k], feature_name=nombres), ARBOLES)
        p[g == k] = modelo.predict(x[g == k])
    si = p > 0.5
    print(f"{nombre}: {len(y)} casos de {len(grupos)} páginas, {y.mean():.0%} que sí. Aciertos en páginas no vistas: {(si == y).mean():.2%}"
        f"  (de los que sí, {si[y == 1].mean():.1%}; de los que no, {1 - si[y == 0].mean():.1%})")
    real = np.array([not f[0].startswith("/") and "#" not in f[0] for f in filas])
    if real.any():
        print(f"  Solo en las {real.sum()} de documentos reales: {(si == y)[real].mean():.1%}  (de los que sí, {si[real & (y == 1)].mean():.0%}; de los que no, {1 - si[real & (y == 0)].mean():.1%})")
    modelo = lgb.train(AJUSTES | dict(min_child_samples=MINIMO[nombre]), lgb.Dataset(x, y, feature_name=nombres), ARBOLES)
    uso = sorted(zip(modelo.feature_importance("gain"), nombres), reverse=True)
    print("  Lo que más mira:", ", ".join(n for _, n in uso[:8]))
    return modelo


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("carpetas", type=Path, nargs="+")
    a.add_argument("--imagenes", type=Path)
    a.add_argument("--guardar", action="store_true")
    a = a.parse_args()
    juntos, textos = leer(a.carpetas)
    if a.imagenes:
        reales = [linea.split("\t") for linea in a.imagenes.read_text().splitlines()]
        textos += [(doc, [float(v) for v in r], es == "1") for doc, es, *r in reales]
    for nombre, constante, filas in (("van_juntos", "RASGOS", juntos), ("es_texto", "RASGOS_IMAGEN", textos)):
        nombres = rasgos(constante)
        modelo = probar(nombre, nombres, filas)
        if a.guardar:
            arboles = [nodos(t) for t in modelo.dump_model()["tree_info"]]
            texto = "# Generado por herramientas/entrenar/entrenar_formularios.py\n" + " ".join(nombres) + "\n"
            (RAIZ / f"modelos/{nombre}.txt").write_text(texto + "".join("\n".join(n) + "\n\n" for n in arboles))


if __name__ == "__main__":
    main()
