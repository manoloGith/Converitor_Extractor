//! Pone en una página lo que se ha leído en una zona marcada por una persona.

use crate::{es_texto, id_libre, quitar_palabras};
use ce_modelo::{Bloque, Control, Linea, Pagina, Rect, TipoBloque, TipoControl};

/// Cambia lo que hay en `zona` por los bloques leídos y devuelve sus identificadores.
///
/// `en_lugar_de` es el bloque que se vuelve a leer: el primero de los nuevos
/// conserva su identificador, y así el aprendizaje sabe qué era antes. Los
/// controles, si se dan, sustituyen a los huecos y casillas impresos de la zona, pero
/// no a las firmas.
pub fn poner_zona(p: &mut Pagina, zona: &Rect, en_lugar_de: Option<&str>, mut nuevos: Vec<Bloque>, controles: Option<Vec<Control>>) -> Vec<String> {
    let solo_texto = nuevos.iter().all(|b| es_texto(b.tipo) || b.tipo == TipoBloque::Tabla);
    let suyo = p.bloques.iter().position(|b| Some(b.id.as_str()) == en_lugar_de);
    if let Some(i) = suyo {
        p.bloques.remove(i);
    }
    // Una foto dentro de un texto se queda; la que llena la zona es lo que se está corrigiendo.
    let sobra = |b: &Bloque| {
        let dibujo = matches!(b.tipo, TipoBloque::Imagen | TipoBloque::Sello | TipoBloque::Formula);
        dibujo && b.caja.dentro_de(zona) > 0.8 && !(solo_texto && b.caja.area() < 0.5 * zona.area())
    };
    let quitado = p.bloques.iter().position(sobra);
    p.bloques.retain(|b| !sobra(b));
    if solo_texto {
        let fotos: Vec<Rect> = p.bloques.iter().filter(|b| b.tipo == TipoBloque::Imagen && b.caja.dentro_de(zona) > 0.8).map(|b| b.caja).collect();
        if !fotos.is_empty() {
            nuevos.iter_mut().for_each(|b| quitar_de_fotos(b, &fotos));
            nuevos.retain(|b| b.tabla.is_some() || !b.lineas.is_empty());
        }
    }
    let leidas: Vec<Rect> = nuevos.iter().flat_map(Bloque::palabras).map(|w| w.caja).collect();
    let vaciado = quitar_palabras(p, zona, &leidas);
    let debajo = |b: &Bloque| b.caja.y > zona.y + 1.0 && b.caja.solape_x(zona) > 0.0;
    let sitio = suyo.or(quitado).or(vaciado).unwrap_or_else(|| {
        p.bloques
            .iter()
            .position(debajo)
            .or_else(|| p.bloques.iter().position(|b| b.caja.y > zona.y && b.caja.x >= zona.x))
            .unwrap_or(p.bloques.len())
    });
    let mut ids = Vec::new();
    for (i, mut b) in nuevos.into_iter().enumerate() {
        b.id = en_lugar_de.filter(|_| i == 0 && suyo.is_some()).map_or_else(|| id_libre(p), String::from);
        if b.tipo == TipoBloque::Titulo && b.nivel.is_none() {
            b.nivel = Some(nivel_parecido(p, &b));
        }
        ids.push(b.id.clone());
        p.bloques.insert((sitio + i).min(p.bloques.len()), b);
    }
    if let Some(nuevos) = controles {
        p.controles.retain(|c| !c.nombre.is_empty() || c.tipo == TipoControl::Firma || !zona.contiene(c.caja.centro()));
        poner_controles(p, nuevos);
    }
    ids
}

/// Añade huecos y casillas, salvo donde ya hay otros.
pub fn poner_controles(p: &mut Pagina, nuevos: impl IntoIterator<Item = Control>) {
    let pisa = |c: &Control, n: &Control| c.caja.interseccion(&n.caja) > 0.3 * c.caja.area().min(n.caja.area());
    for n in nuevos {
        if !p.controles.iter().any(|c| c.tipo != TipoControl::Firma && pisa(c, &n)) {
            p.controles.push(n);
        }
    }
}

fn quitar_de_fotos(b: &mut Bloque, fotos: &[Rect]) {
    let celdas = b.tabla.iter_mut().flat_map(|t| &mut t.celdas).map(|c| &mut c.lineas);
    for lineas in std::iter::once(&mut b.lineas).chain(celdas) {
        for l in lineas.iter_mut() {
            l.palabras.retain(|w| !fotos.iter().any(|f| f.contiene(w.caja.centro())));
            l.caja = Rect::envolver(l.palabras.iter().map(|w| &w.caja)).unwrap_or(l.caja);
        }
        lineas.retain(|l| !l.palabras.is_empty());
    }
}

/// Nivel del título de la página con la letra más parecida.
fn nivel_parecido(p: &Pagina, b: &Bloque) -> u8 {
    let letra = |ls: &[Linea]| ls.iter().map(|l| l.caja.alto).sum::<f32>() / ls.len().max(1) as f32;
    let mia = letra(&b.lineas);
    let otros = p.bloques.iter().filter(|o| o.tipo == TipoBloque::Titulo && !o.lineas.is_empty());
    let distancia = |o: &Bloque| (letra(&o.lineas) - mia).abs();
    otros.min_by(|x, y| distancia(x).total_cmp(&distancia(y))).and_then(|o| o.nivel).unwrap_or(2)
}
