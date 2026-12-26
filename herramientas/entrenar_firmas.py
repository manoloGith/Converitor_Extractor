"""Entrena el detector de firmas de ce-estructura.

Uso: python herramientas/entrenar_firmas.py firmas.tsv   (necesita scikit-learn)

Cada línea del TSV es un trazo revisado a mano: documento, 1 si es firma o 0 si no,
y las medidas de `firmas::candidatas`. Mide el acierto sin mezclar documentos y
escribe los árboles en crates/ce-estructura/src/firmas/arboles.rs.
"""
import sys
from pathlib import Path
import numpy as np
from sklearn.ensemble import GradientBoostingClassifier
from sklearn.metrics import average_precision_score
from sklearn.model_selection import GroupKFold, cross_val_predict

filas = [l.split("\t") for l in Path(sys.argv[1]).read_text(encoding="utf-8").splitlines()]
grupo = np.array([f[0] for f in filas])
y = np.array([int(f[1]) for f in filas])
x = np.array([[float(v) for v in f[2:]] for f in filas], dtype=np.float32)

modelo = GradientBoostingClassifier(n_estimators=100, max_depth=3, learning_rate=0.15, subsample=0.7, random_state=0)
p = cross_val_predict(modelo, x, y, groups=grupo, cv=GroupKFold(8), method="predict_proba")[:, 1]
vistas = p >= 0.5
print(f"{len(y)} trazos, {y.sum()} de firmas. Precisión media {average_precision_score(y, p):.3f}. "
      f"Con el límite en 0,5: encuentra {(vistas & (y == 1)).sum()} y se equivoca en {(vistas & (y == 0)).sum()}.")

modelo.fit(x, y)
base = float(np.log(y.mean() / (1 - y.mean())))
nodos, raices = [], []
for (arbol,) in modelo.estimators_:
    t, inicio = arbol.tree_, len(nodos)
    raices.append(inicio)
    for i in range(t.node_count):
        if t.children_left[i] < 0:
            nodos.append((-1, modelo.learning_rate * t.value[i][0][0], 0, 0))
        else:
            nodos.append((t.feature[i], t.threshold[i], inicio + t.children_left[i], inicio + t.children_right[i]))

salida = Path(__file__).parent.parent / "crates/ce-estructura/src/firmas/arboles.rs"
salida.parent.mkdir(exist_ok=True)
lineas = ["//! Generado por herramientas/entrenar_firmas.py. No se edita a mano.", "", "use super::Nodo;", "",
          f"pub(super) const BASE: f32 = {base:.5};", "", f"pub(super) const RAICES: [u16; {len(raices)}] = {raices};", "",
          "#[rustfmt::skip]", f"pub(super) const NODOS: [Nodo; {len(nodos)}] = ["]
lineas += [f"    Nodo({m}, {float(v):.5f}, {a}, {b})," for m, v, a, b in nodos]
salida.write_text("\n".join(lineas + ["];", ""]), encoding="utf-8")
print(f"{len(nodos)} nodos en {salida}")
