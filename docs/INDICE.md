# Índice del proyecto

Un programa para Windows, en local, que lea cualquier PDF en español, entienda
su estructura y lo pase a PDF con texto, Word o Excel sin tener Office. También
extraerá los datos que se le pidan, como el total de una factura.

Se hace por pasos. Cada uno deja librerías que se pueden usar en otros proyectos
y no hace falta terminar todos para empezar a usarlo.

| Paso | Resultado | Estado |
| --- | --- | --- |
| 1 | Núcleo: OCR, estructura y aprendizaje | Hecho |
| 2 | Exportar a PDF con texto, Word y Excel | Pendiente |
| 3 | Extraer campos | Pendiente |
| 4 | Aplicación de ventanas con Slint | Pendiente |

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

- Plantillas por tipo de documento, con campos como fecha, NIF, total o número
  de factura.
- Cada campo se busca por su etiqueta y su posición, y se valida: la letra del
  NIF, la suma de los importes, el formato de la fecha.
- Aprende dónde está cada campo a partir de unos pocos ejemplos corregidos.
- Resultado en Excel, CSV o JSON, uno por documento o todos juntos.

## 4. Aplicación

- Slint, con el estilo de FineReader: páginas a la izquierda, imagen original en
  el centro y resultado a la derecha.
- Dibujar, mover y cambiar el tipo de los bloques con el ratón.
- Repaso rápido de las palabras dudosas junto a su imagen. Cada corrección
  enseña a la IA.
- Procesar carpetas enteras.
- Instalador de Windows con los modelos incluidos, para usarlo sin internet.

## Cómo se comprueba

- `pruebas/pdf`: documentos propios con el resultado conocido, en versión
  digital, bien escaneada y mal escaneada. Se pasan en cada cambio, en Windows y
  en Linux.
- `corpus`: 1000 PDF reales en español. La quinta parte está reservada para
  medir y nunca se usa para entrenar ni ajustar.
