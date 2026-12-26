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
   Los renglones dudosos los repasa otro modelo de 13 MB que conoce la letra
   manuscrita, salvo con consumo ligero o mínimo. Nunca cambia unas cifras.
4. **Reconocer la estructura** (`ce-estructura`). Títulos con nivel, párrafos,
   listas, tablas con y sin bordes, celdas unidas, imágenes, leyendas, sellos,
   fórmulas, encabezados, pies, notas, números de página, columnas y orden de
   lectura. En las páginas escaneadas, una IA pequeña busca los títulos que se
   le han pasado al modelo y quita los falsos, por el grosor, el tamaño, el
   sitio y las palabras.
   Otra se ocupa de los formularios con texto, y se explica más abajo.
5. **Buscar casillas y firmas** (`ce-estructura`). Casillas cuadradas y redondas,
   marcadas o no, y firmas, con una IA de 100 árboles de decisión que ocupa 25 KB.
   Dice dónde hay una firma, no de quién es.
6. **Corregir y aprender** (`ce-aprendizaje`). Una IA pequeña corrige lecturas
   dudosas y aprende de cada corrección. Señala lo que conviene repasar: cada
   palabra vale lo que su letra menos segura, y menos si no la conoce. También
   guarda las zonas y las líneas de tabla que marca una persona, y las repite en
   las páginas iguales: las reconoce por sus palabras impresas y su sitio, sin
   volver a usar el OCR.
7. **Guardar** (`ce-modelo`). Un formato JSON propio, con versión.

Palabras dudosas, revisando a mano unas 1.000 de la primera página de 149 PDF:

| Documentos | Errores que quedan señalados | Texto que hay que repasar |
| --- | --- | --- |
| 89 reales, usados para ajustar | 87 % (antes, 56 %) | 5 % (antes, 2 %) |
| 60 reales, no usados para ajustar | 67 % (antes, 26 %) | 3 % (antes, 0,4 %) |

Lo que se escapa son sobre todo confusiones de una letra que el OCR lee convencido:
«l» por «I», o «136» por «I36».

**Letras cambiadas.** El OCR da, de cada palabra dudosa, hasta ocho lecturas posibles.
La IA elige entre ellas, o la deja como está, con 16 señales: cuánto las prefiere el
OCR, si están en el diccionario, lo corrientes que son, cómo encajan con la palabra de
antes y la de después, y si el documento pone las tildes. Solo cambia la palabra con un
70 % de seguridad o más. Si se queda cerca, la señala.

| Palabras | | Arregla | Estropea | Cambia mal por mal |
| --- | --- | --- | --- | --- |
| 117.839 de páginas inventadas, 2.261 mal leídas | Antes | 985 | 126 | 53 |
| | Ahora | 1.348 | 39 | 39 |
| 840 difíciles de 300 PDF reales, 337 mal leídas | Ahora | 249 | 19 | 9 |

Se mide por partes: cada página, con lo aprendido de las otras. Las 840 se eligieron
entre las que alguna versión cambiaba o dudaba, y se miraron en la imagen. De otras 264
que el OCR no daba por seguras y que el programa ni cambia ni señala, ninguna tenía una
letra mal; dos estaban pegadas a otra.

No hace falta más tiempo ni más memoria: en 9 páginas reales, 53 segundos con esto y sin esto.

**NIF, IBAN y fechas** (`ce-campos`). Se comprueban al leer el documento. Si cuadran, su
confianza sube. Si no, se prueba con las otras lecturas del OCR y con las letras que se
confunden con cifras («O» por «0»), y se corrige solo si el resultado cuadra. Si no hay
manera, se señalan.

El PostScript lo interpreta `stet`, escrito en Rust y con licencia MIT. Se descartó
Ghostscript porque su licencia, AGPL, condicionaría cómo se reparte el programa. Un
PostScript es un programa, así que se ejecuta sin acceso a los archivos del equipo y
con un tope de memoria y de 90 segundos.

Límites conocidos:

- No abre fotos HEIC ni AVIF, ni TIFF con el JPEG antiguo (el de antes de 1995).
- Un PostScript con errores no se abre a medias: se rechaza y se dice el motivo.
- En una captura de pantalla muy larga, de más de unos 4000 píxeles, la letra se
  reduce y se lee peor.
- La letra manuscrita clara se lee bien, y la cursiva o rápida, con muchos fallos.
  Siempre conviene revisarla.
- Alguna firma se escapa y a veces un sello o un dibujo se toma por una.
- Las letras cambiadas solo se corrigen en español. Los apellidos y las palabras de otros
  idiomas metidas en un texto en español se señalan a menudo sin estar mal.
