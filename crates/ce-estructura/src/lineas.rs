use ce_modelo::{Alineacion, Linea, Palabra, Rect};

/// Agrupa palabras sueltas en líneas, de arriba abajo y de izquierda a derecha.
pub fn agrupar_en_lineas(mut palabras: Vec<Palabra>) -> Vec<Linea> {
    palabras.sort_by(|a, b| a.caja.centro().1.total_cmp(&b.caja.centro().1));
    let mut lineas: Vec<Linea> = Vec::new();
    for p in palabras {
        let cabe = |l: &Linea| {
            let comun = l.caja.solape_y(&p.caja);
            // Un superíndice o un signo bajo comparten línea aunque sean pequeños.
            // Una letra capital o una marca de agua, en cambio, ocupa varias líneas y no las une.
            let signo = !p.texto.contains(char::is_alphanumeric);
            comun > 0.5 * p.caja.alto.min(l.caja.alto)
                && p.caja.alto < 2.5 * l.caja.alto
                && l.caja.alto < if signo { 6.0 } else { 2.5 } * p.caja.alto
        };
        match lineas.iter_mut().rev().take(3).find(|l| cabe(l)) {
            Some(l) => {
                // La línea conserva la altura de su palabra más alta, sin ir creciendo sin fin.
                if l.palabras.iter().all(|q| q.caja.alto < p.caja.alto) {
                    l.caja = Rect { y: p.caja.y, alto: p.caja.alto, ..l.caja };
                }
                l.palabras.push(p);
            }
            None => lineas.push(Linea { caja: p.caja, palabras: vec![p] }),
        }
    }
    for l in &mut lineas {
        l.palabras.sort_by(|a, b| a.caja.x.total_cmp(&b.caja.x));
        l.caja = Rect::envolver(l.palabras.iter().map(|p| &p.caja)).unwrap_or_default();
    }
    lineas.sort_by(|a, b| a.caja.y.total_cmp(&b.caja.y));
    lineas
}

/// Deduce la alineación de unas líneas dentro del espacio disponible.
pub fn alineacion(lineas: &[Linea], espacio: &Rect) -> Alineacion {
    let Some(alto) = lineas.iter().map(|l| l.caja.alto).reduce(f32::max) else {
        return Alineacion::Izquierda;
    };
    let margen = 0.6 * alto;
    let variacion = |f: &dyn Fn(&Linea) -> f32, ls: &[Linea]| {
        let v = ls.iter().map(f);
        v.clone().fold(f32::MIN, f32::max) - v.fold(f32::MAX, f32::min)
    };
    let (izq, der) = (|l: &Linea| l.caja.x, |l: &Linea| l.caja.derecha());
    if lineas.len() >= 3 && variacion(&izq, &lineas[1..]) < margen {
        // En un párrafo justificado todas las líneas menos la última llegan al borde derecho.
        let justificado = variacion(&der, &lineas[..lineas.len() - 1]) < margen;
        return if justificado { Alineacion::Justificado } else { Alineacion::Izquierda };
    }
    let huecos = lineas.iter().map(|l| (l.caja.x - espacio.x, espacio.derecha() - l.caja.derecha()));
    let (i, d) = huecos.fold((f32::MAX, f32::MAX), |(i, d), (a, b)| (i.min(a), d.min(b)));
    let centrado = lineas.iter().all(|l| {
        ((l.caja.x - espacio.x) - (espacio.derecha() - l.caja.derecha())).abs() < 2.0 * margen
    });
    if centrado && i > 2.0 * margen {
        Alineacion::Centro
    } else if i > 3.0 * d.max(margen) && variacion(&der, lineas) < margen {
        Alineacion::Derecha
    } else {
        Alineacion::Izquierda
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn una_marca_de_agua_no_junta_renglones() {
        let palabra = |x, y, alto| Palabra {
            texto: "a".into(),
            caja: Rect { x, y, ancho: 40.0, alto },
            confianza: 1.0,
            estilo: None,
            texto_ocr: None,
            lecturas: vec![],
        };
        let lineas = agrupar_en_lineas(vec![
            palabra(0.0, 0.0, 150.0),
            palabra(50.0, 60.0, 12.0),
            palabra(100.0, 61.0, 12.0),
            palabra(50.0, 74.0, 12.0),
            palabra(50.0, 88.0, 12.0),
        ]);
        let mut palabras: Vec<usize> = lineas.iter().map(|l| l.palabras.len()).collect();
        palabras.sort();
        assert_eq!(palabras, [1, 1, 1, 2]);
    }
}
