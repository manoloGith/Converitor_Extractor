#!/usr/bin/env python3
"""Descarga el corpus de pruebas a partir de indice.csv (solo biblioteca estándar).

Los PDF salen del corpus público CC-MAIN-2021-31-PDF-UNTRUNCATED (SafeDocs),
alojado por Digital Corpora. Se pide solo el fragmento de cada ZIP que hace
falta y se comprueba el SHA-256 de cada archivo.

Ejemplos:
    python descargar.py
    python descargar.py --destino D:\\corpus --objeto tabla_bordes --max 50
    python descargar.py --indice indice_texto_roto.csv --destino texto_roto
"""
import argparse
import collections
import csv
import hashlib
import struct
import sys
import time
import urllib.request
import zlib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

BASE = ("https://digitalcorpora.s3.amazonaws.com/corpora/files/"
        "CC-MAIN-2021-31-PDF-UNTRUNCATED/zipfiles/")
AQUI = Path(__file__).resolve().parent


def pedir(url, rango):
    """Devuelve (bytes, tamaño total del objeto) para un rango HTTP."""
    for intento in range(5):
        try:
            peticion = urllib.request.Request(url, headers={"Range": f"bytes={rango}"})
            with urllib.request.urlopen(peticion, timeout=90) as r:
                if r.status != 206:
                    raise OSError(f"el servidor no respeta los rangos (HTTP {r.status})")
                return r.read(), int(r.headers["Content-Range"].split("/")[1])
        except OSError:
            if intento == 4:
                raise
            time.sleep(2 ** intento)


def leer_directorio(url):
    """Lee el directorio central: nombre -> (método, comprimido, original, posición)."""
    cola, total = pedir(url, "-200000")
    inicio = total - len(cola)
    fin = cola.rfind(b"PK\x05\x06")
    tam, pos = struct.unpack("<II", cola[fin + 12:fin + 20])
    if pos == 0xFFFFFFFF or tam == 0xFFFFFFFF:  # ZIP64
        fin64 = cola.rfind(b"PK\x06\x06")
        tam, pos = struct.unpack("<QQ", cola[fin64 + 40:fin64 + 56])
    if pos >= inicio:
        datos = cola[pos - inicio:pos - inicio + tam]
    else:
        datos, _ = pedir(url, f"{pos}-{pos + tam - 1}")

    entradas, p = {}, 0
    while datos[p:p + 4] == b"PK\x01\x02":
        metodo, = struct.unpack("<H", datos[p + 10:p + 12])
        comp, orig = struct.unpack("<II", datos[p + 20:p + 28])
        n_nombre, n_extra, n_coment = struct.unpack("<HHH", datos[p + 28:p + 34])
        desp, = struct.unpack("<I", datos[p + 42:p + 46])
        nombre = datos[p + 46:p + 46 + n_nombre].decode("utf-8")
        extra = datos[p + 46 + n_nombre:p + 46 + n_nombre + n_extra]
        q = 0
        while q + 4 <= len(extra):
            ident, largo = struct.unpack("<HH", extra[q:q + 4])
            if ident == 1:  # campos de 64 bits, solo los que desbordan
                valores = iter(struct.unpack(f"<{largo // 8}Q", extra[q + 4:q + 4 + largo // 8 * 8]))
                orig = next(valores) if orig == 0xFFFFFFFF else orig
                comp = next(valores) if comp == 0xFFFFFFFF else comp
                desp = next(valores) if desp == 0xFFFFFFFF else desp
            q += 4 + largo
        entradas[nombre.rsplit("/", 1)[-1]] = (metodo, comp, orig, desp)
        p += 46 + n_nombre + n_extra + n_coment
    return entradas


def sha256(ruta):
    return hashlib.sha256(ruta.read_bytes()).hexdigest()


def bajar_grupo(numero, filas, destino):
    """Descarga todos los archivos pedidos de un mismo ZIP."""
    resultado = []
    pendientes = []
    for f in filas:
        ruta = destino / f["archivo"]
        if ruta.exists() and sha256(ruta) == f["sha256"]:
            resultado.append((f["archivo"], "ya estaba"))
        else:
            pendientes.append(f)
    if not pendientes:
        return resultado
    miles = int(numero) // 1000 * 1000
    url = f"{BASE}{miles:04d}-{miles + 999:04d}/{numero}.zip"
    try:
        entradas = leer_directorio(url)
    except Exception as e:
        return resultado + [(f["archivo"], f"error: {e}") for f in pendientes]
    for f in pendientes:
        nombre = f["archivo"]
        try:
            metodo, comp, _, desp = entradas[nombre]
            datos, _ = pedir(url, f"{desp}-{desp + 30 + 1024 + comp}")
            n_nombre, n_extra = struct.unpack("<HH", datos[26:30])
            ini = 30 + n_nombre + n_extra
            datos = datos[ini:ini + comp]
            if metodo == 8:
                datos = zlib.decompress(datos, -15)
            if hashlib.sha256(datos).hexdigest() != f["sha256"]:
                raise ValueError("el SHA-256 no coincide")
            temporal = destino / (nombre + ".parcial")
            temporal.write_bytes(datos)
            temporal.replace(destino / nombre)
            resultado.append((nombre, "descargado"))
        except Exception as e:
            resultado.append((nombre, f"error: {e!r}"))
    return resultado


def main():
    ap = argparse.ArgumentParser(description="Descarga el corpus de pruebas de OCR.")
    ap.add_argument("--indice", type=Path, default=AQUI / "indice.csv")
    ap.add_argument("--destino", type=Path, default=AQUI / "pdf")
    ap.add_argument("--objeto", action="append", default=[],
                    help="solo PDF con esta etiqueta de objetos (se puede repetir)")
    ap.add_argument("--max", type=int, help="número máximo de PDF")
    ap.add_argument("--hilos", type=int, default=16)
    args = ap.parse_args()

    with open(args.indice, encoding="utf-8-sig", newline="") as f:
        filas = [x for x in csv.DictReader(f)
                 if set(args.objeto) <= set(x["objetos"].split())]
    filas = filas[:args.max]
    if not filas:
        sys.exit("Ningún PDF cumple el filtro.")
    args.destino.mkdir(parents=True, exist_ok=True)

    grupos = collections.defaultdict(list)
    for x in filas:
        grupos[x["archivo"][:4]].append(x)
    cuenta, errores = collections.Counter(), []
    with ThreadPoolExecutor(args.hilos) as pool:
        for res in pool.map(lambda g: bajar_grupo(*g, args.destino), grupos.items()):
            for nombre, estado in res:
                cuenta[estado.split(":")[0]] += 1
                if estado.startswith("error"):
                    errores.append(f"{nombre}: {estado}")
            print(f"\r{sum(cuenta.values())}/{len(filas)}", end="", flush=True)
    print("\n" + ", ".join(f"{k}: {v}" for k, v in cuenta.items()))
    if errores:
        sys.exit("\n".join(errores))


if __name__ == "__main__":
    main()
