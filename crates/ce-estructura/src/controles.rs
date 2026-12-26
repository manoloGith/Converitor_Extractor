//! Huecos de un formulario impreso: líneas y recuadros donde se escribe.

use crate::imagen::Segmento;
use crate::redondas::poner_letras;
use ce_modelo::{Bloque, Control, Palabra, Rect, TipoBloque, TipoControl};

/// Añade a los campos rellenables del PDF las casillas y los huecos impresos.
pub fn completar_controles(
    controles: &mut Vec<Control>,
    casillas: impl IntoIterator<Item = Control>,
    segmentos: &[Segmento],
    bloques: &[Bloque],
    ancho: f32,
) {
    let palabras: Vec<&Palabra> = bloques.iter().flat_map(Bloque::palabras).collect();
    let digitales = controles.len();
    let libre = |v: &[Control], r: &Rect| {
        let menor = |c: &Control| r.interseccion(&c.caja) > 0.3 * r.area().min(c.caja.area());
        !v[..digitales].iter().any(menor)
    };
    let (mut redondas, casillas): (Vec<Control>, Vec<Control>) = casillas.into_iter().partition(|c| c.tipo == TipoControl::Opcion);
    redondas.retain(|c| !palabras.iter().any(|p| es_letra(c, p)) && libre(controles, &c.caja));
    poner_letras(&mut redondas, &palabras);
    for c in casillas {
        // Un dibujo dentro de una palabra digital es una letra. Las cajas del OCR no son
        // tan exactas y a menudo abarcan la casilla de al lado: «□Nacimiento».
        let ocupada = palabras.iter().any(|p| {
            let letras = p.texto.chars().filter(|c| c.is_alphanumeric()).count();
            let cifra = letras == 1 && p.texto.chars().any(|c| c.is_ascii_digit());
            // Un cuadro mucho menor que las letras de al lado es parte de una de ellas.
            let junto = p.caja.y < c.caja.centro().1 && p.caja.abajo() > c.caja.centro().1 && p.caja.solape_x(&c.caja.ampliar(p.caja.alto)) > 0.0;
            if p.estilo.is_none() {
                return junto && letras >= 2 && c.caja.alto < if c.marcado { 0.45 } else { 0.4 } * p.caja.alto;
            }
            (cifra || letras >= 2) && p.caja.ampliar(1.0).contiene(c.caja.centro())
        });
        if !ocupada && libre(controles, &c.caja) {
            controles.push(c);
        }
    }
    controles.extend(redondas);
    for r in huecos(segmentos, bloques, &palabras, ancho) {
        if libre(controles, &r) && !controles[digitales..].iter().any(|c| r.interseccion(&c.caja) > 0.5 * r.area().min(c.caja.area())) {
            controles.push(Control {
                tipo: TipoControl::Hueco,
                caja: r,
                nombre: String::new(),
                valor: String::new(),
                marcado: false,
                confianza: 0.8,
            });
        }
    }
}

/// Un círculo dentro de una palabra es una «O». Junto al principio o al final puede ser
/// una casilla que el OCR ha pegado a su texto: «OSí».
fn es_letra(c: &Control, p: &Palabra) -> bool {
    let letras = p.texto.chars().filter(|c| c.is_alphanumeric()).count();
    let (x, y) = c.caja.centro();
    // «Ⓐ» en un PDF digital: el círculo es bastante mayor que la letra de dentro.
    let suelta = letras == 1 && (p.estilo.is_none() || c.caja.alto > 1.25 * p.caja.alto);
    if !p.caja.contiene((x, y)) || letras == 0 || suelta {
        return false;
    }
    let al_borde = x - p.caja.x < 1.2 * c.caja.ancho || p.caja.derecha() - x < 1.2 * c.caja.ancho;
    p.estilo.is_some() || !al_borde || c.caja.alto < 0.7 * p.caja.alto
}

