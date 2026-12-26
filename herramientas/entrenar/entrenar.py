#!/usr/bin/env python3
"""Entrena el modelo que elige cómo montar cada página en Word.

Uso: entrenar.py CARPETA_DE_MEDIDAS [--guardar crates/ce-exportar/src/word/modelo.txt]

Aprende de los CSV que deja `medir.py`. El modelo son unos árboles de decisión
pequeños que calculan cuánto se parecería al original cada forma de la página,
comparada con tenerlo todo en cuadros de texto. Las cifras son de documentos que
el modelo no ha visto: se entrena cinco veces, apartando cada vez una quinta parte.
Lo que se guarda se entrena con todos. Necesita `pip install lightgbm`.
"""

import argparse
import csv
from collections import defaultdict
from pathlib import Path

import lightgbm as lgb
import numpy as np

# Lo que tiene que ganar una forma para que compense usar cuadros de texto: todo
# el texto en cuadros o alguno. Son
# las mismas cifras que en plan.rs.
COSTE_TEXTO = 0.1
COSTE_CUADRO = 0.02
AJUSTES = dict(
    objective="l2", learning_rate=0.05, num_leaves=16, min_child_samples=25,
    feature_fraction=0.7, bagging_fraction=0.8, bagging_freq=1, lambda_l2=5.0, verbose=-1, seed=1, num_threads=1,  # Más hilos no ganan nada con tan pocos datos.
)
ARBOLES = 150


def leer(carpeta):
    paginas = defaultdict(list)
    for ruta in sorted(Path(carpeta).glob("*.csv")):
        for f in csv.DictReader(ruta.open()):
            paginas[ruta.stem, f["pagina"]].append(f)
    nombres = [n for n in next(iter(paginas.values()))[0] if n not in ("pagina", "forma", "parecido")]
    salida = []
    for (doc, _), filas in paginas.items():
        x = np.array([[float(f[n]) for n in nombres] for f in filas], dtype=np.float32)
        y = np.array([float(f["parecido"]) for f in filas])
        salida.append((doc, x, y))
    return nombres, salida


def entrenar(nombres, paginas):
    x = np.vstack([p[1] for p in paginas])
    y = np.concatenate([p[2] - p[2][-1] for p in paginas])
    # Todas las páginas pesan lo mismo, tengan las formas que tengan.
    peso = np.concatenate([np.full(len(p[2]), 1 / len(p[2])) for p in paginas])
    return lgb.train(AJUSTES, lgb.Dataset(x, y, weight=peso, feature_name=nombres), ARBOLES)


def coste(nombres, x):
    return COSTE_TEXTO * x[:, nombres.index("en_cuadros")] + COSTE_CUADRO * (x[:, nombres.index("cuadros")] > 0)


def resumen(titulo, nombres, elegidas):
    palabras = np.array([np.expm1(x[i][nombres.index("palabras")]) for x, _, i in elegidas])
    en_cuadros = np.array([x[i][nombres.index("en_cuadros")] for x, _, i in elegidas])
    y = np.array([y[i] for _, y, i in elegidas])
    print(
        f"{titulo:32} parecido {y.mean():.3f}  peor 5 % {np.quantile(y, 0.05):.3f}  descolocadas {(y < 0.2).sum():3}"
        f"  texto en cuadros {(palabras * en_cuadros).sum() / palabras.sum():6.1%}  páginas con cuadros {(en_cuadros > 0).mean():6.1%}"
    )


def nodos(arbol):
    """Árbol como lista de nodos: rasgo umbral menor mayor, o «= valor» si es una hoja."""
    lista = []

    def anadir(n):
        aqui = len(lista)
        lista.append(None)
        if "leaf_value" in n:
            lista[aqui] = f"= {n['leaf_value']:.5g}"
        else:
            menor, mayor = anadir(n["left_child"]), anadir(n["right_child"])
            lista[aqui] = f"{n['split_feature']} {n['threshold']:.6g} {menor} {mayor}"
        return aqui

    anadir(arbol["tree_structure"])
    return lista


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("medidas", type=Path)
    a.add_argument("--guardar", type=Path)
    a = a.parse_args()
    nombres, paginas = leer(a.medidas)
    docs = sorted({p[0] for p in paginas})
    print(f"{len(docs)} documentos, {len(paginas)} páginas, {sum(len(p[2]) for p in paginas)} formas")

    grupo = {d: i for d, i in zip(docs, np.random.default_rng(1).permutation(len(docs)) % 5)}
    elegidas = []
    for g in range(5):
        modelo = entrenar(nombres, [p for p in paginas if grupo[p[0]] != g])
        for d, x, y in paginas:
            if grupo[d] == g:
                elegidas.append((x, y, int(np.argmax(modelo.predict(x) - coste(nombres, x)))))
    resumen("Todo seguido", nombres, [(x, y, 0) for _, x, y in paginas])
    resumen("Todo en cuadros", nombres, [(x, y, len(y) - 1) for _, x, y in paginas])
    resumen("Modelo (documentos no vistos)", nombres, elegidas)
    resumen("La mejor elección posible", nombres, [(x, y, int(np.argmax(y - coste(nombres, x)))) for _, x, y in paginas])

    if a.guardar:
        modelo = entrenar(nombres, paginas)
        arboles = [nodos(t) for t in modelo.dump_model()["tree_info"]]
        texto = "# Generado por herramientas/entrenar/entrenar.py\n" + " ".join(nombres) + "\n"
        a.guardar.write_text(texto + "".join("\n".join(n) + "\n\n" for n in arboles))
        print(f"{len(arboles)} árboles, {sum(map(len, arboles))} nodos, {a.guardar.stat().st_size // 1024} KB")
        uso = sorted(zip(modelo.feature_importance("gain"), nombres), reverse=True)
        print("Lo que más mira:", ", ".join(n for _, n in uso[:10]))


if __name__ == "__main__":
    main()
