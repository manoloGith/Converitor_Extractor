//! Detecta los campos de un formulario sin que nadie los marque.
//!
//! Sirve para los rellenables, cuyos campos vienen en el propio PDF, y para los
//! impresos o escaneados, donde se deducen de las casillas, las líneas y los
//! recuadros para escribir, las celdas y los textos del tipo «Nombre:».

use crate::extraer::dentro;
use crate::plantilla::{etiqueta_de_casilla, firma_en, nombre_de, tipo_de};
use crate::texto::{Ficha, clave, fichas, mismo_renglon, renglones};
use crate::{Campo, Plantilla, Registro, TipoCampo, elegir, leer, sugerir};
use ce_modelo::{Bloque, Celda, Control, Documento, Pagina, Rect, Tabla, TipoBloque, TipoControl};

/// Resultado de [`detectar_formulario`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Formulario {
    /// En orden de lectura y sin nombres repetidos.
    pub campos: Vec<Campo>,
    /// Es claramente un formulario, no un documento con algún «Fecha:» suelto.
    pub seguro: bool,
}

/// Busca los campos de un formulario. Se pueden combinar con recuadros
/// dibujados a mano en la misma [`Plantilla`].
pub fn detectar_formulario(doc: &Documento) -> Formulario {
    let mut campos: Vec<Campo> = Vec::new();
    let mut puntos = 0;
    for p in doc.paginas.iter().filter(|p| p.error.is_none()) {
        let fichas = fichas(p);
        let mut de_pagina = rellenables(doc, p, &fichas);
        // Con uno solo ya es un formulario; los demás indicios tienen que acumularse.
        puntos += 4 * de_pagina.len();
        for (c, peso) in impresos(doc, p, &fichas).into_iter().chain(en_tablas(doc, p)).chain(en_texto(doc, p)) {
            let pisa = |o: &Campo| o.zona.interseccion(&c.zona) > 0.3 * o.zona.area().min(c.zona.area());
            // El sitio que queda entre un nombre y su campo rellenable no es otro campo.
            let suyo = |o: &Campo| o.control.is_some() && clave(&o.nombre) == clave(&c.nombre) && mismo_renglon(&o.zona, &c.zona);
            if !de_pagina.iter().any(|o| pisa(o) || suyo(o)) {
                puntos += peso;
                de_pagina.push(c);
            }
        }
        firmas(p, &mut de_pagina);
        de_pagina.sort_by(|a, b| a.zona.centro().1.total_cmp(&b.zona.centro().1));
        // Los de un mismo renglón, de izquierda a derecha.
        let mut i = 0;
        while i < de_pagina.len() {
            let guia = de_pagina[i].zona;
            let n = de_pagina[i..].iter().take_while(|c| (c.zona.centro().1 - guia.centro().1).abs() < 0.5 * guia.alto.min(20.0)).count();
            de_pagina[i..i + n].sort_by(|a, b| a.zona.x.total_cmp(&b.zona.x));
            i += n;
        }
        campos.extend(de_pagina);
    }
    sin_repetir(&mut campos);
    Formulario { campos, seguro: puntos >= 4 }
}

/// Une cada firma a su «Firma:» y añade las que no tienen ninguno al lado.
fn firmas(p: &Pagina, campos: &mut Vec<Campo>) {
    let mut sueltas: Vec<&Control> = p.controles.iter().filter(|c| c.tipo == TipoControl::Firma).collect();
    let de_firma = |c: &&mut Campo| c.tipo == TipoCampo::Firma;
    for campo in campos.iter_mut().filter(de_firma) {
        if let Some(suya) = firma_en(p, &campo.zona) {
            sueltas.retain(|c| c.caja != suya.caja);
        }
    }
    for campo in campos.iter_mut().filter(de_firma).filter(|c| firma_en(p, &c.zona).is_none()) {
        // «Firma:» con el sitio para firmar debajo o encima.
        let cerca = campo.zona.ampliar(35.0);
        let distancia = |c: &Control| (c.caja.centro().0 - campo.zona.x).hypot(c.caja.centro().1 - campo.zona.centro().1);
        let suya = (0..sueltas.len()).filter(|&i| cerca.interseccion(&sueltas[i].caja) > 0.0).min_by(|&a, &b| distancia(sueltas[a]).total_cmp(&distancia(sueltas[b])));
        if let Some(i) = suya {
            campo.zona = sueltas.remove(i).caja.ampliar(4.0);
        }
    }
    campos.extend(sueltas.into_iter().map(|c| Campo::nuevo("Firma", TipoCampo::Firma, p.numero, c.caja.ampliar(4.0))));
}

