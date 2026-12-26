# Corpus de pruebas: 1000 PDF en español formados por imágenes

Colección para probar el OCR y el reconocimiento de estructura. Los PDF **no**
están en el repositorio: aquí solo está la lista y el script que los descarga.

```
python descargar.py                                        # los 1000 (1,5 GB) en pdf/
python descargar.py --objeto tabla_bordes --max 50         # solo una parte
python descargar.py --indice indice_texto_roto.csv --destino texto-roto
```

Hace falta Python 3.9 o posterior, sin paquetes adicionales. El script comprueba
el SHA-256 de cada archivo y, si se repite, solo baja lo que falta.

## Contenido

| Archivo | Qué es |
| --- | --- |
| `indice.csv` | 1000 PDF (6555 páginas) cuyas páginas son imágenes, de 1 a 40 páginas |
| `indice_texto_roto.csv` | 31 PDF, no necesariamente escaneados, cuyo texto digital sale ilegible al extraerlo |
| `estructura.json` | 100 páginas con sus títulos, columnas y tablas revisados a mano: 60 para ajustar y 40 para medir |
| `titulos.json` | 212 páginas más con los títulos revisados: 162 para entrenar y 50 para medir |
| `descargar.py` | Descarga y verificación |

Los índices son CSV en UTF-8 con BOM, separados por comas.

## Etiquetas de la columna `objetos`

| Etiqueta | PDF | Criterio |
| --- | ---: | --- |
| `imagen` | 362 | zona gráfica de más del 3 % de la página |
| `tabla_bordes` | 290 | rejilla de líneas de al menos 2 × 2 celdas |
| `tabla_sin_bordes` | 107 | 5 o más líneas con huecos alineados y sin rejilla detectada |
| `url_impresa` | 199 | dirección web o correo visible en la página |
| `enlace_pdf` | 87 | enlace activo en el PDF |
| `campos_formulario` | 78 | campos interactivos del PDF, incluidos los de firma |
| `firma_digital` | 65 | campo de firma digital |
| `anotaciones` | 27 | otras anotaciones del PDF |
| `2_columnas` / `3+_columnas` | 72 / 19 | bloques de texto paralelos |
| `color_sello_o_firma` | 300 | poca tinta de color: sellos, firmas o logotipos |
| `baja_resolucion` | 422 | 150 ppp o menos |
| `torcida` / `girada` | 153 / 25 | más de 0,7° de inclinación / giro de 90°, 180° o 270° |
| `blanco_y_negro` | 152 | compresión CCITT o JBIG2 |
| `dificil` | 109 | confianza media de Tesseract inferior a 75 |
| `capa_ocr_previa` | 248 | ya trae texto de otro OCR |

## Límites

- Las etiquetas y el tipo son **automáticos**: se miró la primera página y, si la
  hay, una intermedia. Sirven para filtrar, no como verdad de referencia; hay
  errores, sobre todo entre tablas con y sin bordes.
- `estructura.json` y `titulos.json` solo llevan posiciones, sin texto. Los revisó
  una sola vez Claude mirando las páginas, así que puede haber algún error.
- Ningún PDF tiene transcripción revisada. `capa_ocr_previa` y
  `confianza_ocr_referencia` vienen de otros OCR y pueden contener fallos.
- Parte de los PDF son imágenes digitales (al menos los 100 clasificados como
  cartel o folleto), no papel pasado por un escáner. También necesitan OCR.
- Se descartaron los PDF cifrados, con JavaScript, con archivos incrustados o con
  acciones de ejecución. Aun así, son archivos de internet: trátalos como no confiables.

## Origen y licencia

Los PDF proceden de [CC-MAIN-2021-31-PDF-UNTRUNCATED](https://digitalcorpora.org/cc-main-2021-31-pdf-untruncated/)
(SafeDocs, a partir de Common Crawl), publicado por Digital Corpora para probar
software de PDF y OCR. Los derechos de cada documento son de su editor original y
**no se han verificado uno a uno**. Pueden contener datos personales. Úsalos solo
para pruebas internas y no los redistribuyas.
