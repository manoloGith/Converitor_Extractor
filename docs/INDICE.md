# Índice del proyecto

Un programa para Windows, en local, que lea cualquier PDF, imagen o PostScript en
español, entienda su estructura y lo pase a PDF con texto, Word o Excel sin tener
Office. También extraerá los datos que se le pidan, como el total de una factura.

Se hace por pasos. Cada uno deja librerías que se pueden usar en otros proyectos
y no hace falta terminar todos para empezar a usarlo.

| Paso | Resultado | Estado |
| --- | --- | --- |
| 1 | Núcleo: OCR, estructura y aprendizaje | Hecho |
| 2 | Exportar a PDF con texto, Word y Excel | Hecho |
| 3 | Extraer campos | Hecho |
| 4 | Aplicación de ventanas con Slint | Hecho |

## 1. Núcleo

De un PDF saca un documento con todos sus elementos. Es la base de lo demás: los
pasos siguientes solo leen ese documento.

1. **Leer el documento** (`ce-pdf`). Las imágenes y el PostScript se pasan antes a
   PDF en memoria (`ce-entrada`), y desde ahí todo funciona igual: ver, corregir,
   sacar campos y exportar. Si trae texto digital correcto se aprovecha, con su tipo
   de letra. Si no lo trae, o sale ilegible, se lee la imagen.
2. **Preparar la página** (`ce-estructura`). Corrige giros de 90° y 180° y
   endereza las torcidas.
3. **Leer el texto** (`ce-ocr`). Modelos PP-OCRv6 pequeños, solo con la CPU.
4. **Reconocer la estructura** (`ce-estructura`). Títulos con nivel, párrafos,
   listas, tablas con y sin bordes, celdas unidas, imágenes, leyendas, sellos,
   fórmulas, encabezados, pies, notas, números de página, columnas y orden de
   lectura.
5. **Corregir y aprender** (`ce-aprendizaje`). Una IA pequeña corrige lecturas
   dudosas y aprende de cada corrección.
6. **Guardar** (`ce-modelo`). Un formato JSON propio, con versión.

El PostScript lo interpreta `stet`, escrito en Rust y con licencia MIT. Se descartó
Ghostscript porque su licencia, AGPL, condicionaría cómo se reparte el programa. Un
PostScript es un programa, así que se ejecuta sin acceso a los archivos del equipo y
con un tope de memoria y de 90 segundos.

Límites conocidos:

- No abre fotos HEIC ni AVIF, ni TIFF con el JPEG antiguo (el de antes de 1995).
- Un PostScript con errores no se abre a medias: se rechaza y se dice el motivo.
- En una captura de pantalla muy larga, de más de unos 4000 píxeles, la letra se
  reduce y se lee peor.
- La escritura a mano no se lee bien. Los modelos son para texto impreso.
- Las fórmulas se localizan, pero no se convierten a notación matemática.
- Las tablas sin bordes muy apretadas pueden juntar columnas.
- El texto vertical de los márgenes puede salir cortado.
- En páginas bilingües puede «corregir» al español alguna palabra. Se evita con
  `--sin-corregir`.

Medido con 199 páginas de PDF reservados (unas 37.000 palabras): en una muestra
de 400 palabras al azar, el OCR lee bien cerca del 97 %. Los fallos son sobre
todo firmas, texto del revés y escaneados muy malos. La IA cambia 196 palabras:
arregla unas 170 y estropea 3; en el resto la lectura ya era inservible.

## 2. Exportar

Todo está en `ce-exportar`. Los archivos se escriben directamente, sin Office.

- **PDF con texto**: el PDF original sin cambios a la vista, con el texto
  reconocido encima e invisible, para buscar y copiar. Si traía un OCR anterior,
  lo sustituye.
- **PDF/A-2u**: para archivar. Lleva la imagen de cada página ya enderezada y su
  texto.
- **Word parecido** (`.docx`): párrafos, títulos, listas, tablas y columnas de
  verdad, cada uno donde estaba, con su tamaño de letra, negrita, cursiva, color
  y líneas. Los sellos, firmas y dibujos van como imagen. Solo usa cuadros de
  texto cuando no hay otra forma de respetar el sitio: carteles, bloques
  superpuestos y páginas llenas hasta el borde.
- **Word continuo**: el texto seguido, sin las páginas del original, para
  reescribirlo.
- **Excel** (`.xlsx`): una hoja por tabla, con números y fechas como tales. Los
  códigos y teléfonos se quedan como texto.

Medido con LibreOffice, porque no hay Word en el equipo de pruebas, y con las
primeras páginas de cada documento (de una a tres):

| Documentos | Mismas páginas que el original | Palabras a menos de unos 2 mm de su sitio |
| --- | --- | --- |
| 12 propios | 12 | 95 % |
| 148 reales, usados para ajustar | 147 | 72 % |
| 62 reales, no usados para ajustar | 61 | 76 % |

El PDF con texto se ve igual que el original en los 222. Los Word cumplen el
esquema oficial del formato y los PDF/A (52 comprobados), la norma según
veraPDF.