/// Saca los datos de un formulario sin plantilla. `None` si no lo parece.
pub fn extraer_formulario(
    doc: &Documento,
    releer: &mut dyn FnMut(&Pagina, Rect) -> Option<Vec<ce_modelo::Linea>>,
) -> Option<Registro> {
    let f = detectar_formulario(doc);
    f.seguro.then(|| Registro { plantilla: String::new(), ..Plantilla::crear("", doc, f.campos).extraer_con(doc, releer) })
}

/// Saca los datos con la plantilla que más se parece. Si no se parece ninguna, o no
/// hay, con los campos del formulario. Vacío si tampoco es un formulario.
///
/// Con `varios`, el PDF contiene varios documentos iguales seguidos.
pub fn extraer_automatico(
    plantillas: &[Plantilla],
    doc: &Documento,
    varios: bool,
    releer: &mut dyn FnMut(&Pagina, Rect) -> Option<Vec<ce_modelo::Linea>>,
) -> Vec<Registro> {
    match elegir(plantillas, doc) {
        Some((p, _)) if varios => p.extraer_varios(doc, releer),
        Some((p, _)) => vec![p.extraer_con(doc, releer)],
        None => extraer_formulario(doc, releer).into_iter().collect(),
    }
}

fn sin_repetir(campos: &mut [Campo]) {
    for i in 0..campos.len() {
        let base = campos[i].nombre.clone();
        let mut n = 2;
        while campos[..i].iter().any(|c| c.nombre.eq_ignore_ascii_case(&campos[i].nombre)) {
            campos[i].nombre = format!("{base} {n}");
            n += 1;
        }
    }
}

/// Crea un campo de texto con su etiqueta y el tipo que corresponda.
fn de_texto(doc: &Documento, pagina: u32, zona: Rect) -> Campo {
    let mut campo = sugerir(doc, pagina, zona);
    if matches!(campo.tipo, TipoCampo::Casilla | TipoCampo::Tabla | TipoCampo::Firma) {
        campo.tipo = TipoCampo::Texto;
    }
    let texto = leer(doc, &campo).texto;
    por_la_etiqueta(&mut campo, &texto);
    campo
}

/// En un hueco vacío, el tipo solo se puede saber por el nombre.
fn por_la_etiqueta(campo: &mut Campo, texto: &str) {
    let nombre = clave(&campo.nombre);
    let con = |v: &[&str]| v.iter().any(|t| nombre.contains(t));
    // «Firma» y «Firma del solicitante», no «Lugar, fecha y firma» ni «Nombre del firmante».
    if nombre.starts_with("firma") && !nombre.starts_with("firmante") && !con(&["fecha"]) && campo.zona.alto > 6.0 {
        campo.tipo = TipoCampo::Firma;
        return;
    }
    // «Fecha: __ / __ / ____» tiene un hueco para cada parte.
    let tipo = if con(&["fecha"]) && campo.zona.ancho > 45.0 {
        TipoCampo::Fecha
    } else if con(&["email", "correoelectronico"]) {
        TipoCampo::Correo
    } else if con(&["iban"]) {
        TipoCampo::Iban
    } else {
        return;
    };
    if campo.tipo == TipoCampo::Texto && (texto.is_empty() || tipo.interpretar(texto).is_some_and(|r| r.aviso.is_none())) {
        campo.tipo = tipo;
    }
}

fn rellenables(doc: &Documento, p: &Pagina, fichas: &[Ficha]) -> Vec<Campo> {
    let mut salida: Vec<Campo> = Vec::new();
    for c in p.controles.iter().filter(|c| !c.nombre.is_empty()) {
        if c.tipo == TipoControl::Opcion {
            // Un campo por grupo, con todas sus opciones dentro.
            if salida.iter().any(|s| s.control.as_ref() == Some(&c.nombre)) {
                continue;
            }
            let grupo: Vec<&Rect> = p.controles.iter().filter(|o| o.nombre == c.nombre).map(|o| &o.caja).collect();
            let zona = Rect::envolver(grupo.iter().copied()).unwrap_or(c.caja);
            let mut campo = Campo::nuevo(&c.nombre, TipoCampo::Texto, p.numero, zona);
            if let Some(t) = pregunta(p, fichas, &zona, None) {
                campo.nombre = t;
            }
            campo.control = Some(c.nombre.clone());
            salida.push(campo);
            continue;
        }
        let mut campo = if c.tipo == TipoControl::Casilla {
            de_casilla(p, fichas, c.caja)
        } else {
            let mut campo = sugerir(doc, p.numero, c.caja);
            campo.tipo = tipo_de(&c.valor);
            por_la_etiqueta(&mut campo, &c.valor);
            campo
        };
        if campo.etiqueta.is_none() {
            campo.nombre = nombre_interno(&c.nombre);
        }
        campo.control = Some(c.nombre.clone());
        salida.push(campo);
    }
    salida
}

