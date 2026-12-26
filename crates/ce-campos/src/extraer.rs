//! Aplica una plantilla a un documento y lee cada campo.

use crate::alinear::{Ajuste, Movimiento, ajustar, claves};
use crate::plantilla::{PARECIDO_MINIMO, anterior, casilla_en, etiqueta_de_casilla, firma_en, nombre_de, renglon_debajo, siguiente};
use crate::texto::{Ficha, buscar_frase, fichas, fichas_de, mismo_renglon, renglones, se_parecen, unir};
use crate::{Campo, Plantilla, TipoCampo};
use ce_modelo::{CONFIANZA_DUDOSA, Bloque, Control, Documento, Linea, OrigenTexto, Pagina, Rect, TipoControl};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Estado {
    Correcto,
    /// Hay un dato, pero conviene revisarlo. El motivo lo explica.
    Dudoso,
    NoEncontrado,
}

/// Lo leído en un campo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Valor {
    pub nombre: String,
    pub tipo: TipoCampo,
    /// Tal como aparece en la página.
    pub texto: String,
    /// Normalizado según el tipo: `2026-03-14`, `1054.76`. Vacío si no se entiende.
    pub valor: String,
    /// Confianza de la lectura, de 0 a 1.
    pub confianza: f32,
    pub estado: Estado,
    /// Por qué hay que revisarlo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motivo: Option<String>,
    /// Dónde se ha leído, ya recolocado en este documento.
    pub pagina: u32,
    pub caja: Rect,
    /// Filas y columnas, si es una tabla.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filas: Vec<Vec<String>>,
}

/// Datos sacados de un documento.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Registro {
    pub archivo: String,
    pub plantilla: String,
    /// Páginas del documento que ocupa.
    pub paginas: Vec<u32>,
    /// Cuánto se parece a la muestra, de 0 a 1.
    pub ajuste: f32,
    pub campos: Vec<Valor>,
}

impl Registro {
    pub fn campo(&self, nombre: &str) -> Option<&Valor> {
        self.campos.iter().find(|c| c.nombre == nombre)
    }

    /// Indica si algún campo necesita que alguien lo mire.
    pub fn hay_que_revisar(&self) -> bool {
        !self.avisos().is_empty()
    }

    /// Lo que hay que mirar, con el nombre del campo y el motivo.
    pub fn avisos(&self) -> Vec<String> {
        if !self.campos.is_empty() && self.campos.iter().all(|c| c.estado == Estado::NoEncontrado) {
            return vec!["no se ha encontrado ningún dato".into()];
        }
        self.campos.iter().filter_map(|c| c.motivo.as_ref().map(|m| format!("{}: {m}", c.nombre))).collect()
    }
}

/// Confianza por debajo de la cual se pide revisar si una casilla está marcada.
const CASILLA_SEGURA: f32 = 0.85;

/// Por debajo, una firma se confunde a veces con un sello o un dibujo.
const FIRMA_CLARA: f32 = 0.7;

/// Función que vuelve a leer con más detalle una zona de la página.
type Relector<'a> = dyn FnMut(&Pagina, Rect) -> Option<Vec<Linea>> + 'a;

/// Indica si una palabra o una celda cae dentro del recuadro.
pub(crate) fn dentro(caja: &Rect, zona: &Rect) -> bool {
    caja.solape_x(zona) >= 0.5 * caja.ancho && caja.solape_y(zona) >= 0.5 * caja.alto && zona.interseccion(caja) > 0.0
}

/// Palabra que el borde del recuadro parte.
fn cortada(caja: &Rect, zona: &Rect) -> bool {
    !dentro(caja, zona) && caja.solape_x(zona) >= 0.2 * caja.ancho && caja.solape_y(zona) >= 0.5 * caja.alto
}

/// Tabla que ocupa el recuadro.
pub(crate) fn tabla_en<'a>(pagina: &'a Pagina, zona: &Rect) -> Option<&'a Bloque> {
    pagina
        .bloques
        .iter()
        .filter(|b| b.tabla.is_some())
        .map(|b| (b.caja.interseccion(zona), b))
        // Una tabla con menos filas que la de la muestra ocupa solo parte del recuadro.
        .filter(|(area, b)| *area > 0.5 * zona.area().min(b.caja.area()))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, b)| b)
}

/// Lee un campo en el mismo documento donde se ha dibujado, sin plantilla.
pub fn leer(doc: &Documento, campo: &Campo) -> Valor {
    match doc.paginas.iter().find(|p| p.numero == campo.pagina) {
        Some(p) => {
            let fichas = fichas(p);
            let mut campo = campo.clone();
            campo.preparar(p, &fichas);
            leer_en(p, &fichas, &campo)
        }
        None => vacio(campo, campo.pagina, campo.zona, "el documento no tiene esa página"),
    }
}