- Las fórmulas se localizan, pero no se convierten a notación matemática.
- Las tablas muy apretadas todavía pueden juntar columnas o renglones, sobre
  todo las que no tienen bordes.
- En organigramas, membretes y carteles, la IA todavía toma por títulos textos
  cortos que no lo son.
- El texto vertical de los márgenes puede salir cortado.
- En páginas bilingües puede «corregir» al español alguna palabra. Se evita con
  `--sin-corregir`.

Medido con 199 páginas de PDF reservados (unas 37.000 palabras): en una muestra
de 400 palabras al azar, el OCR lee bien cerca del 97 %. Los fallos son sobre
todo firmas, texto del revés y escaneados muy malos. La primera IA cambiaba 196 palabras:
arreglaba unas 170 y estropeaba 3; en el resto la lectura ya era inservible.

Las firmas se miden con una página de cada uno de 240 documentos no usados para entrenar,
revisadas a ojo. De las que se cuentan, en 89 firmadas encuentra firma en 79 (antes, 76) y
en 124 sin firmar se equivoca en 12 (antes, 26). Casi todo lo que queda son sellos,
esquemas y dibujos de línea. En una hoja de respuestas real, con 306 círculos, salen bien
las 40 respuestas.

En 48 renglones manuscritos de tres documentos reales falla el 11 % de las letras. El
repaso baja los fallos muy poco en la letra manuscrita (del 11,4 % al 11,0 %); ayuda más
con renglones impresos tapados por un sello o mal escaneados. También se probó un modelo
en español de 246 MB, 20 veces más lento: fallaba tres veces más y se descartó.

La estructura se mide con 100 páginas escaneadas y revisadas a mano: 60 se usan
para ajustar y 40 solo para medir. «Antes» es sin el repaso de títulos ni las
mejoras de tablas escaneadas.

| | Antes, 100 páginas | Ahora, 100 páginas | Antes, 40 de medir | Ahora, 40 de medir |
| --- | ---: | ---: | ---: | ---: |
| Títulos encontrados | 76 % | 88 % | 76 % | 85 % |
| Títulos de más | 5 % | 6 % | 9 % | 13 % |
| Celdas de tabla bien | 94 % | 98 % | 98 % | 98 % |
| Columnas de texto bien | 92 % | 92 % | 86 % | 86 % |

En tablas, la mejora sale de las páginas usadas para ajustar; en las 40 de medir
no hay ganancia y sale perfecta una tabla menos (28 de 36, antes 29). En otras 80 páginas con tablas, no usadas para ajustar y
comparadas a ojo, cambian 20: unas 9 mejoran claramente, 1 empeora un poco y el
resto apenas se nota.

Los títulos se miden además en otras 50 páginas reservadas, de documentos
distintos: encuentra 77 de 87 y sobran 17 de los 93 que marca, 8 de ellos en un
solo organigrama. La versión anterior de la IA encontraba 76 y le sobraban 22.

**Prueba con todos los cambios juntos.** Las cifras de arriba se midieron según se hacía cada
cambio. Con todos a la vez, y el repaso de renglones dudosos incluido, las mismas 100 páginas dan:
títulos encontrados, 87 %; títulos de más, 6 %; celdas bien, 98 %; columnas bien, 92 %. En las otras
50, encuentra 77 de 87 títulos y sobran 19 de 98.

En la muestra de 30 PDF reales (108 páginas), comparada con la versión anterior a las palabras
dudosas, los títulos por IA, el manuscrito, las firmas y los formularios con texto:

| | Antes | Ahora |
| --- | ---: | ---: |
| Palabras leídas | 33.221 | 33.790 |
| Word con las mismas páginas que el original | 30 de 30 | 30 de 30 |
| Palabras del Word a menos de unos 2 mm de su sitio | 71 % | 74 % |
| Tiempo en 8 de los documentos (21 páginas) | 76 s | 89 s |
| Memoria máxima en esos 8 | 939 MB | 1.034 MB |

### Formularios con texto

En un formulario relleno, impreso y escaneado se mezclan recuadros, etiquetas
pequeñas, datos y párrafos. Para leerlo entero:

1. **Repaso de olvidos.** Se busca tinta con forma de letra que el OCR no ha leído
   y se lee aparte. Lo leído con muy poca seguridad se vuelve a leer igual.
2. **Etiqueta y dato.** Si están tan juntos que se pisan, se separan.
3. **Qué va junto.** Una IA pequeña decide si dos trozos de texto vecinos son del
   mismo párrafo o recuadro, y otra, si una zona tomada por imagen es en realidad
   texto. Los recuadros sueltos no se confunden con una tabla.
4. **Orden.** Los recuadros se leen por filas, de izquierda a derecha.