fn huecos(segmentos: &[Segmento], bloques: &[Bloque], palabras: &[&Palabra], ancho: f32) -> Vec<Rect> {
    let en_tabla = |r: &Rect| {
        // Un impreso escaneado puede pasar entero por una imagen.
        let cerrado = |b: &Bloque| b.tipo == TipoBloque::Tabla || (b.tipo == TipoBloque::Imagen && b.caja.ancho < 0.6 * ancho);
        bloques.iter().any(|b| cerrado(b) && b.caja.ampliar(3.0).contiene(r.centro()))
    };
    let (horizontales, verticales): (Vec<&Segmento>, Vec<&Segmento>) = segmentos.iter().partition(|s| s.horizontal);
    let mut salida = Vec::new();

    // Recuadros sueltos para escribir dentro.
    let mut usados: Vec<Rect> = Vec::new();
    for a in &horizontales {
        for b in &horizontales {
            let alto = b.posicion - a.posicion;
            let mismos = (a.desde - b.desde).abs() < 4.0 && (a.hasta - b.hasta).abs() < 4.0;
            if !(10.0..45.0).contains(&alto) || !mismos || a.hasta - a.desde < 30.0 {
                continue;
            }
            let lado = |x: f32| verticales.iter().any(|v| (v.posicion - x).abs() < 4.0 && v.desde < a.posicion + 4.0 && v.hasta > b.posicion - 4.0);
            let r = Rect::desde_bordes(a.desde, a.posicion, a.hasta, b.posicion);
            if lado(a.desde) && lado(a.hasta) && !en_tabla(&r) {
                usados.push(r);
                salida.push(r.ampliar(-1.0));
            }
        }
    }

    for s in &horizontales {
        let (y, x0, x1) = (s.posicion, s.desde, s.hasta);
        let largo = x1 - x0;
        let linea = Rect { x: x0, y: y - 14.0, ancho: largo, alto: 15.0 };
        // Vale una línea con un tope a la izquierda, «|_____», pero no el borde de una tabla.
        let toca = |v: &&&Segmento| {
            let tope = (v.posicion - x0).abs() < 4.0 && v.hasta < y + 4.0 && v.desde > y - 30.0;
            v.desde < y + 3.0 && v.hasta > y - 3.0 && v.posicion > x0 - 4.0 && v.posicion < x1 + 4.0 && !tope
        };
        if largo < 30.0 || en_tabla(&linea) || usados.iter().any(|u| u.ampliar(2.0).contiene((x0 + largo / 2.0, y))) || verticales.iter().any(|v| toca(&v)) {
            continue;
        }
        let en_renglon = |p: &Palabra| {
            let c = p.caja.centro().1;
            c > y - 13.0 && c < y + 1.0
        };
        // La etiqueta va justo antes de la línea, o centrada debajo en las firmas.
        let antes = palabras.iter().filter(|p| en_renglon(p) && p.caja.derecha() < x0 + 5.0 && p.caja.derecha() > x0 - 25.0);
        let antes = antes.max_by(|a, b| a.caja.x.total_cmp(&b.caja.x));
        let encima: f32 = palabras.iter().filter(|p| en_renglon(p)).map(|p| p.caja.solape_x(&linea)).sum();
        // Texto subrayado: ocupa la línea entera.
        if encima > 0.85 * largo && !antes.is_some_and(|p| p.texto.ends_with(':')) {
            continue;
        }
        let debajo = Rect::envolver(
            palabras.iter().filter(|p| p.caja.y > y - 2.0 && p.caja.y < y + 9.0 && p.caja.solape_x(&linea.ampliar(20.0)) > 0.0).map(|p| &p.caja),
        );
        let firma = largo < 0.45 * ancho
            && debajo.is_some_and(|d| d.ancho < 1.3 * largo && (d.centro().0 - (x0 + x1) / 2.0).abs() < 0.15 * largo);
        if antes.is_some() || firma {
            salida.push(linea);
        }
    }

    // Líneas de puntos o de guiones bajos escritas como texto.
    for p in palabras {
        let total = p.texto.chars().count();
        let Some(inicio) = p.texto.chars().position(|c| matches!(c, '_' | '…')).or_else(|| p.texto.find(".....").map(|i| p.texto[..i].chars().count())) else {
            continue;
        };
        let relleno = p.texto.chars().skip(inicio).filter(|c| matches!(c, '_' | '…' | '.')).count();
        if relleno < 3 || relleno + inicio + 2 < total {
            continue;
        }
        let x = p.caja.x + p.caja.ancho * inicio as f32 / total as f32;
        let r = Rect::desde_bordes(x, p.caja.y - 2.0, p.caja.derecha(), p.caja.abajo() + 1.0);
        if r.ancho >= 20.0 && !salida.iter().any(|s| s.interseccion(&r) > 0.3 * r.area()) {
            salida.push(r);
        }
    }
    salida
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use ce_modelo::{Alineacion, Linea};

    fn bloque(x: f32, y: f32, texto: &str) -> Bloque {
        let caja = Rect { x, y, ancho: 5.0 * texto.chars().count() as f32, alto: 10.0 };
        let palabra = Palabra { texto: texto.into(), caja, confianza: 1.0, estilo: None, texto_ocr: None, lecturas: vec![] };
        Bloque {
            id: String::new(),
            tipo: TipoBloque::Parrafo,
            tipo_detectado: None,
            caja,
            confianza: 1.0,
            nivel: None,
            alineacion: Alineacion::Izquierda,
            lineas: vec![Linea { caja, palabras: vec![palabra] }],
            tabla: None,
            archivo_imagen: None,
        }
    }

    #[test]
    fn huecos_con_etiqueta_y_no_subrayados() {
        let h = |posicion: f32, desde: f32, hasta: f32| Segmento { horizontal: true, posicion, desde, hasta };
        let segmentos = [
            h(111.0, 92.0, 300.0),  // «Nombre: ______»
            h(211.0, 50.0, 125.0),  // un título subrayado
            h(400.0, 50.0, 550.0),  // un separador
            h(500.0, 100.0, 200.0), // encima de «Firma»
        ];
        let bloques = [bloque(50.0, 100.0, "Nombre:"), bloque(50.0, 200.0, "Observaciones 1"), bloque(138.0, 503.0, "Firma"), bloque(50.0, 600.0, "Edad:________")];
        let mut c = Vec::new();
        completar_controles(&mut c, [], &segmentos, &bloques, 595.0);
        let vistos: Vec<_> = c.iter().map(|c| (c.caja.x.round(), c.caja.derecha().round())).collect();
        assert_eq!(vistos, [(92.0, 300.0), (100.0, 200.0), (75.0, 115.0)]);
    }
}
