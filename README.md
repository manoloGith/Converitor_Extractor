# Converitor Extractor

Lee PDF, imágenes y PostScript en español, digitales o escaneados, y reconoce su
texto y su estructura: títulos, párrafos, listas, tablas, imágenes, sellos, encabezados,
pies y notas. Funciona en local, en Windows (y Linux), sin Office y sin enviar
nada a internet.

Tiene una aplicación de ventanas, un programa de consola y librerías de Rust que
se pueden usar en otros programas. El diseño y sus límites están en
[docs/INDICE.md](docs/INDICE.md).

## La aplicación

Es portable: se extrae la carpeta donde se quiera y se abre `Converitor.exe`. No
hay que instalar nada. Hace falta Windows 10 u 11 de 64 bits.

1. **Abre un documento** o arrástralo a la ventana y pulsa «Reconocer». Puede ser
   un PDF, una imagen (JPG, PNG, TIFF, BMP, GIF o WebP) o un PostScript (PS o EPS).
2. **Corrige.** Al pulsar un bloque se puede escribir su texto o cambiar su tipo.
   Los recuadros se mueven y se estiran con el ratón. Con «Dibujar zona», o eligiendo
   un bloque, se marca un área y se dice qué es (texto con sus títulos, imagen,
   tabla o formulario), y se vuelve a leer sabiéndolo. «Repasar» enseña una a una las palabras dudosas con su imagen.
   Las correcciones enseñan a la IA.
   Al elegir una tabla se ven sus líneas sobre la página: se dibujan, se mueven y se
   quitan con el ratón, y las celdas se combinan y se separan.
3. **Exporta** a PDF con texto, PDF/A, Word o Excel.
4. **Saca datos.** Si el documento es un formulario, sus campos aparecen solos en
   «Campos». Quita los que sobren y dibuja un recuadro sobre los que falten. Todo
   se guarda junto como plantilla, y en los documentos iguales se coloca solo.
5. **Convierte carpetas enteras** con «Carpeta», también sacando sus datos a un
   solo Excel.

El panel de la derecha se ensancha arrastrando su borde. Se oculta y se recupera
con F9, con «Panel» en la barra o con la flecha de su esquina.

Los ajustes, las plantillas y lo aprendido se guardan en la carpeta `datos`, junto
al programa. Si esa carpeta no existe, en `%LOCALAPPDATA%\Converitor`.

## Compilarlo

