//! Encuentra las viñetas que el OCR no lee: no son letras y suele saltárselas.

use ce_modelo::{Palabra, Rect, es_marca_lista};
use image::RgbImage;

/// Devuelve una palabra «•» por cada renglón con un punto delante.
///
/// Una mancha suelta puede ser suciedad, así que solo valen si hay al menos dos
/// alineadas y del mismo tamaño. Las cajas están en píxeles de `imagen`.
pub fn buscar_vinetas(imagen: &RgbImage, renglones: &[Vec<Palabra>]) -> Vec<Palabra> {
    let halladas: Vec<(Rect, f32)> = renglones
        .iter()
        .filter_map(|r| {
            let primera = r.first().filter(|p| !es_marca_lista(&p.texto))?;
            // Delante de un importe suelto suele ser una mota o unas comillas de «ídem».
            if r.len() == 1 && !primera.texto.chars().any(char::is_alphabetic) {
                return None;
            }
            Some((punto_delante(imagen, &primera.caja)?, primera.caja.alto))
        })
        .collect();
    halladas
        .iter()
        .enumerate()
        .filter(|(i, (a, alto))| {
            halladas.iter().enumerate().any(|(j, (b, _))| {
                *i != j && (a.x - b.x).abs() < 0.4 * alto && (a.ancho - b.ancho).abs() < 0.2 * alto
            })
        })
        .map(|(_, (caja, _))| Palabra {
            texto: "•".into(),
            caja: *caja,
            confianza: 0.9,
            estilo: None,
            texto_ocr: None,
            lecturas: vec![],
        })
        .collect()
}

/// Una mancha redonda o cuadrada, sola, a la izquierda del renglón y a media altura.
fn punto_delante(imagen: &RgbImage, texto: &Rect) -> Option<Rect> {
    let h = texto.alto;
    let limite = |v: f32, maximo: u32| (v.max(0.0) as u32).min(maximo);
    let (x0, x1) = (limite(texto.x - 3.5 * h, imagen.width()), limite(texto.x, imagen.width()));
    let (y0, y1) = (limite(texto.y, imagen.height()), limite(texto.abajo(), imagen.height()));
    if h < 8.0 || ((x1.saturating_sub(x0)) as f32) < h || y1 <= y0 {
        return None;
    }
    let luz = |x: u32, y: u32| imagen.get_pixel(x, y).0.iter().map(|&v| i32::from(v)).sum::<i32>() / 3;
    let mut tonos: Vec<i32> = (y0..y1).flat_map(|y| (x0..x1).map(move |x| luz(x, y))).collect();
    let mitad = tonos.len() / 2;
    let papel = *tonos.select_nth_unstable(mitad).1;
    let tinta = |x: u32, y: u32| (luz(x, y) - papel).abs() > 70;
    let columna = |x: u32| (y0..y1).filter(|&y| tinta(x, y)).count();

    // Desde el texto hacia la izquierda: hueco, mancha y otro hueco.
    let mut x = x1;
    let mut avanzar = |con_tinta: bool| {
        let desde = x;
        while x > x0 && (columna(x - 1) > 0) == con_tinta {
            x -= 1;
        }
        (x, (desde - x) as f32)
    };
    avanzar(true); // El principio de la primera letra, si asoma.
    let (fin, hueco) = avanzar(false);
    let (inicio, ancho) = avanzar(true);
    let (_, margen) = avanzar(false);
    if hueco < 0.2 * h || margen < 0.4 * h {
        return None;
    }
    let filas: Vec<u32> = (y0..y1).filter(|&y| (inicio..fin).any(|x| tinta(x, y))).collect();
    let (arriba, abajo) = (*filas.first()?, *filas.last()? + 1);
    let alto = (abajo - arriba) as f32;
    let llenas = (inicio..fin).map(columna).sum::<usize>() as f32;
    let medida = 0.15 * h..0.6 * h;
    let centro = (arriba + abajo) as f32 / 2.0;
    let es_punto = medida.contains(&ancho)
        && medida.contains(&alto)
        && (0.6..1.7).contains(&(ancho / alto))
        && llenas > 0.55 * ancho * alto
        && (centro - texto.centro().1).abs() < 0.2 * h;
    // Con la altura del renglón, para que después no parezca una línea aparte.
    es_punto.then(|| Rect::desde_bordes(inicio as f32, texto.y, fin as f32, texto.abajo()))
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use image::Rgb;

    fn cuadro(imagen: &mut RgbImage, x: u32, y: u32, ancho: u32, alto: u32) {
        for (x, y) in (x..x + ancho).flat_map(|x| (y..y + alto).map(move |y| (x, y))) {
            imagen.put_pixel(x, y, Rgb([20; 3]));
        }
    }

    fn renglon(y: f32) -> Vec<Palabra> {
        let caja = Rect { x: 100.0, y, ancho: 60.0, alto: 20.0 };
        vec![Palabra { texto: "Pagar".into(), caja, confianza: 1.0, estilo: None, texto_ocr: None, lecturas: vec![] }]
    }

    #[test]
    fn encuentra_puntos_alineados_y_no_motas() {
        let mut imagen = RgbImage::from_pixel(300, 200, Rgb([245; 3]));
        let renglones = [renglon(20.0), renglon(60.0), renglon(100.0), renglon(140.0)];
        cuadro(&mut imagen, 75, 26, 8, 8);
        cuadro(&mut imagen, 75, 66, 8, 8);
        cuadro(&mut imagen, 60, 106, 7, 7); // Una mancha en otro sitio.
        cuadro(&mut imagen, 75, 142, 3, 16); // Un trozo de línea.
        let v = buscar_vinetas(&imagen, &renglones);
        assert_eq!(v.iter().map(|p| p.caja.y).collect::<Vec<_>>(), [20.0, 60.0]);
    }
}