/// Campos rellenables de la página con ese nombre interno.
fn controles_de<'a>(pagina: &'a Pagina, campo: &Campo) -> Vec<&'a Control> {
    let Some(nombre) = &campo.control else { return Vec::new() };
    pagina.controles.iter().filter(|c| c.nombre == *nombre).collect()
}

/// Lee un campo rellenable del PDF: no depende del OCR ni de dónde esté.
fn leer_control(pagina: &Pagina, fichas: &[Ficha], campo: &Campo) -> Option<Valor> {
    let controles = controles_de(pagina, campo);
    let primero = *controles.first()?;
    if campo.tipo == TipoCampo::Casilla {
        let lejos = |c: &&&Control| (c.caja.centro().0 - campo.zona.centro().0).hypot(c.caja.centro().1 - campo.zona.centro().1);
        let c = controles.iter().min_by(|a, b| lejos(a).total_cmp(&lejos(b)))?;
        return Some(valor_marcado(campo, pagina.numero, c));
    }
    let (texto, caja) = if primero.tipo == TipoControl::Texto {
        (primero.valor.clone(), primero.caja)
    } else {
        // Un grupo de opciones vale lo que diga el texto de la elegida.
        match controles.iter().find(|c| c.marcado) {
            Some(c) => {
                let etiqueta = etiqueta_de_casilla(pagina, fichas, &c.caja).map(|e| nombre_de(&e.texto));
                (etiqueta.unwrap_or_else(|| "Sí".into()), c.caja)
            }
            None => (String::new(), campo.zona),
        }
    };
    if texto.trim().is_empty() {
        return Some(vacio(campo, pagina.numero, caja, "el campo está sin rellenar"));
    }
    let ficha = Ficha { clave: String::new(), texto, caja, confianza: 1.0, grupo: 0, en_celda: false, fija: false };
    Some(interpretar(campo, pagina.numero, &[&ficha]))
}

/// Lee un recuadro que abarca varias casillas redondas: vale el texto de la marcada.
fn leer_opciones(pagina: &Pagina, fichas: &[Ficha], campo: &Campo) -> Option<Valor> {
    let impresa = |c: &&Control| c.tipo == TipoControl::Opcion && c.nombre.is_empty() && campo.zona.contiene(c.caja.centro());
    let mut opciones: Vec<&Control> = pagina.controles.iter().filter(impresa).collect();
    if opciones.len() < 2 {
        return None;
    }
    opciones.sort_by(|a, b| a.caja.x.total_cmp(&b.caja.x));
    // Un número por columnas, como el de un DNI: cada una tiene las cifras del 0 al 9.
    let repetidas = opciones.iter().enumerate().any(|(i, c)| !c.valor.is_empty() && opciones[..i].iter().any(|o| o.valor == c.valor));
    let marcadas: Vec<&Control> = opciones.iter().copied().filter(|c| c.marcado).collect();
    if marcadas.is_empty() {
        return Some(vacio(campo, pagina.numero, campo.zona, "no hay ninguna opción marcada"));
    }
    let texto = |c: &Control| match c.valor.as_str() {
        "" => etiqueta_de_casilla(pagina, fichas, &c.caja).map_or_else(|| "Sí".into(), |e| nombre_de(&e.texto)),
        letra => letra.to_string(),
    };
    let textos: Vec<String> = marcadas.iter().map(|c| texto(c)).collect();
    let caja = Rect::envolver(marcadas.iter().map(|c| &c.caja)).unwrap_or(campo.zona);
    let confianza = opciones.iter().map(|c| c.confianza).fold(1.0, f32::min);
    let ficha = Ficha {
        clave: String::new(),
        texto: textos.join(if repetidas { "" } else { ", " }),
        caja,
        confianza,
        grupo: 0,
        en_celda: false,
        fija: false,
    };
    let mut valor = interpretar(campo, pagina.numero, &[&ficha]);
    if marcadas.len() > 1 && !repetidas {
        valor.estado = Estado::Dudoso;
        valor.motivo = Some("hay varias opciones marcadas".into());
    } else if confianza < CASILLA_SEGURA {
        valor.estado = Estado::Dudoso;
        valor.motivo = Some("no se ve bien cuál está marcada".into());
    }
    Some(valor)
}