No lleva un modelo de IA propio: el de estructura del núcleo ya sitúa bien los
objetos, y lo que fallaba era cómo se escribían en Word.

Límites conocidos:

- En un escaneado, la letra es la más parecida entre Arial, Times New Roman y
  Calibri.
- Una tabla escaneada muy apretada puede salir con filas o columnas de más, y
  alguna negrita puede sobrar.
- La letra manuscrita y el texto vertical van como imagen.
- Una página de más de 56 cm se reduce, porque Word no las admite mayores.

## 3. Extraer campos

Lo hace `ce-campos` con lo que encuentra el núcleo al analizar cada página: campos
rellenables, casillas y huecos (`Pagina::controles`).

1. **Marcar.** Los campos de un formulario se detectan solos y en cualquier
   documento se pueden dibujar recuadros. De cada uno se propone el nombre, por la
   etiqueta de al lado, y el tipo de dato. Una plantilla puede mezclar unos y otros.
   - Rellenables: el valor se toma del propio PDF, sin leer la imagen.
   - Impresos y escaneados: casillas marcadas o no, líneas y recuadros para
     escribir, celdas con su nombre y textos como «Nombre: Ana».
2. **Guardar la plantilla.** Un JSON con los recuadros y palabras impresas de la
   muestra, que sirven de referencia.
3. **Recolocar.** En otro documento igual, los recuadros se ajustan aunque la
   página esté desplazada, torcida o a otra escala. Si el dato ha bajado porque la
   tabla de encima tiene más filas, se sigue a su etiqueta.
4. **Leer.** Texto digital u OCR. Lo vacío, ilegible o no válido se vuelve a leer
   en la imagen.
5. **Comprobar.** Letra del NIF, control del IBAN, fechas que existen e importes.
   Lo que no cuadra se marca para revisarlo, con el motivo.
6. **Guardar.** Excel, CSV o JSON, un documento por fila.

Límites conocidos:

- El tipo NIF y la forma de los teléfonos son los de España. Para documentos de
  otros países se usa el tipo texto.
- No interpreta firmas ni escritura a mano.
- En los formularios impresos no detecta las casillas redondas, ni los huecos sin un
  texto al lado o centrado debajo. Se cubren con un recuadro.
- En las hojas de datos, como un informe de laboratorio, también propone campos,
  porque tienen la misma forma que un formulario.
- Los campos de texto no se pueden comprobar: si el OCR pierde una tilde en un
  escaneado malo, no avisa.

Medido con 36 facturas inventadas (digitales, bien escaneadas y mal escaneadas;
movidas, torcidas y con distinto número de filas): salen bien 249 de 252 datos y
los otros 3 solo pierden una tilde. La primera pasada, antes de arreglar un fallo
con las tablas cortas que descubrieron estas mismas facturas, dio 246. Con 44 páginas
reales vueltas a escanear de forma simulada, reconoce el impreso en las 42 que
tienen texto suficiente y no confunde ninguna con otra.

## 4. Aplicación

Lo hacen `ce-app`, la ventana, y `ce-edicion`, las correcciones.

- Páginas a la izquierda, imagen original en el centro y resultado a la derecha,
  como en FineReader.
- Se reconoce página a página: cada una se puede corregir mientras se leen las
  demás, y al detener no se pierde lo hecho.
- Los bloques se dibujan, se mueven y cambian de tipo con el ratón. La zona nueva
  se vuelve a leer. En las tablas se dividen, unen y borran filas y columnas.
- Repaso de las palabras dudosas junto a su imagen. La IA aprende al cerrar el
  documento o al abrir otro.
- Al reconocer un formulario, sus campos aparecen solos. «Detectar formulario» los
  añade a los recuadros dibujados sin cambiar estos.
- Los recuadros de campos se guardan como plantilla y se colocan solos en los
  documentos que se parecen a la muestra.
- Carpetas enteras, con sus subcarpetas. Nunca pisa un archivo que ya exista.
- El trabajo se puede guardar en un proyecto (`.converitor`) para seguir otro día.
- Programa portable, con los modelos incluidos: no usa internet.

La ventana se dibuja con la CPU, así que funciona sin tarjeta gráfica y por
escritorio remoto. El reconocimiento va en un solo hilo de trabajo, con los
núcleos que se elijan en «Ajustes», y tras un minuto sin usarse suelta la memoria
de los modelos.

Límites conocidos:

- El programa no está firmado: Windows avisa la primera vez que se abre.
- Las carpetas se saltan los PDF con contraseña. Hay que abrirlos uno a uno.
- Al exportar solo entran las páginas reconocidas, salvo en PDF, que las lleva
  todas.

## Cómo se comprueba

- `pruebas/pdf`: documentos propios con el resultado conocido, en versión
  digital, bien escaneada y mal escaneada. Se pasan en cada cambio, en Windows y
  en Linux.
- `corpus`: 1000 PDF reales en español. La quinta parte está reservada para
  medir y nunca se usa para entrenar ni ajustar.