Las dos IA son 150 árboles de decisión cada una, 104 KB en total dentro del programa.
Se entrenaron con 700 formularios inventados, impresos y escaneados de forma
simulada, y con 172 zonas de PDF reales clasificadas a ojo. Solo ven medidas, como
distancias y tamaños: no contienen texto de ningún documento.

| En páginas que no habían visto | Aciertos |
| --- | --- |
| Si dos trozos van juntos | 99 % |
| Si una zona es texto o imagen | 95 % |
| Lo mismo, solo en las zonas de PDF reales | 92 % |

Con un impreso real de siete páginas, relleno con datos inventados y no usado al
entrenar, llegan al Word entre el 99 y el 100 % de los datos, según la calidad del
escaneado; antes, entre el 75 y el 93 %. En 80 PDF reservados se lee un 3 % más de
texto y el análisis tarda un 7 % más.

Límites conocidos:

- De las zonas de texto que en PDF reales se toman por imagen, recupera más o menos
  la mitad. En la duda la deja como imagen.
- Un dato escrito sobre una línea de puntos puede salir con puntos o cifras de más.
- Una etiqueta muy pegada al dato puede quitarle una tilde.

Se puede volver a entrenar:

```
python herramientas/entrenar/inventar_formularios.py CARPETA
converitor ejemplos CARPETA/0000.pdf CARPETA/0000.ejemplos    (con cada PDF)
python herramientas/entrenar/entrenar_formularios.py CARPETA --guardar
```

## 2. Exportar

Todo está en `ce-exportar`. Los archivos se escriben directamente, sin Office.

- **PDF con texto**: el PDF original sin cambios a la vista, con el texto
  reconocido encima e invisible, para buscar y copiar. Si traía un OCR anterior,
  lo sustituye.
- **PDF/A-2u**: para archivar. Lleva la imagen de cada página ya enderezada y su
  texto.
- **Word parecido** (`.docx`): párrafos, títulos, listas, tablas y columnas de
  verdad, cada uno donde estaba, con su tamaño de letra, negrita, cursiva, color
  y líneas. Los sellos, firmas y dibujos van como imagen. El texto va en párrafos
  seguidos, y solo usa cuadros de texto donde de verdad hacen falta, como en un
  cartel. Eso lo decide una IA pequeña, explicada más abajo.
- **Word continuo**: el texto seguido, sin las páginas del original, para
  reescribirlo.
- **Excel** (`.xlsx`): una hoja por tabla, con números y fechas como tales. Los
  códigos y teléfonos se quedan como texto.

Medido con LibreOffice, porque no hay Word en el equipo de pruebas, y con las
primeras páginas de cada documento (de una a tres):

| Documentos | Mismas páginas que el original | Palabras a menos de unos 2 mm de su sitio | Texto en cuadros |
| --- | --- | --- | --- |
| 12 propios | 12 | 92 % | 0 % |
| 180 reales, sin usarlos al entrenar | 175 | 72 % | 6 % |
| Los mismos 180, antes de esta IA | 178 | 74 % | 32 % |

En esos 180, los saltos de línea escritos dentro de los párrafos bajan de 773 a
152. A cambio, 5 documentos ocupan una página de más; antes eran 2.

El PDF con texto se ve igual que el original en los 222 documentos comprobados.
Los Word cumplen el esquema oficial del formato y los PDF/A (52 comprobados), la
norma según veraPDF.

### La IA que decide la estructura del Word

Al exportar, cada página se escribe de prueba de varias formas: todo seguido, con
algunos bloques en cuadros de texto o con los huecos más apretados. Cada prueba se
compara con la página original, y el modelo calcula cuánto se parecerá al abrirla.
Gana la que más se parece, pero usar cuadros resta puntos.

- Son 150 árboles de decisión, 66 KB dentro del programa. No se nota en el tiempo
  ni en la memoria: 60 documentos tardan lo mismo que antes.
- Se entrenó con el corpus de 1000 PDF: la primera página y una del medio de cada
  uno, 1709 páginas escritas de 12.639 formas, abiertas con LibreOffice y
  comparadas con el original.
- Solo ve medidas de la página, como el número de bloques o la altura a la que
  acaba. El modelo no contiene texto de los documentos.
- El modelo incluido usa los 1000. Las cifras de la tabla siguiente son de
  documentos que no había visto: se entrena cinco veces, apartando cada vez una
  quinta parte.

| Forma de montar la página | Parecido (de 0 a 1) | Páginas descolocadas | Texto en cuadros |
| --- | --- | --- | --- |
| Todo seguido | 0,67 | 75 | 0 % |
| La que elige el modelo | 0,69 | 40 | 3 % |
| Todo en cuadros | 0,73 | 12 | 100 % |