fn valor_marcado(campo: &Campo, pagina: u32, c: &Control) -> Valor {
    let texto = if c.marcado { "Sí" } else { "No" };
    let seguro = c.confianza >= CASILLA_SEGURA;
    Valor {
        texto: texto.into(),
        valor: texto.into(),
        confianza: c.confianza,
        estado: if seguro { Estado::Correcto } else { Estado::Dudoso },
        motivo: (!seguro).then(|| "no se ve bien si está marcada".into()),
        ..vacio(campo, pagina, c.caja, "")
    }
}

fn leer_casilla(pagina: &Pagina, fichas: &[Ficha], campo: &Campo) -> Valor {
    if let Some(c) = casilla_en(pagina, &campo.zona) {
        return valor_marcado(campo, pagina.numero, c);
    }
    let cogidas: Vec<&Ficha> = fichas.iter().filter(|f| dentro(&f.caja, &campo.zona)).collect();
    let mut valor = interpretar(campo, pagina.numero, &cogidas);
    // Una marca que tapa el cuadro deja de parecer una casilla.
    valor.estado = Estado::Dudoso;
    valor.motivo = Some(if valor.valor.is_empty() { "no se distingue la casilla" } else { "la marca tapa la casilla" }.into());
    valor
}

/// Dice si hay una firma en el recuadro.
fn leer_firma(pagina: &Pagina, fichas: &[Ficha], campo: &Campo) -> Valor {
    let si_o_no = |texto: &str, confianza, caja, motivo: Option<&str>| Valor {
        texto: texto.into(),
        valor: texto.into(),
        confianza,
        estado: if motivo.is_some() { Estado::Dudoso } else { Estado::Correcto },
        motivo: motivo.map(Into::into),
        ..vacio(campo, pagina.numero, caja, "")
    };
    if let Some(c) = firma_en(pagina, &campo.zona) {
        return si_o_no("Sí", c.confianza, c.caja, (c.confianza < FIRMA_CLARA).then_some("no es seguro que sea una firma"));
    }
    let garabato = fichas.iter().any(|f| dentro(&f.caja, &campo.zona) && f.confianza < CONFIANZA_DUDOSA);
    let motivo = if garabato {
        Some("hay algo escrito, pero no parece una firma")
    } else if campo.obligatorio {
        Some("falta la firma")
    } else {
        None
    };
    si_o_no("No", if garabato { 0.5 } else { CONFIANZA_DUDOSA }, campo.zona, motivo)
}

/// Lee un campo cuya zona y etiqueta ya están colocadas en esta página.
pub(crate) fn leer_en(pagina: &Pagina, fichas: &[Ficha], campo: &Campo) -> Valor {
    if let Some(valor) = leer_control(pagina, fichas, campo) {
        return valor;
    }
    if campo.tipo == TipoCampo::Casilla {
        return leer_casilla(pagina, fichas, campo);
    }
    if campo.tipo == TipoCampo::Firma {
        return leer_firma(pagina, fichas, campo);
    }
    if campo.tipo == TipoCampo::Tabla {
        return leer_tabla(pagina, fichas, campo);
    }
    if let Some(valor) = leer_opciones(pagina, fichas, campo) {
        return valor;
    }
    let etiqueta = campo.etiqueta.as_ref().filter(|e| e.dentro);
    let quitar = |v: &mut Vec<&Ficha>| {
        let Some(e) = etiqueta else { return };
        let filas = renglones(v.iter().copied());
        if let Some(caja) = buscar_frase(&filas, &claves(&e.texto)).first() {
            v.retain(|f| !dentro(&f.caja, caja));
        }
    };
    let mut cogidas: Vec<&Ficha> = fichas.iter().filter(|f| dentro(&f.caja, &campo.zona)).collect();
    quitar(&mut cogidas);
    if cogidas.is_empty() {
        // Mejor una palabra cortada por el borde, avisando, que nada.
        let cortadas: Vec<&Ficha> = fichas.iter().filter(|f| cortada(&f.caja, &campo.zona)).collect();
        if !cortadas.is_empty() {
            let mut valor = interpretar(campo, pagina.numero, &cortadas);
            valor.estado = Estado::Dudoso;
            valor.motivo.get_or_insert_with(|| "el recuadro corta el texto".into());
            return valor;
        }
        return vacio(campo, pagina.numero, campo.zona, "no hay texto en el recuadro");
    }
    let mut valor = interpretar(campo, pagina.numero, &cogidas);
    // Con dos importes en el recuadro, el bueno es el que está a la altura de la etiqueta.
    if valor.estado == Estado::Dudoso
        && !valor.valor.is_empty()
        && let Some(e) = campo.etiqueta.as_ref().filter(|e| !e.dentro)
    {
        let a_la_altura: Vec<&Ficha> = cogidas.iter().copied().filter(|f| mismo_renglon(&f.caja, &e.caja)).collect();
        if !a_la_altura.is_empty() && a_la_altura.len() < cogidas.len() {
            let otra = interpretar(campo, pagina.numero, &a_la_altura);
            if otra.estado == Estado::Correcto {
                valor = otra;
            }
        }
    }

    // El dato puede ser más largo que el de la muestra.
    if campo.completo {
        let mut largas = cogidas.clone();
        for fila in renglones(cogidas.iter().copied()) {
            let mut ultima = fila[fila.len() - 1];
            while let Some(s) = siguiente(fichas, ultima, &campo.zona) {
                // «Nombre: Ana Apellido:»: ahí empieza otro campo.
                if s.texto.ends_with(':') || largas.len() > cogidas.len() + 12 {
                    break;
                }
                largas.push(s);
                ultima = s;
            }
        }
        if campo.tipo == TipoCampo::Texto {
            let mas = renglones_de_mas(fichas, &largas, campo.hasta.as_deref());
            largas.extend(mas);
        }
        if largas.len() > cogidas.len() {
            let otra = interpretar(campo, pagina.numero, &largas);
            if campo.tipo == TipoCampo::Texto || mejor(&otra, &valor) {
                valor = otra;
            }
        }
    }
    // Un recuadro ajustado a «14 de marzo de 2026» puede dejar fuera el día en «6 de abril de 2026».
    if valor.valor.is_empty()
        && let Some(antes) = cogidas.iter().min_by(|a, b| a.caja.x.total_cmp(&b.caja.x)).and_then(|f| anterior(fichas, f))
    {
        let otra = interpretar(campo, pagina.numero, &[&[antes], &cogidas[..]].concat());
        if !otra.valor.is_empty() {
            valor = otra;
        }
    }
    valor
}

