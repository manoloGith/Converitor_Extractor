//! Párrafos colocados donde estaban y con los mismos cambios de línea.

use super::numeracion::Marca;
use super::xml::{Letra, Texto, vigesimas};
use super::Creador;
use crate::aspecto::{Color, PaginaVista};
use crate::{CONFIANZA_DUDOSA, metricas};
use ce_modelo::{Alineacion, Linea, Palabra, Rect, Tramo, tramos_parrafo};

/// Espacio donde se escribe: la página, una columna o una celda.
#[derive(Clone, Copy)]
pub struct Region {
    pub x: f32,
    pub ancho: f32,
}

/// Cómo se escribe un grupo de renglones.
#[derive(Clone, Default)]
pub struct Formato {
    /// Estilo de Word.
    pub estilo: String,
    pub alineacion: Alineacion,
    pub fondo: Option<Color>,
    /// Los cambios de línea a propósito no parten el párrafo.
    pub unido: bool,
    pub lista: bool,
    /// Número de página: se escribe como campo que Word actualiza.
    pub numero_pagina: bool,
    /// Altura de la celda de la que no se puede pasar.
    pub suelo: Option<f32>,
}

/// Parte de la altura de un renglón que Word deja por encima de la línea de base.
const SOBRE_BASE: f32 = 0.8;
/// Error de medida que se admite al calcular dónde cambia de línea.
const HOLGURA: f32 = 0.004;

pub fn tamano(l: &Linea) -> f32 {
    let mayor = l.palabras.iter().filter_map(|p| p.estilo.as_ref()).map(|e| e.tamano).fold(0.0, f32::max);
    if mayor > 0.0 { mayor } else { 0.68 * l.caja.alto }
}

/// Anchura con la que Word escribirá un texto.
fn ancho_texto(texto: &str, p: &Palabra) -> f32 {
    let conocido = p.estilo.as_ref().and_then(|e| metricas::ancho_con_estilo(texto, e));
    conocido.unwrap_or_else(|| p.caja.ancho * texto.chars().count() as f32 / p.texto.chars().count().max(1) as f32)
}

fn ancho_espacio(p: &Palabra) -> f32 {
    p.estilo.as_ref().map_or(3.0, |e| metricas::ancho_con_estilo(" ", e).unwrap_or(0.26 * e.tamano))
}

/// Renglón escrito por Word: su anchura y cuántas letras tiene.
#[derive(Clone, Copy, Default, Debug)]
struct Renglon {
    ancho: f32,
    letras: f32,
    espacios: f32,
    /// Lo que ocuparía además la primera palabra del siguiente. Cero si el
    /// cambio de línea va escrito o es el último.
    siguiente: f32,
}

/// Cómo se consigue que Word cambie de línea donde lo hacía el original.
#[derive(Debug, PartialEq)]
struct Ajuste {
    /// Anchura disponible.
    ancho: f32,
    /// Separación añadida entre letras.
    separacion: f32,
    /// Qué impide que cada renglón coja la primera palabra del siguiente.
    finales: Vec<Final>,
}

/// Cómo acaba un renglón en el mismo sitio que el original.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Final {
    /// La palabra siguiente ya no cabe.
    Solo,
    /// Cabría por poco: se separan algo las letras. Al editar no estorba.
    Separado(f32),
    /// La siguiente es muy corta: se une a la que va detrás con un espacio de no
    /// separación, y las dos juntas ya no caben.
    Unido,
    /// Un cambio de línea escrito, cuando no hay otra forma.
    Escrito,
}

/// Separación entre letras que no se nota.
const SEPARACION_MAXIMA: f32 = 0.6;

/// Parte de cada espacio que Word puede encoger para meter otra palabra en un
/// renglón justificado.
const ENCOGE: f32 = 0.3;