/// «form1[0].#subform[0].Apellido_1[0]» pasa a «Apellido 1».
fn nombre_interno(nombre: &str) -> String {
    let ultimo = nombre.rsplit('.').next().unwrap_or(nombre);
    let limpio = ultimo.split('[').next().unwrap_or(ultimo).replace('_', " ");
    if limpio.trim().is_empty() { nombre.into() } else { limpio.trim().into() }
}

fn de_casilla(p: &Pagina, fichas: &[Ficha], caja: Rect) -> Campo {
    let mut campo = Campo::nuevo("Casilla", TipoCampo::Casilla, p.numero, caja.ampliar(1.0));
    campo.etiqueta = etiqueta_de_casilla(p, fichas, &caja);
    if let Some(e) = &campo.etiqueta {
        campo.nombre = nombre_de(&e.texto);
        // «Sí» y «No» no dicen nada sin su pregunta.
        if clave(&e.texto).chars().count() <= 2
            && let Some(t) = pregunta(p, fichas, &caja, Some(&e.caja))
        {
            campo.nombre = format!("{t}: {}", campo.nombre);
        }
    }
    campo
}

/// Texto con el que empieza el renglón de unas casillas, o el de encima.
fn pregunta(p: &Pagina, fichas: &[Ficha], caja: &Rect, etiqueta: Option<&Rect>) -> Option<String> {
    let de_opcion = |f: &Ficha| {
        ["si", "no", "x", ""].contains(&f.clave.as_str()) || etiqueta.is_some_and(|e| dentro(&f.caja, e)) || p.controles.iter().any(|c| c.tipo != TipoControl::Firma && c.caja.contiene(f.caja.centro()))
    };
    let filas = renglones(fichas);
    let frase = |v: Vec<&Ficha>| -> Option<String> {
        let mut texto: Vec<&str> = Vec::new();
        let mut fin = f32::MAX;
        for f in v {
            if f.caja.x - fin > 1.5 * f.caja.alto || texto.len() == 10 {
                break;
            }
            fin = f.caja.derecha();
            texto.push(&f.texto);
        }
        let texto = nombre_de(&texto.join(" "));
        (texto.chars().filter(|c| c.is_alphabetic()).count() >= 3).then_some(texto)
    };
    let primera = p.controles.iter().filter(|c| c.tipo != TipoControl::Firma && mismo_renglon(&c.caja, caja)).map(|c| c.caja.x).fold(caja.x, f32::min);
    let fila = filas.iter().find(|r| r.iter().any(|f| mismo_renglon(&f.caja, caja)));
    let antes = fila.and_then(|r| frase(r.iter().copied().filter(|f| f.caja.derecha() < primera.max(caja.x) && !de_opcion(f)).collect()));
    antes.or_else(|| {
        let encima = filas.iter().rev().find(|r| {
            let distancia = caja.y - r[0].caja.abajo();
            (-2.0..20.0).contains(&distancia) && r.iter().any(|f| f.caja.x < caja.derecha() + 20.0)
        })?;
        frase(encima.clone())
    })
}