/// Renglones que continúan un dato que en la muestra cabía en menos.
///
/// `hasta` es la palabra que iba debajo en la muestra: el dato llega hasta ella.
fn renglones_de_mas<'a>(fichas: &'a [Ficha], cogidas: &[&'a Ficha], hasta: Option<&str>) -> Vec<&'a Ficha> {
    let mut salida: Vec<&Ficha> = Vec::new();
    let Some(mut ultimo) = renglones(cogidas.iter().copied()).pop() else { return salida };
    let derecha = fichas.iter().filter(|f| f.grupo == ultimo[0].grupo).map(|f| f.caja.derecha()).fold(f32::MIN, f32::max);
    for _ in 0..4 {
        let Some(r) = renglon_debajo(fichas, &ultimo) else {
            return if hasta.is_none() { salida } else { Vec::new() };
        };
        match hasta {
            _ if r[0].fija => return salida,
            Some(h) if se_parecen(&r[0].clave, h) => return salida,
            Some(_) => {}
            // Sin esa referencia, solo si la primera palabra no cabía en el renglón de arriba.
            None => {
                let fin = ultimo[ultimo.len() - 1].caja;
                let otro_parrafo = r[0].grupo != ultimo[0].grupo;
                if otro_parrafo || r.iter().any(|f| f.texto.ends_with(':')) || fin.derecha() + r[0].caja.ancho + fin.alto < derecha {
                    return salida;
                }
            }
        }
        salida.extend(&r);
        ultimo = r;
    }
    Vec::new()
}

/// La confianza de lo peor leído. Un «€» suelto no decide: el importe está en las cifras.
fn menor_confianza<'a>(palabras: impl Iterator<Item = (&'a str, f32)>) -> f32 {
    palabras.filter(|(t, _)| t.chars().any(char::is_alphanumeric)).map(|(_, c)| c).fold(1.0, f32::min)
}

fn interpretar(campo: &Campo, pagina: u32, cogidas: &[&Ficha]) -> Valor {
    let texto = unir(&renglones(cogidas.iter().copied()));
    let confianza = menor_confianza(cogidas.iter().map(|f| (f.texto.as_str(), f.confianza)));
    let caja = Rect::envolver(cogidas.iter().map(|f| &f.caja)).unwrap_or(campo.zona);
    let leido = campo.tipo.interpretar(&texto);
    let motivo = match &leido {
        None => Some(format!("no parece un dato de tipo «{}»", campo.tipo.nombre())),
        Some(r) => r
            .aviso
            .map(String::from)
            .or_else(|| (confianza < CONFIANZA_DUDOSA).then(|| "la lectura no es segura".to_string())),
    };
    Valor {
        nombre: campo.nombre.clone(),
        tipo: campo.tipo,
        texto,
        valor: leido.map(|r| r.valor).unwrap_or_default(),
        confianza,
        estado: if motivo.is_none() { Estado::Correcto } else { Estado::Dudoso },
        motivo,
        pagina,
        caja,
        filas: Vec::new(),
    }
}

