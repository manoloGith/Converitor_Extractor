# Converitor Extractor

Lee PDF en español, digitales o escaneados, y reconoce su texto y su
estructura: títulos, párrafos, listas, tablas, imágenes, sellos, encabezados,
pies y notas. Funciona en local, en Windows (y Linux), sin Office y sin enviar
nada a internet.

Está escrito en Rust y dividido en librerías que se pueden usar en otros
programas. Ahora mismo está hecho el **núcleo**, con un programa de consola para
probarlo. El plan completo está en [docs/INDICE.md](docs/INDICE.md).

## Probarlo

Hace falta [Rust](https://rustup.rs) 1.95 o posterior. En Windows, su
instalador ofrece también las herramientas de C++ de Microsoft que necesita.

```
cargo build --release
target\release\converitor preparar
target\release\converitor analizar documento.pdf
```

`preparar` descarga una sola vez las bibliotecas y los modelos (unos 210 MB) en
la carpeta `runtime`, y comprueba que son los correctos. Es lo único que usa
internet. Para llevar el programa a otro equipo, copia el `.exe` junto a esa
carpeta.

`analizar` crea una carpeta con el nombre del PDF:

| Archivo | Contenido |
| --- | --- |
| `texto.txt` | El texto en orden de lectura, con las tablas separadas por tabuladores |
| `documento.json` | Todo lo reconocido: bloques, tablas, palabras, posiciones y confianza |
| `pagina-0001-imagen-1.png` | Las imágenes y los sellos recortados |

Opciones útiles (`converitor analizar --help` las muestra todas):

| Opción | Para qué |
| --- | --- |
| `-p 1,3,5-8` | Analizar solo unas páginas |
| `--consumo ligero` | Equipos con poca memoria: usa un modelo de estructura de 5 MB en vez de 131 |
| `--consumo minimo` | Sin modelo de estructura, solo geometría |
| `--hilos 1` | Limitar la CPU. Por defecto usa la mitad de los núcleos, hasta 4 |
| `--forzar-ocr` | Leer la imagen aunque el PDF ya tenga texto |
| `--sin-corregir` | Ver el texto tal como lo lee el OCR |

## Cómo aprende

El núcleo lleva una IA pequeña que corrige los errores del OCR. Viene entrenada
con palabras revisadas a mano de PDF escaneados reales, y sigue aprendiendo de
tus correcciones:

1. Analiza un PDF.
2. Copia `documento.json`, corrige en la copia los campos `texto` o `tipo`, y
   deja los `id` como están.
3. `converitor aprender documento.json documento-corregido.json`

Aprende al momento, sin tarjeta gráfica. Lo tuyo se guarda en
`%LOCALAPPDATA%\Converitor\aprendizaje.json` y no sale del equipo. Cuando cambia
una palabra, conserva la lectura original en `texto_ocr`. Nunca cambia una
palabra que lleve cifras: un importe o un NIF los tiene que decidir una persona.

La aplicación de ventanas hará estas correcciones con el ratón.

## Usarlo desde otro programa

```toml
[dependencies]
ce-nucleo = { git = "https://github.com/manoloGith/Converitor_Extractor" }
```

```rust
use ce_nucleo::{Config, Nucleo, Opciones};
use ce_nucleo::modelo::TipoBloque;

let nucleo = Nucleo::nuevo(Config::en("runtime"))?;
let doc = nucleo.analizar("factura.pdf", &Opciones::default())?;
for bloque in doc.paginas.iter().flat_map(|p| &p.bloques) {
    if bloque.tipo == TipoBloque::Tabla {
        println!("{}", bloque.texto());
    }
}
```

`analizar_con_avance` informa página a página y permite cancelar.

| Librería | Qué hace |
| --- | --- |
| `ce-modelo` | El documento reconocido y su formato JSON. No depende de nada más |
| `ce-pdf` | Abre el PDF, dibuja sus páginas y saca el texto digital |
| `ce-ocr` | Lee el texto de una imagen. Se puede cambiar el motor (`MotorOcr`) |
| `ce-estructura` | Endereza la página y reconoce bloques, tablas, columnas y orden de lectura. Se puede cambiar el detector (`DetectorZonas`) |
| `ce-aprendizaje` | Corrige y aprende |
| `ce-nucleo` | Une todo lo anterior |
| `ce-cli` | El programa de consola |

Las coordenadas van en puntos (1/72 de pulgada) desde la esquina superior
izquierda de la página ya enderezada.

## Pruebas

```
cargo test
cargo test --release -p ce-nucleo --test pdf_de_prueba -- --ignored
```

La segunda orden pasa los PDF de `pruebas/pdf` por el núcleo completo y necesita
haber ejecutado antes `converitor preparar`. Los documentos son inventados. La
lista de 1000 PDF reales y el programa para descargarlos están en
[`corpus`](corpus/README.md).

## Componentes de terceros

| Componente | Licencia |
| --- | --- |
| [Pdfium](https://pdfium.googlesource.com/pdfium/) | BSD de 3 cláusulas y Apache 2.0 |
| [ONNX Runtime](https://github.com/microsoft/onnxruntime) | MIT |
| Modelos de [PaddleOCR](https://github.com/PaddlePaddle/PaddleOCR), convertidos por [oar-ocr](https://github.com/GreatV/oar-ocr) | Apache 2.0 |
| Vocabulario de [wordfreq](https://github.com/rspeer/wordfreq) | [CC BY-SA 4.0](crates/ce-aprendizaje/datos/LICENCIA.md) |