Hace falta [Rust](https://rustup.rs) 1.95 o posterior. En Windows, su
instalador ofrece también las herramientas de C++ de Microsoft que necesita. En
Linux, la ventana necesita `libfontconfig-dev`.

```
cargo build --release
target\release\converitor preparar
target\release\converitor-app
```

`preparar` descarga una sola vez las bibliotecas y los modelos (unos 225 MB) en
la carpeta `runtime`, y comprueba que son los correctos. Es lo único que usa
internet. Con Python, `python herramientas/empaquetar.py` prepara en `dist` la
carpeta portable de Windows.

## El programa de consola

```
converitor analizar documento.pdf
```

`analizar` crea una carpeta con el nombre del PDF:

| Archivo | Contenido |
| --- | --- |
| `texto.txt` | El texto en orden de lectura, con las tablas separadas por tabuladores |
| `documento.json` | Todo lo reconocido: bloques, tablas, palabras, posiciones y confianza |
| `pagina-0001-imagen-1.png` | Las imágenes y los sellos recortados |

En lugar de un PDF puede ser una imagen o un PostScript, en esta orden y en todas
las demás. Un TIFF puede tener varias páginas. De un GIF animado se lee la primera
imagen. Las fotos HEIC del iPhone hay que guardarlas antes como JPG.

Opciones útiles (`converitor analizar --help` las muestra todas):

| Opción | Para qué |
| --- | --- |
| `-p 1,3,5-8` | Analizar solo unas páginas |
| `--consumo ligero` | Equipos con poca memoria: usa un modelo de estructura de 5 MB en vez de 131 y no repasa los renglones dudosos |
| `--consumo minimo` | Sin modelo de estructura, solo geometría |
| `--hilos 1` | Limitar la CPU. Por defecto usa la mitad de los núcleos, hasta 4 |
| `--forzar-ocr` | Leer la imagen aunque el PDF ya tenga texto |
| `--sin-corregir` | Ver el texto tal como lo lee el OCR |

## Sacar datos de los PDF

De los formularios salen sin preparar nada, tanto si son rellenables como si son
impresos o escaneados:

```
converitor extraer carpeta-de-solicitudes --salida datos.xlsx
```

Para otros documentos, o para elegir los datos, se usa una plantilla.
Se marcan una vez las zonas que interesan en un PDF de muestra y se guardan como
plantilla. Después se aplica a todos los que sean iguales:

```
converitor plantilla factura.pdf --salida facturas.json --zona "1:480,420,70,16:Total:importe"
converitor extraer carpeta-de-facturas --plantilla facturas.json --salida datos.xlsx
```

Cada zona es `página:x,y,ancho,alto[:nombre[:tipo]]`, en puntos desde la esquina
superior izquierda. En la aplicación se dibujan con el ratón. Sin `--zona`, busca
los datos habituales: fechas, NIF, IBAN, totales, teléfonos, correos y número de
factura.

Con `--formulario`, la plantilla lleva los campos del formulario, y se le pueden
añadir zonas con `--zona`. Si coinciden en el mismo sitio, manda la zona:

```
converitor plantilla solicitud.pdf --formulario --zona "1:60,520,480,30:Observaciones" --salida solicitudes.json
```

- Los tipos son `texto`, `numero`, `importe`, `fecha`, `nif`, `iban`, `telefono`,
  `correo`, `tabla`, `casilla` y `firma`. Los dos últimos valen «Sí» o «No»: de una
  firma se dice si está, no de quién es.
- Un recuadro sobre varias casillas redondas da la opción marcada. En una hoja de
  respuestas sale un campo por pregunta.
- La salida puede ser `.xlsx`, `.csv` o `.json`, con una fila por documento. Lo
  que haya que revisar va marcado y con el motivo.
- Con varias plantillas, se usa en cada PDF la que más se parece. Si no se parece
  ninguna, salen los campos del formulario.
- `--varios` separa un PDF que contiene varios documentos iguales seguidos.

La plantilla guarda palabras de la muestra para reconocer el impreso. Tenlo en
cuenta antes de compartirla si la muestra tiene datos personales.

## Exportar

```
converitor analizar documento.pdf --exportar word,excel,pdf
converitor exportar documento\documento.json documento.pdf -f word
```

La primera orden analiza y exporta. La segunda parte de un análisis ya hecho,
por ejemplo después de corregirlo.

| Formato | Resultado |
| --- | --- |
| `word` | Word lo más parecido posible al original |
| `word-continuo` | Word con el texto seguido, para reescribirlo |
| `excel` | Una hoja por tabla, con números y fechas para calcular |
| `pdf` | El mismo PDF, o la imagen o el PostScript pasados a PDF, con el texto reconocido, para buscar y copiar |
| `pdfa` | PDF/A-2u, para archivar |

Con `--resaltar-dudas`, Word y Excel marcan en amarillo lo que el OCR leyó con
dudas. No hace falta tener Office.

## Cómo aprende

El núcleo lleva una IA pequeña que corrige los errores del OCR. Viene entrenada
con palabras revisadas a mano de PDF escaneados reales, y sigue aprendiendo de
tus correcciones. Antes de cambiar una palabra mira qué otras lecturas veía posibles
el OCR, si están en el diccionario, qué palabras tiene al lado y si el documento
pone las tildes. Si no lo ve claro no la cambia, la señala para repasarla.

En la aplicación basta con corregir; desde la consola:

1. Analiza un PDF.
2. Copia `documento.json`, corrige en la copia los campos `texto` o `tipo`, y
   deja los `id` como están.
3. `converitor aprender documento.json documento-corregido.json`

También recuerda las zonas que marcas: dónde está cada una, qué es y las líneas de
sus tablas. En los documentos iguales las repite sola, aunque unos sean digitales y
otros escaneados. Para reconocerlos guarda algunas palabras impresas de la página.

Aprende al momento, sin tarjeta gráfica. Lo tuyo se guarda en
`%LOCALAPPDATA%\Converitor\aprendizaje.json` y no sale del equipo. Cuando cambia
una palabra, conserva la lectura original en `texto_ocr`. Nunca cambia una cifra
por parecido: un importe lo tiene que decidir una persona.

Los NIF, los IBAN y las fechas se comprueban aparte. Si no cuadran se prueba con las
otras lecturas del OCR, y solo se corrige con una que cuadre; si no la hay, se señalan.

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
| `ce-entrada` | Pasa imágenes y PostScript a PDF, en memoria. No depende de nada del proyecto |
| `ce-pdf` | Abre el documento, dibuja sus páginas y saca el texto digital |
| `ce-ocr` | Lee el texto de una imagen. Se puede cambiar el motor (`MotorOcr`) |
| `ce-estructura` | Endereza la página y reconoce bloques, tablas, columnas y orden de lectura. Se puede cambiar el detector (`DetectorZonas`) |
| `ce-aprendizaje` | Corrige y aprende, también de las zonas marcadas |
| `ce-nucleo` | Une todo lo anterior |
| `ce-campos` | Detecta formularios y saca datos de zonas marcadas, con plantillas, y los guarda en Excel, CSV o JSON. Solo depende de `ce-modelo` |
| `ce-exportar` | Escribe PDF con texto, PDF/A, Word y Excel |
| `ce-edicion` | Corrige el documento: texto, tipos, zonas, orden y las líneas y celdas de las tablas, con deshacer |
| `ce-app` | La aplicación de ventanas |
| `ce-cli` | El programa de consola |

Las coordenadas van en puntos (1/72 de pulgada) desde la esquina superior
izquierda de la página ya enderezada.

## Pruebas

```
cargo test
cargo test --release -p ce-nucleo -p ce-campos --test pdf_de_prueba -- --ignored
cargo test --release -p ce-exportar --test exportacion -- --ignored
```

La segunda orden pasa los documentos de `pruebas/pdf` y `pruebas/entradas` por el núcleo completo y necesita
haber ejecutado antes `converitor preparar`. Los documentos son inventados. La
lista de 1000 PDF reales y el programa para descargarlos están en
[`corpus`](corpus/README.md).

## Licencia

[MIT](LICENSE), salvo los datos del español de `ce-aprendizaje`: el diccionario es
MPL 1.1, y el vocabulario y las parejas de palabras, CC BY-SA 4.0. Su origen está en
[su licencia](crates/ce-aprendizaje/datos/LICENCIA.md).

## Componentes de terceros

| Componente | Licencia |
| --- | --- |
| [Pdfium](https://pdfium.googlesource.com/pdfium/) | BSD de 3 cláusulas y Apache 2.0 |
| [stet](https://github.com/AndyCappDev/stet), que interpreta PostScript | MIT o Apache 2.0; sus letras, OFL 1.1 |
| [ONNX Runtime](https://github.com/microsoft/onnxruntime) | MIT |
| Modelos de [PaddleOCR](https://github.com/PaddlePaddle/PaddleOCR), convertidos por [oar-ocr](https://github.com/GreatV/oar-ocr) | Apache 2.0 |
| Vocabulario de [wordfreq](https://github.com/rspeer/wordfreq) | [CC BY-SA 4.0](crates/ce-aprendizaje/datos/LICENCIA.md) |
| Diccionario español [RLA-ES](https://github.com/sbosio/rla-es) | [MPL 1.1](crates/ce-aprendizaje/datos/LICENCIA.md) |
| Parejas de palabras contadas en la legislación del [BOE](https://www.boe.es/datosabiertos/) y en [Wikipedia](https://es.wikipedia.org) | [CC BY-SA 4.0](crates/ce-aprendizaje/datos/LICENCIA.md) |
| [Slint](https://slint.dev) | [Royalty-free 2.0](https://slint.dev/terms-and-conditions) |