fn vacio(campo: &Campo, pagina: u32, caja: Rect, motivo: &str) -> Valor {
    Valor {
        nombre: campo.nombre.clone(),
        tipo: campo.tipo,
        texto: String::new(),
        valor: String::new(),
        confianza: 0.0,
        estado: Estado::NoEncontrado,
        motivo: campo.obligatorio.then(|| format!("{motivo} y el campo es obligatorio")),
        pagina,
        caja,
        filas: Vec::new(),
    }
}

fn leer_tabla(pagina: &Pagina, fichas: &[Ficha], campo: &Campo) -> Valor {
    let mut filas: Vec<Vec<String>> = Vec::new();
    let mut caja = campo.zona;
    let mut confianza: f32 = 1.0;
    if let Some((b, t)) = tabla_en(pagina, &campo.zona).and_then(|b| Some((b, b.tabla.as_ref()?))) {
        if campo.completo {
            caja = b.caja;
        }
        // Una celda unida cuenta si se ve en el recuadro alguna de sus posiciones.
        let cogidas: Vec<_> = t.celdas.iter().filter(|c| campo.completo || dentro(&c.caja, &campo.zona)).collect();
        let limites = |f: fn(&ce_modelo::Celda) -> u32| {
            (cogidas.iter().map(|c| f(c)).min().unwrap_or(0), cogidas.iter().map(|c| f(c)).max().unwrap_or(0))
        };
        let ((f0, f1), (c0, c1)) = (limites(|c| c.fila), limites(|c| c.columna));
        if !cogidas.is_empty() {
            filas = vec![vec![String::new(); (c1 - c0 + 1) as usize]; (f1 - f0 + 1) as usize];
        }
        for c in cogidas {
            filas[(c.fila - f0) as usize][(c.columna - c0) as usize] = c.texto();
            let palabras = c.lineas.iter().flat_map(|l| &l.palabras);
            confianza = confianza.min(menor_confianza(palabras.map(|p| (p.texto.as_str(), p.confianza))));
        }
    } else {
        // Sin tabla reconocida: un renglón por fila y una columna por cada hueco ancho.
        let cogidas = fichas.iter().filter(|f| dentro(&f.caja, &campo.zona));
        for r in renglones(cogidas) {
            let mut fila: Vec<String> = Vec::new();
            let mut fin = f32::MIN;
            for f in r {
                match fila.last_mut() {
                    Some(celda) if f.caja.x - fin < 1.2 * f.caja.alto => {
                        celda.push(' ');
                        celda.push_str(&f.texto);
                    }
                    _ => fila.push(f.texto.clone()),
                }
                fin = f.caja.derecha();
                confianza = confianza.min(menor_confianza(std::iter::once((f.texto.as_str(), f.confianza))));
            }
            filas.push(fila);
        }
    }
    filas.retain(|f| f.iter().any(|c| !c.is_empty()));
    if filas.is_empty() {
        return vacio(campo, pagina.numero, campo.zona, "no hay texto en el recuadro");
    }
    let texto = filas.iter().map(|f| f.join("\t")).collect::<Vec<_>>().join("\n");
    let seguro = confianza >= CONFIANZA_DUDOSA;
    Valor {
        nombre: campo.nombre.clone(),
        tipo: campo.tipo,
        valor: texto.clone(),
        texto,
        confianza,
        estado: if seguro { Estado::Correcto } else { Estado::Dudoso },
        motivo: (!seguro).then(|| "la lectura no es segura".into()),
        pagina: pagina.numero,
        caja,
        filas,
    }
}

/// Compara dos lecturas del mismo campo.
pub(crate) fn mejor(nueva: &Valor, vieja: &Valor) -> bool {
    // Al releer un recorte no se reconocen las celdas: se perderían columnas.
    let columnas = |v: &Valor| v.filas.iter().map(Vec::len).max().unwrap_or(0);
    if columnas(nueva) < columnas(vieja) {
        return false;
    }
    let nota = |v: &Valor| (v.estado == Estado::Correcto, !v.valor.is_empty(), !v.texto.is_empty());
    let (n, v) = (nota(nueva), nota(vieja));
    n > v || (n == v && nueva.confianza > vieja.confianza)
}

/// Página del documento que hace el papel de una página de la muestra.
struct Pareja<'a> {
    pagina: &'a Pagina,
    fichas: Vec<Ficha>,
    movimiento: Movimiento,
    parecido: f32,
}