/// Ajusta el párrafo para que tenga los mismos renglones que el original.
///
/// Un texto justificado conserva su anchura y junta las letras si no cabe. Otro
/// admite cualquier margen que respete los cambios de línea.
fn encajar(renglones: &[Renglon], original: f32, justificado: bool) -> Ajuste {
    let minimo = renglones.iter().map(|r| r.ancho).fold(0.0, f32::max) / (1.0 - HOLGURA);
    let con_siguiente = |r: &Renglon| (r.ancho + r.siguiente) / (1.0 + HOLGURA);
    let (ancho, separacion) = if justificado {
        let sobra = |r: &Renglon| (original * (1.0 - HOLGURA) - r.ancho) / r.letras.max(1.0);
        let t = renglones.iter().map(sobra).fold(0.0, f32::min);
        let separacion = ((t * 20.0).floor() / 20.0).max(-0.8);
        // Si ni así cabe, más vale salirse un poco que ocupar otro renglón.
        let necesario = renglones.iter().map(|r| r.ancho + separacion * r.letras).fold(0.0, f32::max);
        (original.max(necesario / (1.0 - HOLGURA)), separacion)
    } else {
        let maximo = renglones.iter().filter(|r| r.siguiente > 0.0).map(con_siguiente).fold(f32::MAX, f32::min);
        // Lejos de los dos límites, por si el equipo tiene otra versión de la fuente.
        (original.max(minimo + (0.4 * (maximo - minimo)).clamp(0.5, 4.0 + 0.03 * minimo)), 0.0)
    };
    let finales = renglones.iter().map(|r| {
        let encoge = if justificado { ENCOGE * r.espacios } else { 0.0 };
        let sobra = ancho - (con_siguiente(r) + separacion * r.letras - encoge);
        if r.siguiente <= 0.0 || sobra < 0.0 {
            return Final::Solo;
        }
        let extra = ((sobra + 0.3) / r.letras.max(1.0) * 20.0).ceil() / 20.0;
        let cabe = (r.ancho + (separacion + extra) * r.letras) / (1.0 - HOLGURA) <= ancho;
        if cabe && extra <= SEPARACION_MAXIMA {
            Final::Separado(extra)
        } else if justificado {
            Final::Unido
        } else {
            Final::Escrito
        }
    });
    Ajuste { ancho, separacion, finales: finales.collect() }
}

/// Distancia máxima de una línea al párrafo del que es borde.
const LEJOS: f32 = 24.0;

/// Sitio que ocupa un párrafo a lo ancho, para saber si una línea es su borde.
struct Lados {
    izquierda: f32,
    derecha: f32,
    /// Lo que necesita su texto.
    ancho: f32,
    unico: bool,
    centrado: bool,
    a_la_derecha: bool,
}

impl Lados {
    fn pega(&self, r: &Rect) -> bool {
        let (izquierda, derecha) = ((r.x - self.izquierda).abs() < 6.0, (r.derecha() - self.derecha).abs() < 6.0);
        if !self.unico {
            return izquierda && derecha;
        }
        // Un renglón solo puede ensancharse o estrecharse hasta donde llega la línea.
        let centro = (self.izquierda + self.derecha) / 2.0;
        r.ancho > 0.95 * self.ancho && match (self.centrado, self.a_la_derecha) {
            (true, _) => (r.centro().0 - centro).abs() < 4.0,
            (_, true) => derecha,
            _ => izquierda,
        }
    }
}

/// Corta los renglones en párrafos: donde hay un cambio de línea a propósito o
/// un renglón con huecos grandes, como en un formulario.
fn partir(lineas: &[Linea], unido: bool) -> Vec<&[Linea]> {
    let con_huecos: Vec<bool> = lineas.iter().map(|l| !huecos(l).is_empty() || con_relleno(l)).collect();
    let otro_tamano = |i: usize| {
        let razon = tamano(&lineas[i]) / tamano(&lineas[i - 1]);
        !(0.8..1.25).contains(&razon)
    };
    let mut cortes = vec![0];
    for t in tramos_parrafo(lineas) {
        let nuevo = t.separador == Some('\n') && !unido
            || t.linea > 0 && (con_huecos[t.linea] || con_huecos[t.linea - 1] || otro_tamano(t.linea));
        if t.linea > *cortes.last().unwrap_or(&0) && nuevo {
            cortes.push(t.linea);
        }
    }
    cortes.push(lineas.len());
    cortes.windows(2).filter(|w| w[0] < w[1]).map(|w| &lineas[w[0]..w[1]]).collect()
}

