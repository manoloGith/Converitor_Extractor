# Índice del proyecto

Un programa para Windows, en local, que lea cualquier PDF en español, entienda
su estructura y lo pase a PDF con texto, Word o Excel sin tener Office. También
extraerá los datos que se le pidan, como el total de una factura.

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

1. **Leer el PDF** (`ce-pdf`). Si trae texto digital correcto se aprovecha, con
   su tipo de letra. Si no lo trae, o sale ilegible, se lee la imagen.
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

Límites conocidos:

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

- **PDF con texto**: la misma imagen con el texto reconocido debajo, para buscar
  y copiar. Formato PDF/A si hace falta archivarlo.
- **Word** (`.docx`): títulos, listas y tablas de verdad, no cuadros de texto
  sueltos. Dos modos: texto continuo para editar o parecido al original.
- **Excel** (`.xlsx`): una hoja por tabla, con números y fechas como tales para
  poder calcular.

Los archivos se escriben directamente, sin Office. Se comprobará que Word, Excel
y LibreOffice los abren sin avisos.

## 3. Extraer campos

Lo hace `ce-campos`.

1. **Marcar.** Se dibujan recuadros sobre un PDF de muestra. De cada uno se
   propone el nombre, por la etiqueta de al lado, y el tipo de dato.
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
- No interpreta casillas marcadas, firmas ni escritura a mano.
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
