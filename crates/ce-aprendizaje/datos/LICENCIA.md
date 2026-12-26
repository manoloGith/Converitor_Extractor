# Origen de los datos

- `vocabulario.txt`: 66.791 palabras en español con su frecuencia de uso, sacadas
  de la lista `large_es` de [wordfreq](https://github.com/rspeer/wordfreq) 3.1.1,
  de Robyn Speer. Se han quitado las palabras raras y las que llevan cifras o
  signos. Los datos de wordfreq, y por tanto este archivo, se distribuyen con
  licencia [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/deed.es).
- `diccionario.fst`: las 660.186 formas (plurales, conjugaciones…) que admite el
  diccionario español `es_ES` de [RLA-ES](https://github.com/sbosio/rla-es), el que
  usa LibreOffice, en un autómata de la librería `fst`. RLA-ES se distribuye con tres
  licencias a elegir (GPL 3, LGPL 3 o MPL 1.1, o posteriores). Aquí se usa la
  [MPL 1.1](https://www.mozilla.org/MPL/1.1/), que permite incluirlo en un programa con
  otra licencia; este archivo sigue siendo MPL. Su código fuente son
  [`es_ES.dic` y `es_ES.aff`](https://github.com/LibreOffice/dictionaries/tree/master/es),
  sin más cambios que desplegar las formas y pasarlas a minúsculas.
- `parejas.bin`: con qué fuerza se atraen 720.000 parejas de palabras seguidas. Son
  solo cuentas; no se guarda ningún texto. Se han contado en:
  - la legislación consolidada del [BOE](https://www.boe.es/datosabiertos/). Fuente de
    los datos: Agencia Estatal Boletín Oficial del Estado;
  - artículos de [Wikipedia en español](https://es.wikipedia.org) (noviembre de 2023),
    de sus autores, con licencia
    [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/deed.es). Por eso
    este archivo se distribuye con la misma.

  Cada pareja vale `ln(p(a b) / (p(a)·p(b)))`. Las del BOE cuentan el doble, y se
  quitan las vistas menos de seis veces.
- `base.json`: confusiones de letras y pesos entrenados en este proyecto. No
  contiene palabras ni textos de los documentos usados.