/// Tamaño de letra de un párrafo y distancia entre sus renglones.
fn medidas(v: &PaginaVista, lineas: &[Linea]) -> (f32, f32) {
    let letra = lineas.iter().map(tamano).fold(0.0, f32::max);
    let [primera, .., ultima] = lineas else { return (letra, 1.2 * letra) };
    let paso = (v.base(ultima) - v.base(primera)) / (lineas.len() - 1) as f32;
    (letra, paso.clamp(0.85 * letra, 4.0 * letra))
}

/// Dónde empieza el primer renglón, contando el espacio que Word deja encima.
pub fn comienzo(v: &PaginaVista, lineas: &[Linea], unido: bool) -> Option<f32> {
    let primera = lineas.first()?;
    let grupo = *partir(lineas, unido).first()?;
    Some(v.base(primera) - SOBRE_BASE * medidas(v, grupo).1)
}

/// Letra capital de un párrafo y sus renglones, con los que la rodean desde el margen.
pub fn con_capital(lineas: &[Linea]) -> Option<(&Palabra, Vec<Linea>)> {
    let (capital, resto) = lineas.split_first()?;
    let [letra] = &capital.palabras[..] else { return None };
    let al_lado = |l: &&Linea| capital.caja.contiene((letra.caja.centro().0, l.caja.centro().1)) && l.caja.x >= letra.caja.centro().0;
    let rodean = resto.iter().take_while(al_lado).count();
    if rodean < 2 || rodean == resto.len() || letra.texto.chars().count() > 2 || !letra.texto.contains(char::is_alphanumeric) {
        return None;
    }
    let mut resto = resto.to_vec();
    let margen = resto[rodean..].iter().map(|l| l.caja.x).fold(letra.caja.x, f32::min);
    for l in &mut resto[..rodean] {
        l.caja = Rect::desde_bordes(margen, l.caja.y, l.caja.derecha(), l.caja.abajo());
    }
    Some((letra, resto))
}

/// Renglón con puntos o rayas para rellenar a mano.
fn con_relleno(l: &Linea) -> bool {
    l.palabras.iter().any(|p| ["....", "____", "……"].iter().any(|r| p.texto.contains(r)))
}

/// Palabras que van muy separadas de la anterior: su posición en el renglón.
fn huecos(l: &Linea) -> Vec<usize> {
    let hueco = |i: usize| l.palabras[i].caja.x - l.palabras[i - 1].caja.derecha();
    let mayor = (1..l.palabras.len()).map(hueco).fold(0.0, f32::max);
    // Si todos son grandes y parecidos, es un renglón justificado con pocas palabras.
    // Los datos de los recuadros de un formulario también, pero están mucho más lejos.
    if l.palabras.len() > 2 && mayor < 6.0 * tamano(l) && (1..l.palabras.len()).all(|i| hueco(i) > 0.5 * mayor) {
        return Vec::new();
    }
    let limite = 2.5 * tamano(l);
    (1..l.palabras.len()).filter(|&i| hueco(i) > limite).collect()
}

