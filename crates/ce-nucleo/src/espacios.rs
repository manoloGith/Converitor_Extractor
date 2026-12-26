//! Separa las palabras que el OCR lee pegadas cuando la imagen confirma el hueco.

use ce_aprendizaje::cortes;
use ce_modelo::{Palabra, Rect};
use image::RgbImage;

/// Las cajas de las palabras están en píxeles de `imagen`.
pub fn separar_pegadas(imagen: &RgbImage, palabras: Vec<Palabra>) -> Vec<Palabra> {
    let mut salida = Vec::with_capacity(palabras.len());
    for p in palabras {
        separar(imagen, p, &mut salida);
    }
    salida
}

fn separar(imagen: &RgbImage, p: Palabra, salida: &mut Vec<Palabra>) {
    let primera = p.texto.chars().take_while(|c| !c.is_alphanumeric()).count();
    let nucleo = p.texto.trim_matches(|c: char| !c.is_alphanumeric());
    let posibles = cortes(nucleo);
    let hueco = (!posibles.is_empty()).then(|| hueco_mayor(imagen, &p.caja)).flatten();
    let total = p.texto.chars().count();
    let letras = nucleo.chars().count();
    let corte = hueco.and_then(|(h, destaca)| {
        let letra = p.caja.ancho / total as f32;
        // Las letras no miden todas lo mismo: el hueco cae cerca, no justo ahí.
        let lejos = |c: usize| (((h.0 + h.1) / 2.0 - p.caja.x) / letra - c as f32).abs();
        posibles
            .into_iter()
            .filter(|&(c, _)| lejos(c + primera) < 1.6)
            .max_by(|a, b| (a.1 - lejos(a.0 + primera)).total_cmp(&(b.1 - lejos(b.0 + primera))))
            // «lleno» también podría ser «lle no»: con trozos cortos se pide un hueco claro.
            .filter(|&(c, _)| c.min(letras - c) > 3 || destaca)
            .map(|(c, _)| (c + primera, h))
    });
    let Some((corte, (x0, x1))) = corte else { return salida.push(p) };
    let byte = p.texto.char_indices().nth(corte).map_or(p.texto.len(), |(i, _)| i);
    let parte = |texto: &str, x0: f32, x1: f32| Palabra {
        texto: texto.into(),
        caja: Rect::desde_bordes(x0, p.caja.y, x1, p.caja.abajo()),
        lecturas: vec![],
        ..p.clone()
    };
    salida.push(parte(&p.texto[..byte], p.caja.x, x0));
    // En lo que queda puede faltar otro espacio.
    separar(imagen, parte(&p.texto[byte..], x1, p.caja.derecha()), salida);
}

/// El hueco en blanco más ancho de una palabra, si es mayor que los que hay entre
/// letras, y si destaca con claridad.
fn hueco_mayor(imagen: &RgbImage, caja: &Rect) -> Option<((f32, f32), bool)> {
    let (ancho, alto) = imagen.dimensions();
    let (x0, x1) = (caja.x.max(0.0) as u32, (caja.derecha() as u32).min(ancho));
    // Sin el borde de la caja, donde asoman las líneas vecinas.
    let margen = caja.alto * 0.15;
    let (y0, y1) = ((caja.y + margen).max(0.0) as u32, ((caja.abajo() - margen) as u32).min(alto));
    if x1 <= x0 + 8 || y1 <= y0 + 4 {
        return None;
    }
    let luz = |x: u32, y: u32| {
        let p = imagen.get_pixel(x, y);
        (i32::from(p[0]) + i32::from(p[1]) * 2 + i32::from(p[2])) / 4
    };
    let mut tonos: Vec<i32> = (y0..y1).flat_map(|y| (x0..x1).map(move |x| luz(x, y))).collect();
    tonos.sort_unstable();
    // El papel es el tono más común; la tinta, el extremo más alejado.
    let papel = tonos[tonos.len() * if tonos[tonos.len() / 2] > 128 { 7 } else { 3 } / 10];
    let contraste = (papel - tonos[tonos.len() / 50]).max(tonos[tonos.len() * 49 / 50] - papel);
    if contraste < 40 {
        return None;
    }
    let vacia = |x: u32| (y0..y1).filter(|&y| (luz(x, y) - papel).abs() * 5 > contraste * 2).count() <= 1;
    let mut huecos: Vec<(u32, u32)> = Vec::new();
    let mut inicio = None;
    for x in x0..x1 {
        match (vacia(x), inicio) {
            (true, None) => inicio = Some(x),
            (false, Some(i)) => {
                // El blanco del principio no separa nada.
                if i > x0 {
                    huecos.push((i, x));
                }
                inicio = None;
            }
            _ => {}
        }
    }
    huecos.sort_by_key(|h| h.0 as i64 - h.1 as i64);
    let ancho_de = |i: usize| huecos.get(i).map_or(0.0, |h| (h.1 - h.0) as f32);
    let supera = |del_alto: f32, veces: f32| {
        ancho_de(0) >= caja.alto * del_alto && ancho_de(0) >= ancho_de(1) * veces
    };
    supera(0.12, 1.3).then(|| ((huecos[0].0 as f32, huecos[0].1 as f32), supera(0.17, 1.6)))
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use image::Rgb;

    /// Dibuja un palote por letra; los espacios dejan un hueco.
    fn palabra(texto: &str, dibujo: &str) -> (RgbImage, Palabra) {
        let mut imagen = RgbImage::from_pixel(400, 40, Rgb([250; 3]));
        let mut x = 5;
        for c in dibujo.chars() {
            if c == ' ' {
                x += 8;
                continue;
            }
            for (dx, y) in (0..3).flat_map(|dx| (10..30).map(move |y| (dx, y))) {
                imagen.put_pixel(x + dx, y, Rgb([20; 3]));
            }
            x += 6;
        }
        let caja = Rect { x: 3.0, y: 6.0, ancho: x as f32 - 3.0, alto: 28.0 };
        (imagen, Palabra { texto: texto.into(), caja, confianza: 0.9, estilo: None, texto_ocr: None, lecturas: vec![] })
    }

    fn partes(texto: &str, dibujo: &str) -> Vec<String> {
        let (imagen, p) = palabra(texto, dibujo);
        separar_pegadas(&imagen, vec![p]).into_iter().map(|p| p.texto).collect()
    }

    #[test]
    fn separa_solo_si_hay_hueco() {
        assert_eq!(partes("(deDesarrollo,", "(de Desarrollo,"), ["(de", "Desarrollo,"]);
        assert_eq!(partes("deDesarrollo", "deDesarrollo"), ["deDesarrollo"]);
        assert_eq!(partes("Sacatepéquez", "Saca tepéquez"), ["Sacatepéquez"]);
    }
}
