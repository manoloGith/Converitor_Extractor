#!/usr/bin/env python3
"""Entrena la IA pequeña que repasa los títulos de las páginas escaneadas.

Uso: titulos.py CARPETA_DE_RASGOS [--guardar crates/ce-estructura/src/titulos.txt]

Los rasgos los calcula el ejemplo `estructura` de ce-nucleo con la opción `rasgos`.
Aprende de las páginas de ajuste de `corpus/estructura.json` y de las de
`corpus/titulos.json`. Las cifras que escribe son de documentos que el modelo no
ha visto: se entrena diez veces, apartando cada vez una décima parte. Las páginas
de prueba no se tocan. Con `--lista` escribe las páginas que hay que analizar.
Necesita `pip install scikit-learn`.
"""

import argparse
import json
from pathlib import Path

import numpy as np

CORPUS = Path(__file__).parents[2] / "corpus"


def dentro(p, c):
    return c[0] <= p[0] < c[2] and c[1] <= p[1] < c[3]


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("rasgos", type=Path, nargs="?")
    a.add_argument("--guardar", type=Path)
    a.add_argument("--lista", action="store_true")
    a.add_argument("--detalle", action="store_true", help="bloques que pasan a título sin serlo")
    a = a.parse_args()
    paginas = [p for p in json.loads((CORPUS / "estructura.json").read_text()) if p["parte"] == "ajuste"]
    paginas += [p for p in json.loads((CORPUS / "titulos.json").read_text()) if p["parte"] == "ajuste"]
    if a.lista:
        print("\n".join(f"{p['archivo']} {p['pagina']}" for p in paginas))
        return

    from sklearn.model_selection import GroupKFold, cross_val_predict
    from sklearn.neural_network import MLPClassifier
    from sklearn.pipeline import make_pipeline
    from sklearn.preprocessing import StandardScaler

    x, y, grupos, tipos = [], [], [], []
    for n, p in enumerate(paginas):
        nombres, bloques = json.loads((a.rasgos / f"{p['archivo'][:-4]}-{p['pagina']}.rasgos.json").read_text())
        for i, (tipo, centros, valores) in enumerate(bloques):
            parte = lambda cajas: sum(any(dentro(c, k) for k in cajas) for c in centros) / len(centros)
            if parte(p["dudosos"]) >= 0.5:
                continue
            x.append(valores)
            y.append(parte(p["titulos"]) >= 0.5)
            grupos.append(n)
            tipos.append(tipo)
    x, y, detectado = np.array(x), np.array(y), np.array([t == "titulo" for t in tipos])
    print(f"{len(paginas)} páginas, {len(y)} bloques, {y.sum()} títulos")

    def cifras(nombre, es):
        print(f"{nombre:28} hallados {(es & y).sum()}/{y.sum()}  sobran {(es & ~y).sum()}")

    modelo = make_pipeline(StandardScaler(), MLPClassifier((8,), alpha=1, max_iter=3000, random_state=0))
    seguridad = cross_val_predict(modelo, x, y, groups=grupos, cv=GroupKFold(10), method="predict_proba")[:, 1]
    cifras("Solo el detector", detectado)
    for sube in (0.5, 0.6, 0.7, 0.8):
        cifras(f"Con repaso desde {sube}", seguridad > sube)
    if a.detalle:
        for i in np.flatnonzero((seguridad > 0.6) & ~y):
            print("sobra", paginas[grupos[i]]["archivo"], paginas[grupos[i]]["pagina"], tipos[i], round(seguridad[i], 2))

    modelo.fit(x, y)
    if a.guardar:
        # Cada renglón es una neurona: término fijo y pesos. La última es la de salida.
        escala, red = modelo[0], modelo[1]
        pesos = red.coefs_[0].T / escala.scale_
        fijos = red.intercepts_[0] - pesos @ escala.mean_
        neuronas = [[f, *p] for f, p in zip(fijos, pesos)] + [[red.intercepts_[1][0], *red.coefs_[1][:, 0]]]
        renglones = ["# Generado por herramientas/entrenar/titulos.py", "# " + " ".join(nombres)]
        renglones += [" ".join(f"{v:.4f}" for v in n) for n in neuronas]
        a.guardar.write_text("\n".join(renglones) + "\n")


if __name__ == "__main__":
    main()