impl Creador<'_> {
    pub fn letra(&self, v: &PaginaVista, p: &Palabra) -> Letra {
        Letra {
            estilo: p.estilo.clone(),
            subrayada: v.esta_subrayada(p),
            dudosa: self.opciones.resaltar_dudosas && p.confianza < CONFIANZA_DUDOSA,
            separacion: 0.0,
            escala: 0,
        }
    }

    /// Escribe unos renglones a partir de `cursor`, la altura ya ocupada, y la avanza.
    pub fn renglones(&mut self, v: &PaginaVista, lineas: &[Linea], f: &Formato, region: Region, cursor: &mut f32) -> String {
        let mut f = f.clone();
        if lineas.iter().any(|l| !huecos(l).is_empty()) {
            // Los huecos de un formulario no son de un texto justificado.
            f.alineacion = Alineacion::Izquierda;
        }
        let mut s = String::new();
        for grupo in partir(lineas, f.unido) {
            s += &self.parrafo(v, grupo, &f, region, cursor);
        }
        s
    }

    /// Letra capital, que Word rodea con los primeros renglones de `resto`.
    pub fn capital(&self, v: &PaginaVista, capital: &Palabra, resto: &[Linea], region: Region) -> String {
        let rodean = resto.iter().take_while(|l| l.caja.centro().1 < capital.caja.abajo()).count();
        let alto = medidas(v, resto).1 * rodean as f32;
        let mut letra = self.letra(v, capital);
        if let Some(e) = &mut letra.estilo {
            e.tamano = e.tamano.min(1.2 * alto);
        }
        let mut texto = Texto::default();
        texto.anadir(&capital.texto, &letra);
        format!(
            "<w:p><w:pPr><w:keepNext/><w:framePr w:dropCap=\"drop\" w:lines=\"{rodean}\" w:hSpace=\"40\" w:wrap=\"around\" \
             w:vAnchor=\"text\" w:hAnchor=\"text\"/><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"{}\" w:lineRule=\"exact\"/>\
             <w:ind w:left=\"{}\"/><w:textAlignment w:val=\"baseline\"/></w:pPr>{}</w:p>",
            vigesimas(alto), vigesimas(capital.caja.x - region.x).max(0), texto.terminar()
        )
    }

    fn parrafo(&mut self, v: &PaginaVista, lineas: &[Linea], f: &Formato, region: Region, cursor: &mut f32) -> String {
        // La marca de lista la escribe Word.
        let marca = lineas[0].palabras.first().filter(|_| f.lista && lineas[0].palabras.len() > 1).and_then(|p| Marca::leer(&p.texto));
        let mut propias: Vec<Linea>;
        let mut lineas = lineas;
        let x_marca = lineas[0].caja.x;
        if marca.is_some() {
            propias = lineas.to_vec();
            propias[0].palabras.remove(0);
            propias[0].caja.x = propias[0].palabras[0].caja.x;
            propias[0].caja.ancho = lineas[0].caja.derecha() - propias[0].caja.x;
            lineas = &propias;
        }

        // Altura: todos los renglones a la misma distancia, la media del original.
        let n = lineas.len();
        let primera = v.base(&lineas[0]);
        let (letra, paso) = medidas(v, lineas);
        // Un renglón suelto muy pegado al de arriba se aprieta para no bajar.
        let paso = if n == 1 { paso.min((primera - *cursor) / SOBRE_BASE).max(0.8 * letra) } else { paso };
        // En una tabla apretada, los renglones se juntan para no agrandar la fila.
        let paso = f.suelo.map_or(paso, |suelo| paso.min((suelo - *cursor) / n as f32).max(0.7 * letra));
        let margen = f.suelo.map_or(f32::MAX, |suelo| suelo - *cursor - paso * n as f32);
        let antes = vigesimas((primera - SOBRE_BASE * paso - *cursor).min(margen)).max(0);
        let paso = vigesimas(paso);
        *cursor += (antes + paso * n as i32) as f32 / 20.0;
        self.medidas.desvios.push((*cursor - paso as f32 / 20.0 * (n as f32 - SOBRE_BASE) - primera).abs());

        let tramos = tramos_parrafo(lineas);
        // Letra más estrecha o más separada que la de la fuente elegida.
        let (mut medido, mut calculado, mut letras) = (0.0, 0.0, 0.0);
        for t in tramos.iter().filter(|t| t.texto.chars().count() >= 3 && t.texto == t.palabra.texto) {
            medido += t.palabra.caja.ancho;
            // La caja de una palabra leída por OCR es la de su tinta, que no llega a
            // los bordes de la primera y la última letra.
            let bordes = if t.palabra.confianza < 1.0 { 0.1 * t.palabra.estilo.as_ref().map_or(0.0, |e| e.tamano) } else { 0.0 };
            calculado += ancho_texto(t.texto, t.palabra) - bordes;
            letras += t.texto.chars().count() as f32;
        }
        let proporcion = if letras >= 3.0 && calculado > 0.0 { medido / calculado } else { 1.0 };
        // Word solo admite porcentajes enteros.
        let escala = if proporcion < 0.97 { (proporcion.max(0.4) * 100.0).floor() / 100.0 } else { 1.0 };
        let espaciado = if proporcion > 1.04 && letras >= 5.0 && f.suelo.is_none() { ((medido - calculado) / letras * 20.0).round() / 20.0 } else { 0.0 };

        // Anchura de cada renglón tal como lo escribirá Word.
        let mut renglones = vec![Renglon::default(); n];
        for (i, t) in tramos.iter().enumerate() {
            let partida = tramos.get(i + 1).is_some_and(|s| s.separador.is_none());
            let r = &mut renglones[t.linea];
            if r.letras > 0.0 {
                r.ancho += ancho_espacio(t.palabra);
                r.espacios += ancho_espacio(t.palabra);
                r.letras += 1.0;
            }
            r.ancho += ancho_texto(t.texto, t.palabra) + if partida { ancho_texto("-", t.palabra) } else { 0.0 };
            r.letras += t.texto.chars().count() as f32;
        }
        for r in &mut renglones {
            r.ancho = r.ancho * escala + espaciado * r.letras;
            r.espacios *= escala;
        }
        let mut pendientes = vec![true; n];
        for t in tramos.iter().filter(|t| t.linea > 0) {
            let r = &mut renglones[t.linea - 1];
            if std::mem::take(&mut pendientes[t.linea]) && t.separador != Some('\n') {
                let espacio = if t.separador.is_some() { ancho_espacio(t.palabra) } else { 0.0 };
                r.siguiente = (ancho_texto(t.texto, t.palabra) + espacio) * escala + espaciado * t.texto.chars().count() as f32;
            }
        }

        let izquierda = lineas[1.min(n - 1)..].iter().map(|l| l.caja.x).fold(f32::MAX, f32::min);
        let derecha = lineas.iter().map(|l| l.caja.derecha()).fold(0.0, f32::max);
        let centro = (lineas.iter().map(|l| l.caja.x).fold(f32::MAX, f32::min) + derecha) / 2.0;
        let sangria = if n > 1 { lineas[0].caja.x - izquierda } else { 0.0 };
        let centrado = f.alineacion == Alineacion::Centro
            && lineas.iter().all(|l| (l.caja.centro().0 - centro).abs() < 0.8 * letra);
        let a_la_derecha = f.alineacion == Alineacion::Derecha;
        let sangria = if centrado || a_la_derecha || sangria.abs() < 0.3 * letra { 0.0 } else { sangria };
        if !centrado && !a_la_derecha {
            renglones[0].ancho += sangria;
        }
        // Con una o dos palabras por renglón, no hay espacios que repartir.
        let justificado = f.alineacion == Alineacion::Justificado && n > 1 && tramos.len() > 2 * n;
        let Ajuste { mut ancho, separacion, finales } = encajar(&renglones, derecha - izquierda, justificado);
        if n == 1 {
            // Un solo renglón: se deja sitio de sobra para que no se parta.
            let palabras = &lineas[0].palabras;
            let saltos: f32 = huecos(&lineas[0]).iter().map(|&i| palabras[i].caja.x - palabras[i - 1].caja.derecha()).sum();
            ancho = renglones[0].ancho * 1.12 + saltos + 1.0;
        }
        let porcentaje = if escala < 1.0 { (escala * 100.0).round() as u16 } else { 0 };
        let retoque = Letra { separacion: separacion + espaciado, escala: porcentaje, ..Default::default() };

        // Sangrías desde los bordes de la región.
        let (ini, fin) = (region.x, region.x + region.ancho);
        let (mut sangria_izq, mut sangria_der, alineacion) = if centrado {
            // Word centra entre las dos sangrías.
            let medio = if n == 1 { (centro - ini).min(fin - centro).max(ancho / 2.0) } else { ancho / 2.0 };
            (centro - medio - ini, fin - centro - medio, "center")
        } else if a_la_derecha {
            (if n == 1 { (derecha - ancho - ini).min(0.0) } else { derecha - ancho - ini }, fin - derecha, "right")
        } else {
            let sobra = fin - izquierda - ancho;
            (izquierda - ini, if n == 1 { sobra.min(0.0) } else { sobra }, if justificado { "both" } else { "left" })
        };

        // Las líneas que tiene justo encima o debajo son sus bordes.
        let mut antes = antes;
        let mut bordes = String::new();
        if f.suelo.is_none() {
            let abajo = *cursor;
            let arriba = abajo - (paso * n as i32) as f32 / 20.0;
            let cabe = Lados { izquierda: ini + sangria_izq + sangria.min(0.0), derecha: fin - sangria_der, ancho, unico: n == 1, centrado, a_la_derecha };
            let encima = (arriba - (antes as f32 / 20.0).min(LEJOS)).min(arriba - 0.5) - 0.5..arriba + 2.0;
            for (lado, zona) in [("top", encima), ("bottom", abajo - 2.0..abajo + 0.6 * letra)] {
                let Some(i) = self.reglas.iter().position(|(r, _)| zona.contains(&r.y) && cabe.pega(r)) else { continue };
                let (r, [rojo, verde, azul]) = self.reglas[i];
                let separacion = if lado == "top" { arriba - r.y } else { r.y - abajo }.round().max(0.0);
                let borde = format!("<w:{lado} w:val=\"single\" w:sz=\"6\" w:space=\"{separacion}\" w:color=\"{rojo:02X}{verde:02X}{azul:02X}\"/>");
                if n == 1 {
                    if !bordes.is_empty() && (r.x - ini - sangria_izq).abs() + (fin - r.derecha() - sangria_der).abs() > 6.0 {
                        continue;
                    }
                    (sangria_izq, sangria_der) = (if centrado || a_la_derecha { r.x - ini } else { sangria_izq }, if a_la_derecha { sangria_der } else { fin - r.derecha() });
                }
                self.reglas.remove(i);
                bordes += &borde;
                if lado == "top" {
                    antes = (antes - vigesimas(separacion + 0.75)).max(0);
                } else {
                    *cursor += separacion + 0.75;
                }
            }
        }
        self.medidas.huecos += antes as f32 / 20.0;
        let antes = (antes as f32 * self.plan.huecos).round() as i32;
        let paso = (paso as f32 * self.plan.renglones).round() as i32;

        let mut p = String::from("<w:p><w:pPr>");
        if !f.estilo.is_empty() {
            p += &format!("<w:pStyle w:val=\"{}\"/>", f.estilo);
        }
        let mut primera_linea = sangria;
        if let Some(m) = &marca {
            let lista = self.paquete.numeracion.lista(m);
            p += &format!("<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"{lista}\"/></w:numPr>");
            primera_linea = x_marca - izquierda;
        }
        if !bordes.is_empty() {
            p += &format!("<w:pBdr>{bordes}</w:pBdr>");
        }
        if let Some(c) = f.fondo {
            p += &format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{:02X}{:02X}{:02X}\"/>", c[0], c[1], c[2]);
        }
        let posiciones: Vec<usize> = if justificado || centrado { Vec::new() } else { huecos(&lineas[0]) };
        let mut paradas: Vec<f32> = posiciones.iter().map(|&i| lineas[0].palabras[i].caja.x).collect();
        if marca.is_some() {
            paradas.insert(0, lineas[0].caja.x);
        }
        if !paradas.is_empty() {
            p += "<w:tabs>";
            for x in paradas {
                p += &format!("<w:tab w:val=\"left\" w:pos=\"{}\"/>", vigesimas(x - ini));
            }
            p += "</w:tabs>";
        }
        p += &format!("<w:spacing w:before=\"{antes}\" w:after=\"0\" w:line=\"{paso}\" w:lineRule=\"exact\"/>");
        let (clave, valor) = if primera_linea < 0.0 { ("hanging", -primera_linea) } else { ("firstLine", primera_linea) };
        p += &format!(
            "<w:ind w:left=\"{}\" w:right=\"{}\" w:{clave}=\"{}\"/><w:jc w:val=\"{alineacion}\"/>",
            vigesimas(sangria_izq), vigesimas(sangria_der), vigesimas(valor)
        );
        if let (Some(_), Some(palabra)) = (&marca, lineas[0].palabras.first()) {
            p += &self.letra(v, palabra).propiedades();
        }
        p += "</w:pPr>";
        p += &std::mem::take(&mut self.anclados);
        p += &self.texto(v, &tramos, &retoque, &finales, &posiciones, f.numero_pagina);
        p + "</w:p>"
    }

    fn texto(&self, v: &PaginaVista, tramos: &[Tramo], retoque: &Letra, finales: &[Final], huecos: &[usize], mut numero: bool) -> String {
        let mut texto = Texto::default();
        let mut en_linea = (0, 0);
        for t in tramos {
            en_linea = if t.linea == en_linea.0 { (t.linea, en_linea.1 + 1) } else { (t.linea, 1) };
            let cambia = en_linea.1 == 1 && t.linea > 0;
            let extra = if let Final::Separado(extra) = finales[t.linea] { extra } else { 0.0 };
            let letra = Letra { separacion: retoque.separacion + extra, escala: retoque.escala, ..self.letra(v, t.palabra) };
            match t.separador {
                _ if t.linea == 0 && huecos.contains(&(en_linea.1 - 1)) => texto.marca("<w:tab/>"),
                Some('\n') => texto.marca("<w:br/>"),
                Some(_) if cambia && finales[t.linea - 1] == Final::Escrito => texto.marca("<w:br/>"),
                Some(_) if en_linea.1 == 2 && t.linea > 0 && finales[t.linea - 1] == Final::Unido => {
                    texto.anadir("\u{a0}", &Letra { subrayada: false, ..letra.clone() });
                }
                Some(_) => texto.anadir(" ", &Letra { subrayada: false, ..letra.clone() }),
                // Guion que solo se ve si la palabra sigue partida ahí.
                None if cambia => texto.marca("<w:softHyphen/>"),
                None => {}
            }
            if numero && !t.texto.is_empty() && t.texto.bytes().all(|b| b.is_ascii_digit()) {
                // Solo el primer número: en «3 de 8» el otro es el total.
                numero = false;
                texto.anadir("", &letra);
                texto.marca("<w:fldChar w:fldCharType=\"begin\"/>");
                texto.marca("<w:instrText xml:space=\"preserve\"> PAGE </w:instrText>");
                texto.marca("<w:fldChar w:fldCharType=\"separate\"/>");
                texto.anadir(t.texto, &letra);
                texto.marca("<w:fldChar w:fldCharType=\"end\"/>");
            } else {
                texto.anadir(t.texto, &letra);
            }
        }
        texto.terminar()
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn r(ancho: f32, siguiente: f32) -> Renglon {
        Renglon { ancho, letras: 50.0, espacios: 30.0, siguiente }
    }

    #[test]
    fn no_toca_nada_si_ya_cabe() {
        let a = encajar(&[r(195.0, 30.0), r(100.0, 0.0)], 200.0, true);
        assert_eq!(a, Ajuste { ancho: 200.0, separacion: 0.0, finales: vec![Final::Solo; 2] });
    }

    #[test]
    fn junta_las_letras_si_no_cabe() {
        let a = encajar(&[r(203.0, 30.0), r(100.0, 0.0)], 200.0, true);
        assert!(a.ancho == 200.0 && a.separacion < 0.0 && 203.0 + 50.0 * a.separacion <= 200.0);
    }

    #[test]
    fn mueve_el_margen_si_no_esta_justificado() {
        let a = encajar(&[r(203.0, 30.0), r(100.0, 0.0)], 200.0, false);
        assert!(a.separacion == 0.0 && (204.0..230.0).contains(&a.ancho) && a.finales == [Final::Solo; 2]);
    }

    #[test]
    fn acaba_los_renglones_donde_word_no_lo_haria() {
        // Cabe por poco, sobre todo si Word encoge los espacios.
        assert_eq!(encajar(&[r(180.0, 25.0), r(190.0, 40.0), r(90.0, 0.0)], 200.0, true).finales, [Final::Separado(0.15), Final::Solo, Final::Solo]);
        assert_eq!(encajar(&[r(100.0, 20.0), r(200.0, 0.0)], 200.0, false).finales, [Final::Escrito, Final::Solo]);
    }
}