/// Casillas y huecos encontrados en la imagen, con lo que cuenta cada uno.
fn impresos(doc: &Documento, p: &Pagina, fichas: &[Ficha]) -> Vec<(Campo, usize)> {
    let mut salida = de_letras(p, fichas);
    // Las que llevan una letra dentro no son un campo cada una.
    for c in p.controles.iter().filter(|c| c.nombre.is_empty() && !(c.tipo == TipoControl::Opcion && !c.valor.is_empty())) {
        match c.tipo {
            TipoControl::Casilla | TipoControl::Opcion => {
                let campo = de_casilla(p, fichas, c.caja);
                // Un cuadro sin texto al lado es un adorno.
                if campo.etiqueta.is_some() {
                    salida.push((campo, 2));
                }
            }
            // Van aparte, en `firmas`.
            TipoControl::Firma => {}
            TipoControl::Hueco | TipoControl::Texto => {
                let campo = de_texto(doc, p.numero, c.caja);
                // Un título enmarcado no es un hueco.
                let titulo = c.caja.alto > 25.0 && leer(doc, &campo).texto.split_whitespace().count() > 5;
                if campo.etiqueta.as_ref().is_some_and(|e| es_etiqueta(&e.texto) && (!titulo || e.texto.ends_with(':'))) {
                    salida.push((campo, 1));
                }
            }
        }
    }
    salida
}

/// Un campo por cada fila «1. Ⓐ Ⓑ Ⓒ Ⓓ» de una hoja de respuestas.
fn de_letras(p: &Pagina, fichas: &[Ficha]) -> Vec<(Campo, usize)> {
    let mut opciones: Vec<&Control> =
        p.controles.iter().filter(|c| c.tipo == TipoControl::Opcion && c.nombre.is_empty() && !c.valor.is_empty()).collect();
    opciones.sort_by(|a, b| a.caja.x.total_cmp(&b.caja.x));
    let mut filas: Vec<Vec<&Control>> = Vec::new();
    for c in opciones {
        let sigue = |f: &Vec<&Control>| {
            let u = f[f.len() - 1];
            // La letra tiene que avanzar: en «Ⓐ Ⓑ Ⓐ Ⓑ» hay dos preguntas.
            let hueco = c.caja.x - u.caja.derecha();
            let antes = f.len().checked_sub(2).map_or(4.0 * c.caja.ancho, |i| 1.5 * (u.caja.x - f[i].caja.derecha()));
            mismo_renglon(&u.caja, &c.caja) && !f.iter().any(|o| o.valor == c.valor) && hueco < antes
        };
        match filas.iter_mut().find(|f| sigue(f)) {
            Some(f) => f.push(c),
            None => filas.push(vec![c]),
        }
    }
    let campo = |f: &Vec<&Control>| {
        let zona = Rect::envolver(f.iter().map(|c| &c.caja))?.ampliar(1.0);
        // El número o la pregunta va delante, hasta las opciones de la pregunta anterior.
        let anterior = p.controles.iter().filter(|c| c.tipo != TipoControl::Firma && c.caja.solape_y(&zona) > 0.2 * zona.alto && c.caja.derecha() < zona.x).map(|c| c.caja.derecha()).fold(0.0, f32::max);
        let mut delante: Vec<&Ficha> =
            fichas.iter().filter(|f| mismo_renglon(&f.caja, &zona) && f.caja.x > anterior && f.caja.derecha() < zona.x + 2.0).collect();
        delante.sort_by(|a, b| a.caja.x.total_cmp(&b.caja.x));
        let texto = delante.iter().map(|f| f.texto.as_str()).collect::<Vec<_>>().join(" ");
        let nombre = nombre_de(&texto);
        Some((Campo::nuevo(if nombre.is_empty() { "Opción" } else { &nombre }, TipoCampo::Texto, p.numero, zona), 2))
    };
    filas.iter().filter(|f| f.len() >= 2).filter_map(campo).collect()
}

/// Un nombre de campo es corto y tiene letras; una frase, no.
fn es_etiqueta(texto: &str) -> bool {
    let palabras = texto.split_whitespace().count();
    let letras = texto.chars().filter(|c| c.is_alphabetic()).count();
    let cifras = texto.chars().filter(char::is_ascii_digit).count();
    (1..=8).contains(&palabras) && letras >= 2 && letras > 2 * cifras && texto.chars().count() <= 60
}

fn en_tablas(doc: &Documento, p: &Pagina) -> Vec<(Campo, usize)> {
    let tablas = p.bloques.iter().filter_map(|b| b.tabla.as_ref());
    tablas.flat_map(|t| en_tabla(doc, p, t)).collect()
}