impl Plantilla {
    /// Cuánto se parece el documento a la muestra, de 0 a 1.
    pub fn parecido(&self, doc: &Documento) -> f32 {
        let paginas: Vec<&Pagina> = doc.paginas.iter().collect();
        let texto = self.emparejar(&paginas).iter().map(|(_, p)| p.parecido).fold(0.0, f32::max);
        // Los mismos campos rellenables, con los mismos nombres, son el mismo formulario.
        let nombres: Vec<&String> = self.campos.iter().filter_map(|c| c.control.as_ref()).collect();
        let estan = nombres.iter().filter(|n| doc.paginas.iter().flat_map(|p| &p.controles).any(|c| c.nombre == ***n)).count();
        let con_texto = self.paginas.iter().any(|p| p.anclas.len() >= 10);
        if nombres.len() < 3 || (con_texto && texto == 0.0) {
            return texto;
        }
        texto.max(0.9 * estan as f32 / nombres.len() as f32)
    }

    /// Saca los datos de un documento.
    pub fn extraer(&self, doc: &Documento) -> Registro {
        self.extraer_con(doc, &mut |_, _| None)
    }

    /// Como [`extraer`](Self::extraer), pero vuelve a leer lo vacío o dudoso.
    ///
    /// `releer` recibe la página y una zona en puntos, y devuelve las líneas que
    /// encuentra en ella, también en puntos de la página.
    pub fn extraer_con(&self, doc: &Documento, releer: &mut Relector) -> Registro {
        self.extraer_de(&doc.archivo, &doc.paginas.iter().collect::<Vec<_>>(), releer)
    }

    /// Para un PDF con varios documentos iguales seguidos: un registro por cada uno.
    ///
    /// Empieza uno nuevo en cada página que se parece a la primera de la muestra.
    pub fn extraer_varios(&self, doc: &Documento, releer: &mut Relector) -> Vec<Registro> {
        let Some((primera, otras)) = self.paginas.split_first() else {
            return vec![self.extraer_con(doc, releer)];
        };
        let etiquetas: Vec<Vec<String>> = self
            .campos
            .iter()
            .filter(|c| c.pagina == primera.numero)
            .filter_map(|c| c.etiqueta.as_ref().map(|e| claves(&e.texto)))
            .collect();
        let empieza = |p: &Pagina| {
            let fichas = fichas(p);
            // La continuación de un documento largo repite el pie, pero no los datos.
            let filas = renglones(&fichas);
            let presentes = etiquetas.iter().filter(|e| !buscar_frase(&filas, e).is_empty()).count();
            if presentes * 2 < etiquetas.len() {
                return false;
            }
            let nota = |m: &crate::PaginaModelo| ajustar(&m.anclas, &fichas, p.alto).map_or(0.0, |a| a.parecido);
            let n = nota(primera);
            n >= PARECIDO_MINIMO && otras.iter().all(|o| nota(o) < n)
        };
        let mut grupos: Vec<Vec<&Pagina>> = Vec::new();
        for p in &doc.paginas {
            match grupos.last_mut() {
                Some(g) if !empieza(p) => g.push(p),
                _ => grupos.push(vec![p]),
            }
        }
        grupos.iter().map(|g| self.extraer_de(&doc.archivo, g, releer)).collect()
    }

    /// Los campos de la plantilla recolocados sobre otro documento, para
    /// enseñarlos o para editar la plantilla con él como nueva muestra.
    pub fn campos_en(&self, doc: &Documento) -> Vec<Campo> {
        let paginas: Vec<&Pagina> = doc.paginas.iter().collect();
        let parejas = self.emparejar(&paginas);
        let colocar = |c: &Campo| situar(c, &parejas).map_or_else(|| c.clone(), |s| s.campo);
        self.campos.iter().map(colocar).collect()
    }