No aprende sola mientras se usa el programa: para eso habría que decirle cómo
debía quedar cada página. Se puede volver a entrenar con otros PDF:

```
python herramientas/entrenar/medir.py lista.txt medidas
python herramientas/entrenar/entrenar.py medidas --guardar crates/ce-exportar/src/word/modelo.txt
```

Límites conocidos:

- En un escaneado, la letra es la más parecida entre Arial, Times New Roman y
  Calibri.
- Una tabla escaneada muy apretada puede salir con filas o columnas de más, y
  alguna negrita puede sobrar.
- La letra manuscrita y el texto vertical van como imagen.
- Portadas, carteles y formularios muy apretados pueden descolocarse o pasar a
  otra página.
- Está medido con LibreOffice; Word puede partir algún renglón de otra forma.
- Una página de más de 56 cm se reduce, porque Word no las admite mayores.

## 3. Extraer campos

Lo hace `ce-campos` con lo que encuentra el núcleo al analizar cada página: campos
rellenables, casillas y huecos (`Pagina::controles`).

1. **Marcar.** Los campos de un formulario se detectan solos y en cualquier
   documento se pueden dibujar recuadros. De cada uno se propone el nombre, por la
   etiqueta de al lado, y el tipo de dato. Una plantilla puede mezclar unos y otros.
   - Rellenables: el valor se toma del propio PDF, sin leer la imagen.
   - Impresos y escaneados: casillas marcadas o no, hojas de respuestas, firmas, líneas y recuadros para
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
- De las firmas solo dice si están. Lo escrito a mano puede salir mal: revísalo.
- Las casillas redondas se detectan si hay al menos dos iguales y alineadas.
- En los formularios impresos no detecta los huecos sin un
  texto al lado o centrado debajo. Se cubren con un recuadro.
- En las hojas de datos, como un informe de laboratorio, también propone campos,
  porque tienen la misma forma que un formulario.
- Los campos de texto no se pueden comprobar: si el OCR pierde una tilde en un
  escaneado malo, no avisa.

Medido con 36 facturas inventadas (digitales, bien escaneadas y mal escaneadas;
movidas, torcidas y con distinto número de filas): salen bien 250 de 252 datos y
los otros 2 pierden una tilde o juntan dos columnas de la cabecera de una tabla. La primera pasada, antes de arreglar un fallo
con las tablas cortas que descubrieron estas mismas facturas, dio 246. Con 44 páginas
reales vueltas a escanear de forma simulada, reconoce el impreso en las 42 que
tienen texto suficiente y no confunde ninguna con otra.

## 4. Aplicación

Lo hacen `ce-app`, la ventana, y `ce-edicion`, las correcciones.

- Páginas a la izquierda, imagen original en el centro y resultado a la derecha,
  como en FineReader.
- Se reconoce página a página: cada una se puede corregir mientras se leen las
  demás, y al detener no se pierde lo hecho.
- Los bloques se dibujan, se mueven y cambian de tipo con el ratón. Un área se
  puede leer como texto con sus títulos, imagen, tabla, formulario u otro tipo.
- Las líneas de las tablas se ven sobre la página: un clic traza una entera y
  arrastrando, solo un tramo. Se mueven, se quitan, y las celdas se combinan y se
  separan. Si una línea nueva corta una palabra, se releen solo esas celdas.
- Repaso de las palabras dudosas junto a su imagen. La IA aprende al cerrar el
  documento, al abrir otro o al reconocer más páginas.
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
- Las zonas aprendidas solo se repiten en páginas con el mismo impreso, y hacen
  falta al menos ocho palabras en común.
- Al estirar una tabla o leerla otra vez como «Tabla» se buscan sus líneas de nuevo y
  se pierden las dibujadas. Para conservarlas está «Volver a leer la tabla».

## Cómo se comprueba

- `pruebas/pdf`: documentos propios con el resultado conocido, en versión
  digital, bien escaneada y mal escaneada. Se pasan en cada cambio, en Windows y
  en Linux.
- `corpus`: 1000 PDF reales en español. La quinta parte está reservada para
  medir y no se usa para entrenar ni ajustar, salvo en el modelo que decide la
  estructura del Word y en la corrección de letras, que usa 300 PDF tomados al azar.
  Los dos se miden por partes, como se explica en su apartado.
- `corpus/estructura.json`: las 100 páginas revisadas a mano. El ejemplo
  `estructura` de `ce-nucleo` las analiza y `herramientas/medir_estructura.py`
  compara. `herramientas/entrenar/titulos.py` entrena la IA de los títulos.
