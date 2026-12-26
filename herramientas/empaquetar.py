"""Prepara la carpeta portable de Windows con el programa, las bibliotecas y los modelos.

    cargo build --release
    target/release/converitor --runtime runtime preparar --sistema windows
    python herramientas/empaquetar.py --runtime runtime --salida dist

Solo usa la biblioteca estándar de Python.
"""

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent
# onnxruntime.dll las necesita y un Windows recién instalado no las trae.
VISUAL_C = ["msvcp140.dll", "msvcp140_1.dll", "vcruntime140.dll", "vcruntime140_1.dll"]
RUNTIME = ["pdfium.dll", "onnxruntime.dll", "modelos"]


def buscar_visual_c(carpeta):
    """Carpeta con las DLL de Visual C++ que Microsoft permite distribuir."""
    if carpeta:
        return Path(carpeta)
    halladas = []
    for base in (os.environ.get("ProgramFiles"), os.environ.get("ProgramFiles(x86)")):
        if base:
            halladas += Path(base).glob("Microsoft Visual Studio/*/*/VC/Redist/MSVC/*/x64/Microsoft.VC*.CRT")
    completas = [c for c in halladas if all((c / d).is_file() for d in VISUAL_C)]
    if not completas:
        sys.exit("No se encuentran las DLL de Visual C++; indica su carpeta con --visual-c")
    return max(completas, key=lambda c: [int(n) if n.isdigit() else 0 for n in c.parent.parent.name.split(".")])


def licencias_de_rust(destino):
    """Reúne las licencias de las librerías que van dentro del programa."""
    orden = ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", destino]
    datos = json.loads(subprocess.run(orden, cwd=RAIZ, check=True, capture_output=True).stdout)
    paquetes = {p["id"]: p for p in datos["packages"]}
    nodos = {n["id"]: n for n in datos["resolve"]["nodes"]}
    propios = set(datos["workspace_members"])
    # Solo lo que se enlaza: ni herramientas de compilación ni pruebas.
    usados, cola = set(), list(propios)
    while cola:
        actual = cola.pop()
        if actual in usados:
            continue
        usados.add(actual)
        cola += [d["pkg"] for d in nodos[actual]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    textos, lineas = {}, []
    for p in sorted((paquetes[i] for i in usados - propios), key=lambda p: (p["name"], p["version"])):
        lineas.append(f"{p['name']} {p['version']}: {p['license'] or 'ver su archivo de licencia'}")
        for archivo in sorted(Path(p["manifest_path"]).parent.iterdir()):
            if archivo.is_file() and archivo.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT")):
                texto = archivo.read_text("utf-8", "replace").strip()
                clave = hashlib.sha256("".join(texto.split()).encode()).hexdigest()
                textos.setdefault(clave, (texto, []))[1].append(p["name"])
    return lineas, list(textos.values())


def escribir_licencias(ruta, runtime, destino):
    lineas, textos = licencias_de_rust(destino)
    raya = "\n\n" + "=" * 78 + "\n"
    with open(ruta, "w", encoding="utf-8-sig", newline="\r\n") as f:
        f.write("COMPONENTES DE TERCEROS QUE USA CONVERITOR\n\n")
        f.write("Interfaz hecha con Slint (https://slint.dev), con su licencia Royalty-free 2.0.\n")
        f.write("Modelos de PaddleOCR (https://github.com/PaddlePaddle/PaddleOCR), licencia Apache 2.0,\n")
        f.write("convertidos por oar-ocr (https://github.com/GreatV/oar-ocr).\n")
        f.write("Modelo de letra manuscrita de Benjamin Kiessling, ALMAnaCH, Inria Paris\n")
        f.write("(https://zenodo.org/records/21788405), licencia Apache 2.0, convertido a ONNX por el\n")
        f.write("proyecto Epryx (https://huggingface.co/Magn1mf/pp-ocrv6-small-htr-onnx).\n")
        f.write("Bibliotecas de Visual C++ de Microsoft, distribuidas según sus condiciones.\n\n")
        f.write((RAIZ / "crates/ce-aprendizaje/datos/LICENCIA.md").read_text("utf-8"))
        f.write(raya + "LIBRERÍAS DE RUST\n\n" + "\n".join(lineas))
        for texto, nombres in textos:
            f.write(raya + "Usada por: " + ", ".join(sorted(set(nombres))) + "\n\n" + texto)
        for archivo in sorted((runtime / "licencias").rglob("*")):
            if archivo.is_file():
                f.write(raya + f"{archivo.parent.name}: {archivo.name}\n\n" + archivo.read_text("utf-8", "replace").strip())


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--programas", type=Path, default=RAIZ / "target/release")
    p.add_argument("--runtime", type=Path, default=RAIZ / "runtime")
    p.add_argument("--salida", type=Path, default=RAIZ / "dist")
    p.add_argument("--visual-c", help="carpeta con las DLL de Visual C++")
    p.add_argument("--destino", default="x86_64-pc-windows-msvc")
    a = p.parse_args()

    carpeta = a.salida / "Converitor"
    if carpeta.exists():
        shutil.rmtree(carpeta)
    carpeta.mkdir(parents=True)
    shutil.copy2(a.programas / "converitor-app.exe", carpeta / "Converitor.exe")
    shutil.copy2(a.programas / "converitor.exe", carpeta / "converitor-consola.exe")
    visual_c = buscar_visual_c(a.visual_c)
    for dll in VISUAL_C:
        shutil.copy2(visual_c / dll, carpeta / dll)
    (carpeta / "runtime").mkdir()
    for nombre in RUNTIME:
        origen = a.runtime / nombre
        if origen.is_dir():
            shutil.copytree(origen, carpeta / "runtime" / nombre)
        else:
            shutil.copy2(origen, carpeta / "runtime" / nombre)
    # Con esta carpeta el programa guarda todo a su lado.
    (carpeta / "datos").mkdir()
    (carpeta / "datos/LEEME.txt").write_text(
        "Aquí se guardan tus plantillas, tus ajustes y lo que la IA aprende de tus correcciones.\n",
        encoding="utf-8-sig", newline="\r\n",
    )
    for origen, nombre in ((RAIZ / "herramientas/LEEME.txt", "LEEME.txt"), (RAIZ / "LICENSE", "LICENCIA.txt")):
        (carpeta / nombre).write_text(origen.read_text("utf-8"), encoding="utf-8-sig", newline="\r\n")
    shutil.copytree(RAIZ / "pruebas/pdf", carpeta / "ejemplos")
    shutil.copytree(RAIZ / "pruebas/entradas", carpeta / "ejemplos", dirs_exist_ok=True)
    escribir_licencias(carpeta / "LICENCIAS.txt", a.runtime, a.destino)
    total = sum(f.stat().st_size for f in carpeta.rglob("*") if f.is_file())
    print(f"{carpeta}: {total / 1e6:.0f} MB")


if __name__ == "__main__":
    main()