fn en_tabla(doc: &Documento, p: &Pagina, t: &Tabla) -> Vec<(Campo, usize)> {
    let mut salida: Vec<(Campo, usize)> = Vec::new();
    let con_dos_puntos = |c: &Celda| c.texto().trim_end().ends_with(':');
    let vacia = |c: &Celda| c.lineas.is_empty();
    let a_la_derecha = |c: &Celda| t.celda(c.fila, c.columna + c.columnas_unidas).filter(|d| d.fila == c.fila);
    // En «Nombre | Lucía» sin dos puntos, la primera columna son todo etiquetas.
    let primera: Vec<&Celda> = t.celdas.iter().filter(|c| c.columna == 0).collect();
    let dos_columnas = t.columnas == 2
        && t.filas >= 2
        && primera.iter().all(|c| es_etiqueta(&c.texto()) && c.lineas.len() <= 2)
        && t.celdas.iter().filter(|c| c.columna == 1).filter(|c| vacia(c)).count() * 3 >= primera.len();
    // Casillas con el nombre arriba y sitio para escribir debajo.
    // Lo mismo ya relleno: el nombre va en letra más pequeña que el dato.
    let rellena = |c: &Celda| {
        let [a, b, ..] = &c.lineas[..] else { return false };
        es_etiqueta(&a.texto()) && a.caja.alto < 0.87 * b.caja.alto && a.caja.y - c.caja.y < 0.8 * a.caja.alto
    };
    let rotulada = |c: &Celda| {
        if rellena(c) {
            return true;
        }
        let sitio = c.lineas.last().map_or(0.0, |l| c.caja.abajo() - l.caja.abajo());
        let linea = c.lineas.first().map_or(0.0, |l| l.caja.alto);
        es_etiqueta(&c.texto()) && c.lineas.len() == 1 && sitio > 1.2 * linea && c.lineas[0].caja.y - c.caja.y < 0.6 * linea
    };
    let rotuladas = t.celdas.iter().filter(|c| rotulada(c)).count();
    // Los títulos de las columnas pueden llevar dos puntos, pero sus datos van debajo.
    let de_titulos = |fila: u32| {
        let suyas = |f: u32| t.celdas.iter().filter(move |c| c.fila == f);
        suyas(fila).filter(|c| con_dos_puntos(c)).count() >= 3 && !suyas(fila).any(vacia) && suyas(fila + 1).filter(|c| !vacia(c) && !c.texto().contains(':')).count() >= 3
    };
    for c in t.celdas.iter().filter(|c| !vacia(c) && !de_titulos(c.fila)) {
        let interior = c.caja.ampliar(-1.0);
        let mut fichas = Vec::new();
        crate::texto::fichas_de(&c.lineas, 0, true, &mut fichas);
        let etiquetas = etiquetas_en(&fichas);
        if con_dos_puntos(c) && etiquetas.len() <= 1 && es_etiqueta(&c.texto()) {
            // La etiqueta sola: el dato va en la celda de al lado o en lo que queda de esta.
            match a_la_derecha(c) {
                Some(d) if !con_dos_puntos(d) && !d.texto().contains(':') => salida.push((de_texto(doc, p.numero, d.caja.ampliar(-1.0)), 1)),
                _ => salida.push((de_texto(doc, p.numero, interior), 1)),
            }
        } else if etiquetas.len() == 1 && etiquetas[0].0 == 0 {
            salida.push((de_texto(doc, p.numero, interior), 1));
        } else if etiquetas.len() > 1 {
            salida.extend(por_renglones(doc, p.numero, &fichas, interior.derecha()).into_iter().map(|c| (c, 1)));
        } else if (dos_columnas && c.columna == 0) || a_la_derecha(c).is_some_and(|d| t.filas <= 3 && t.columnas == 2 && vacia(d) && es_etiqueta(&c.texto())) {
            if let Some(d) = a_la_derecha(c) {
                salida.push((con_nombre(de_texto(doc, p.numero, d.caja.ampliar(-1.0)), &c.texto()), 1));
            }
        } else if rotuladas * 2 >= t.celdas.len() && rotulada(c) {
            let y = c.lineas[0].caja.abajo().min(c.lineas.get(1).map_or(f32::MAX, |l| l.caja.y + 1.0));
            let zona = Rect::desde_bordes(interior.x, y, interior.derecha(), interior.abajo());
            salida.push((con_nombre(de_texto(doc, p.numero, zona), &c.lineas[0].texto()), 1));
        }
    }
    salida
}

fn con_nombre(campo: Campo, etiqueta: &str) -> Campo {
    Campo { nombre: nombre_de(&etiqueta.replace('\n', " ")), ..campo }
}

/// Espacio, en puntos, entre una etiqueta y otra columna del documento.
const OTRA_COLUMNA: f32 = 90.0;