    /// Busca qué página del documento corresponde a cada una de la muestra.
    fn emparejar<'a>(&self, paginas: &[&'a Pagina]) -> Vec<(u32, Pareja<'a>)> {
        let todas: Vec<Vec<Ficha>> = paginas.iter().map(|p| fichas(p)).collect();
        let mut salida = Vec::new();
        for (i, m) in self.paginas.iter().enumerate() {
            let mut mejor: Option<(usize, Ajuste)> = None;
            for (j, p) in paginas.iter().enumerate() {
                let Some(a) = ajustar(&m.anclas, &todas[j], p.alto) else { continue };
                // A igual parecido, la que está en el mismo lugar.
                let nota = |j: usize, a: &Ajuste| a.parecido + if i == j { 0.05 } else { 0.0 };
                if mejor.as_ref().is_none_or(|(k, b)| nota(j, &a) > nota(*k, b)) {
                    mejor = Some((j, a));
                }
            }
            let pareja = match mejor {
                Some((j, a)) => {
                    let mut fichas = todas[j].clone();
                    for ancla in &m.anclas {
                        let sitio = a.movimiento.punto((ancla.x, ancla.y));
                        let en_su_sitio = |f: &&mut Ficha| f.caja.ampliar(2.0).contiene(sitio) && se_parecen(&f.clave, &ancla.texto);
                        if let Some(f) = fichas.iter_mut().find(en_su_sitio) {
                            f.fija = true;
                        }
                    }
                    Pareja { pagina: paginas[j], fichas, movimiento: a.movimiento, parecido: a.parecido }
                }
                None => {
                    let Some(p) = paginas.get(i) else { continue };
                    let movimiento = Movimiento::escala(p.ancho / m.ancho, p.alto / m.alto);
                    Pareja { pagina: p, fichas: todas[i].clone(), movimiento, parecido: 0.0 }
                }
            };
            salida.push((m.numero, pareja));
        }
        salida
    }

    fn extraer_de(&self, archivo: &str, paginas: &[&Pagina], releer: &mut Relector) -> Registro {
        let parejas = self.emparejar(paginas);
        let campos = self
            .campos
            .iter()
            .map(|campo| {
                let Some(s) = situar(campo, &parejas) else {
                    return vacio(campo, campo.pagina, campo.zona, "el documento no tiene esa página");
                };
                let mut valor = leer_en(s.pareja.pagina, &s.pareja.fichas, &s.campo);
                let releible = !matches!(campo.tipo, TipoCampo::Casilla | TipoCampo::Firma) && controles_de(s.pareja.pagina, campo).is_empty();
                if releible
                    && valor.estado != Estado::Correcto
                    && s.pareja.pagina.error.is_none()
                    && let Some(otro) = releer_campo(&s, &valor, releer)
                    && mejor(&otro, &valor)
                {
                    valor = otro;
                }
                if let Some(aviso) = s.aviso.filter(|_| valor.estado == Estado::Correcto) {
                    valor.estado = Estado::Dudoso;
                    valor.motivo = Some(aviso.into());
                }
                valor
            })
            .collect();
        Registro {
            archivo: archivo.into(),
            plantilla: self.nombre.clone(),
            paginas: paginas.iter().map(|p| p.numero).collect(),
            ajuste: parejas.iter().map(|(_, p)| p.parecido).fold(0.0, f32::max),
            campos,
        }
    }
}

fn releer_campo(s: &Situado, valor: &Valor, releer: &mut Relector) -> Option<Valor> {
    let pagina = s.pareja.pagina;
    // El dato puede salirse del recuadro de la muestra: al releer solo este, quedaría cortado.
    let zona = if valor.texto.is_empty() { s.campo.zona } else { s.campo.zona.union(&valor.caja) };
    // Un recorte que parta una cifra daría otra que parece buena.
    let partidas = s.pareja.fichas.iter().filter(|f| cortada(&f.caja, &zona));
    let z = partidas.fold(zona, |z, f| {
        Rect::desde_bordes(z.x.min(f.caja.x), z.y, z.derecha().max(f.caja.derecha()), z.abajo())
    });
    // Un margen alrededor evita cortar letras; la etiqueta de dentro sigue ahí.
    let m = (0.25 * z.alto).clamp(3.0, 12.0);
    let borde = Rect::desde_bordes(
        (z.x - m).max(0.0),
        (z.y - m).max(0.0),
        (z.derecha() + m).min(pagina.ancho),
        (z.abajo() + m).min(pagina.alto),
    );
    if borde.ancho < 4.0 || borde.alto < 4.0 || pagina.origen == OrigenTexto::Digital && s.campo.tipo == TipoCampo::Tabla {
        return None;
    }
    let lineas = releer(pagina, borde)?;
    let mut fichas = Vec::new();
    fichas_de(&lineas, 0, false, &mut fichas);
    // El recorte no permite saber si la frase sigue ni reconocer una tabla.
    let campo = Campo { completo: false, zona, ..s.campo.clone() };
    let sin_tablas = Pagina { bloques: Vec::new(), ..pagina.clone() };
    Some(leer_en(&sin_tablas, &fichas, &campo))
}

/// Campo colocado en la página donde se va a leer.
struct Situado<'p, 'a> {
    pareja: &'p Pareja<'a>,
    campo: Campo,
    aviso: Option<&'static str>,
}