/// Posiciones `(desde, hasta)` de las etiquetas con dos puntos de un renglón.
fn etiquetas_en(fichas: &[Ficha]) -> Vec<(usize, usize)> {
    let mut salida: Vec<(usize, usize)> = Vec::new();
    for (i, f) in fichas.iter().enumerate() {
        if !f.texto.ends_with(':') {
            continue;
        }
        let limite = salida.last().map_or(0, |(_, fin)| fin + 1);
        // La etiqueta empieza tras un hueco ancho, o al principio del renglón.
        let corte = (limite..i).rev().find(|&j| {
            fichas[j + 1].caja.x - fichas[j].caja.derecha() > 1.1 * fichas[j].caja.alto || !mismo_renglon(&fichas[j].caja, &fichas[j + 1].caja)
        });
        // «Ana Gil DNI:»: sin hueco no se sabe dónde acaba el dato anterior.
        // Lejos de la etiqueta anterior empieza otra columna: «Firma del cliente:      Firma del vendedor:».
        let columna = limite == 0 || fichas[limite].caja.x - fichas[limite - 1].caja.derecha() > OTRA_COLUMNA;
        let desde = corte.map_or(if columna { limite } else { i }, |j| j + 1);
        let texto = fichas[desde..=i].iter().map(|f| f.texto.as_str()).collect::<Vec<_>>().join(" ");
        if es_etiqueta(&texto) && i - desde < 6 {
            salida.push((desde, i));
        }
    }
    salida
}

/// Un campo por cada «Etiqueta: dato» de los renglones. `derecha` es hasta donde se puede escribir.
fn por_renglones(doc: &Documento, pagina: u32, fichas: &[Ficha], derecha: f32) -> Vec<Campo> {
    let mut salida = Vec::new();
    for r in renglones(fichas) {
        let r: Vec<Ficha> = r.into_iter().cloned().collect();
        let etiquetas = etiquetas_en(&r);
        for (n, &(desde, hasta)) in etiquetas.iter().enumerate() {
            let fin = etiquetas.get(n + 1).map_or(r.len(), |e| e.0);
            // Tras un salto grande empieza otra columna del documento.
            let salto = |j: &usize| r[*j].caja.x - r[*j - 1].caja.derecha() > if *j == hasta + 1 { OTRA_COLUMNA } else { 3.0 * r[*j].caja.alto };
            let fin = (hasta + 1..fin).find(salto).unwrap_or(fin);
            let e = Rect::envolver(r[desde..=hasta].iter().map(|f| &f.caja)).unwrap_or_default();
            let datos = Rect::envolver(r[hasta + 1..fin].iter().map(|f| &f.caja));
            let x1 = match (datos, r.get(fin)) {
                (Some(d), _) => d.derecha() + 1.0,
                (None, Some(s)) => s.caja.x - 2.0,
                (None, None) => derecha.min(e.derecha() + 220.0),
            };
            if x1 - e.derecha() < 8.0 {
                continue;
            }
            let zona = Rect::desde_bordes(e.derecha() + 0.5, e.y - 1.0, x1, e.abajo() + 1.0);
            let texto = r[desde..=hasta].iter().map(|f| f.texto.as_str()).collect::<Vec<_>>().join(" ");
            salida.push(con_nombre(de_texto(doc, pagina, zona), &texto));
        }
    }
    salida
}

/// «Nombre: Ana» fuera de las tablas. Por sí solos no hacen un formulario: también salen en facturas y cartas.
fn en_texto(doc: &Documento, p: &Pagina) -> Vec<(Campo, usize)> {
    let de_prosa = |b: &Bloque| {
        let palabras: usize = b.lineas.iter().map(|l| l.palabras.len()).sum();
        b.lineas.len() >= 2 && palabras > 9 * b.lineas.len()
    };
    let utiles = |b: &&Bloque| {
        b.tabla.is_none() && !b.tipo.es_marginal() && !matches!(b.tipo, TipoBloque::Imagen | TipoBloque::Sello | TipoBloque::NotaPie) && !de_prosa(b)
    };
    let mut fichas = Vec::new();
    for (i, b) in p.bloques.iter().filter(utiles).enumerate() {
        crate::texto::fichas_de(&b.lineas, i, false, &mut fichas);
    }
    let campos = por_renglones(doc, p.numero, &fichas, p.ancho - 30.0);
    campos.into_iter().map(|c| (c, 0)).collect()
}