/// Recoloca un campo: primero con toda la página y después con su etiqueta.
fn situar<'p, 'a>(campo: &Campo, parejas: &'p [(u32, Pareja<'a>)]) -> Option<Situado<'p, 'a>> {
    let (_, propia) = parejas.iter().find(|(n, _)| *n == campo.pagina)?;
    let zona = propia.movimiento.rect(&campo.zona);
    // El mismo campo rellenable: está donde diga el PDF.
    let con_el_campo = std::iter::once(propia).chain(parejas.iter().map(|(_, p)| p));
    for pareja in con_el_campo {
        let lejos = |c: &&Control| (c.caja.centro().0 - zona.centro().0).hypot(c.caja.centro().1 - zona.centro().1);
        if let Some(c) = controles_de(pareja.pagina, campo).into_iter().min_by(|a, b| lejos(a).total_cmp(&lejos(b))) {
            let zona = if c.tipo == TipoControl::Opcion && campo.tipo != TipoCampo::Casilla { zona } else { c.caja };
            let campo = Campo { pagina: pareja.pagina.numero, zona, ..campo.clone() };
            return Some(Situado { pareja, campo, aviso: None });
        }
    }
    let encajada = propia.parecido > 0.0;
    let en = |pareja: &'p Pareja<'a>, dx: f32, dy: f32, etiqueta: Option<Rect>, aviso| {
        let mut campo = campo.clone();
        campo.pagina = pareja.pagina.numero;
        campo.zona = Rect { x: zona.x + dx, y: zona.y + dy, ..zona };
        if let Some(e) = &mut campo.etiqueta {
            e.caja = etiqueta.unwrap_or_else(|| propia.movimiento.rect(&e.caja));
        }
        Some(Situado { pareja, campo, aviso })
    };
    let sin_encajar = (!encajada).then_some("la página no se parece a la de la plantilla");
    let Some(etiqueta) = &campo.etiqueta else { return en(propia, 0.0, 0.0, None, sin_encajar) };
    let frase = claves(&etiqueta.texto);
    let prevista = propia.movimiento.rect(&etiqueta.caja);
    let desvio = |r: &Rect| (r.x - prevista.x, r.centro().1 - prevista.centro().1);
    let halladas = buscar_frase(&renglones(&propia.fichas), &frase);
    let perdida = halladas.is_empty().then_some("no se encuentra al lado el mismo texto que en la muestra");

    // En su sitio, con un pequeño desajuste.
    let alto = prevista.alto.clamp(6.0, 30.0);
    let cerca = halladas.iter().map(|r| (desvio(r), *r)).filter(|((dx, dy), _)| dx.abs() < 2.5 * alto && dy.abs() < 1.5 * alto);
    if let Some(((dx, dy), r)) = cerca.min_by(|a, b| a.0.0.hypot(a.0.1).total_cmp(&b.0.0.hypot(b.0.1))) {
        // La etiqueta empieza un poco antes o después según cómo la lea el OCR.
        let dx = if encajada && dx.abs() < 0.8 * alto { 0.0 } else { dx };
        return en(propia, dx, dy, Some(r), None);
    }
    // Más arriba o más abajo en la misma columna: la tabla de encima ha crecido.
    // Si la misma etiqueta sale varias veces, no se sabe cuál es.
    let mut columna = halladas.iter().map(|r| (desvio(r), *r)).filter(|((dx, _), _)| dx.abs() < 0.08 * propia.pagina.ancho);
    if let (Some(((dx, dy), r)), None) = (columna.next(), columna.next()) {
        // Las columnas de la tabla pueden ser más anchas sin que el dato se mueva a los lados.
        let texto_en = |dx: f32| {
            let z = Rect { x: zona.x + dx, y: zona.y + dy, ..zona };
            propia.fichas.iter().filter(|f| mismo_renglon(&f.caja, &r)).map(|f| f.caja.interseccion(&z)).sum::<f32>()
        };
        let dx = if texto_en(0.0) > texto_en(dx) { 0.0 } else { dx };
        return en(propia, dx, dy, Some(r), sin_encajar);
    }
    // En otro lugar, si no hay duda de que es esa.
    let larga = frase.iter().map(|c| c.chars().count()).sum::<usize>() >= 5;
    if larga {
        let todas: Vec<(&Pareja, Rect)> = parejas
            .iter()
            .flat_map(|(_, p)| buscar_frase(&renglones(&p.fichas), &frase).into_iter().map(move |r| (p, r)))
            .collect();
        if let [(pareja, r)] = todas[..] {
            let (dx, dy) = desvio(&r);
            return en(pareja, dx, dy, Some(r), Some("el dato está en otro lugar de la página"));
        }
    }
    en(propia, 0.0, 0.0, None, sin_encajar.or(perdida))
}
