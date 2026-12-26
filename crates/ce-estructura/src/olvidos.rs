//! Renglones que se ven en la imagen y que el OCR no ha leído.

use crate::imagen::Tinta;
use ce_modelo::Rect;
use image::{RgbImage, imageops};

/// Busca hileras de letras que no están en ninguna de las cajas leídas.
///
/// Todo va en píxeles y las cajas, ceñidas a la tinta con [`cenir`]. El detector del OCR a veces deja sin leer un renglón entero
/// que toca un marco o empieza por una casilla.
pub fn renglones_sin_leer(imagen: &RgbImage, leidas: &[Rect], ppp: f32) -> Vec<Rect> {
    let tinta = Tinta::nueva(&imageops::grayscale(imagen));
    let (minimo, maximo) = (0.025 * ppp, 0.25 * ppp);
    let mut letras: Vec<Rect> = trazos(&tinta)
        .into_iter()
        .filter(|r| r.alto >= minimo && r.alto <= maximo && r.ancho <= 6.0 * r.alto)
        .filter(|r| !leidas.iter().any(|l| esta_leido(r, l)))
        .collect();
    letras.sort_by(|a, b| a.x.total_cmp(&b.x));

    // Cada hilera guarda su caja, su última letra y cuántas lleva.
    let mut hileras: Vec<(Rect, Rect, usize)> = Vec::new();
    for l in letras {
        let sigue = |(_, ultima, _): &&mut (Rect, Rect, usize)| {
            let alto = ultima.alto.max(l.alto);
            l.x - ultima.derecha() < 1.6 * alto && ultima.solape_y(&l) > 0.4 * ultima.alto.min(l.alto)
        };
        match hileras.iter_mut().filter(sigue).min_by(|a, b| (l.x - a.1.derecha()).total_cmp(&(l.x - b.1.derecha()))) {
            Some((caja, ultima, n)) => {
                *caja = Rect::envolver([&*caja, &l]).unwrap_or(l);
                // Un punto o una coma no marcan la altura del renglón.
                *ultima = if l.alto > 0.5 * ultima.alto { l } else { Rect { ancho: l.derecha() - ultima.x, ..*ultima } };
                *n += 1;
            }
            None => hileras.push((l, l, 1)),
        }
    }
    hileras.into_iter().filter(|(c, _, n)| *n >= 3 && c.ancho > 1.5 * c.alto).map(|(c, ..)| c).collect()
}

/// Si un trazo es de un renglón leído, con su caja ceñida a la tinta.
pub fn esta_leido(trazo: &Rect, leida: &Rect) -> bool {
    leida.ampliar(2.0).contiene(trazo.centro())
}

/// Ajusta el alto de una caja, en píxeles, al renglón que tiene en el centro.
///
/// La caja de un renglón que el OCR ve inclinado abarca parte de los vecinos. Si solo se
/// distingue una raya, como con letras claras encima de un marco, se deja como está.
pub fn cenir(imagen: &RgbImage, caja: &Rect) -> Rect {
    let (y0, filas) = tinta_por_fila(imagen, caja);
    let alto = filas.len();
    // Tramos de filas seguidas con tinta: (tinta, desde, hasta).
    let mut tramos: Vec<(usize, usize, usize)> = Vec::new();
    for (i, n) in filas.into_iter().enumerate().filter(|(_, n)| *n > 0) {
        match tramos.last_mut() {
            // La tilde o el punto de la i quedan a una o dos filas de su letra.
            Some(t) if i - t.2 <= 1 + alto / 16 => (t.0, t.2) = (t.0 + n, i),
            _ => tramos.push((n, i, i)),
        }
    }
    let raya = |t: &(usize, usize, usize)| {
        let gruesa = t.2 - t.1 + 1;
        gruesa <= 1 + alto / 8 && t.0 as f32 > 0.9 * caja.ancho * gruesa as f32
    };
    tramos.retain(|t| !raya(t));
    let maximo = tramos.iter().map(|t| t.0).max().unwrap_or(0);
    let centro = alto as i64;
    let lejos = |t: &&(usize, usize, usize)| if t.1 as i64 * 2 <= centro && centro <= t.2 as i64 * 2 { 0 } else { ((t.1 + t.2) as i64 - centro).abs() };
    // Una mota o una línea de puntos no es un renglón.
    let Some(&(_, desde, hasta)) = tramos.iter().filter(|t| t.0 * 4 > maximo).min_by_key(lejos) else { return *caja };
    let y = y0 as f32 + desde as f32 - 1.0;
    Rect { y, alto: (hasta - desde) as f32 + 3.0, ..*caja }
}

/// Quita de un renglón ceñido las tildes y los rabos, que tocan los renglones vecinos.
pub fn franja_de_letras(imagen: &RgbImage, renglon: &Rect) -> Rect {
    let (y0, filas) = tinta_por_fila(imagen, renglon);
    let corte = filas.iter().max().map_or(0, |m| m / 3);
    let densa = |n: &usize| *n > corte;
    match (filas.iter().position(densa), filas.iter().rposition(densa)) {
        (Some(a), Some(b)) if b - a > 3 => Rect { y: (y0 as usize + a) as f32, alto: (b + 1 - a) as f32, ..*renglon },
        _ => *renglon,
    }
}

/// Fila de una zona con menos tinta.
pub fn fila_mas_clara(imagen: &RgbImage, zona: &Rect) -> f32 {
    let (y0, filas) = tinta_por_fila(imagen, zona);
    let medio = filas.len() as i64 / 2;
    let mejor = (0..filas.len()).min_by_key(|&i| (filas[i], (i as i64 - medio).abs()));
    mejor.map_or(zona.centro().1, |i| y0 as f32 + i as f32 + 0.5)
}

/// Primera fila de una zona y cuántos píxeles de tinta hay en cada una.
fn tinta_por_fila(imagen: &RgbImage, zona: &Rect) -> (u32, Vec<usize>) {
    let limite = |v: f32, maximo: u32| v.clamp(0.0, maximo as f32) as u32;
    let (x0, x1) = (limite(zona.x, imagen.width()), limite(zona.derecha(), imagen.width()));
    let (y0, y1) = (limite(zona.y, imagen.height()), limite(zona.abajo(), imagen.height()));
    if x1 <= x0 || y1 <= y0 {
        return (y0, Vec::new());
    }
    let recorte = imageops::grayscale(&*imageops::crop_imm(imagen, x0, y0, x1 - x0, y1 - y0));
    let (claro, oscuro) = recorte.as_raw().iter().fold((0, 255), |(a, b), &v| (v.max(a), v.min(b)));
    let corte = ((u16::from(claro) + u16::from(oscuro)) / 2) as u8;
    (y0, recorte.rows().map(|f| f.filter(|p| p[0] < corte).count()).collect())
}

/// Caja de cada dibujo de tinta unido.
fn trazos(tinta: &Tinta) -> Vec<Rect> {
    let (ancho, alto) = (tinta.ancho, tinta.alto);
    let mut visto = vec![false; ancho * alto];
    let mut pendientes = Vec::new();
    let mut salida = Vec::new();
    for inicio in 0..ancho * alto {
        if visto[inicio] || !tinta.en(inicio % ancho, inicio / ancho) {
            continue;
        }
        visto[inicio] = true;
        pendientes.push(inicio);
        let (mut x0, mut y0, mut x1, mut y1) = (ancho, alto, 0, 0);
        while let Some(i) = pendientes.pop() {
            let (x, y) = (i % ancho, i / ancho);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            for v in y.saturating_sub(1)..=(y + 1).min(alto - 1) {
                for u in x.saturating_sub(1)..=(x + 1).min(ancho - 1) {
                    let j = v * ancho + u;
                    if !visto[j] && tinta.en(u, v) {
                        visto[j] = true;
                        pendientes.push(j);
                    }
                }
            }
        }
        salida.push(Rect::desde_bordes(x0 as f32, y0 as f32, (x1 + 1) as f32, (y1 + 1) as f32));
    }
    salida
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Un renglón de «letras» de 6 × 14 píxeles.
    fn renglon(imagen: &mut RgbImage, x: u32, y: u32, letras: u32) -> Rect {
        for i in 0..letras {
            for (dx, dy) in (0..6).flat_map(|dx| (0..14).map(move |dy| (dx, dy))) {
                imagen.put_pixel(x + 10 * i + dx, y + dy, image::Rgb([0; 3]));
            }
        }
        Rect { x: x as f32, y: y as f32, ancho: (10 * letras - 4) as f32, alto: 14.0 }
    }

    #[test]
    fn solo_devuelve_los_renglones_sin_leer() {
        let mut imagen = RgbImage::from_pixel(400, 200, image::Rgb([255; 3]));
        let leido = renglon(&mut imagen, 20, 20, 20);
        let olvidado = renglon(&mut imagen, 20, 60, 20);
        // Un marco y una mota no son renglones.
        (0..380).for_each(|x| imagen.put_pixel(x, 120, image::Rgb([0; 3])));
        renglon(&mut imagen, 300, 150, 1);
        assert_eq!(renglones_sin_leer(&imagen, &[leido], 200.0), [olvidado]);
        assert!(renglones_sin_leer(&imagen, &[leido, olvidado], 200.0).is_empty());
    }

    #[test]
    fn cine_la_caja_al_renglon_del_centro() {
        let mut imagen = RgbImage::from_pixel(300, 100, image::Rgb([255; 3]));
        renglon(&mut imagen, 20, 10, 20);
        let suyo = renglon(&mut imagen, 20, 40, 20);
        let caja = cenir(&imagen, &Rect { y: 18.0, alto: 48.0, ..suyo });
        assert!(caja.y >= 38.0 && caja.abajo() <= 57.0, "{caja:?}");
        assert_eq!(franja_de_letras(&imagen, &caja), suyo);
    }

    #[test]
    fn no_cine_la_caja_a_la_raya_de_un_marco() {
        let mut imagen = RgbImage::from_pixel(300, 100, image::Rgb([255; 3]));
        // Letras amarillas, que no se distinguen junto a una raya negra.
        for (x, y) in (20..120).step_by(10).flat_map(|x| (20..34).map(move |y| (x, y))) {
            imagen.put_pixel(x, y, image::Rgb([255, 230, 120]));
        }
        (0..300).for_each(|x| (40..42).for_each(|y| imagen.put_pixel(x, y, image::Rgb([0; 3]))));
        let caja = Rect { x: 18.0, y: 15.0, ancho: 104.0, alto: 28.0 };
        assert_eq!(cenir(&imagen, &caja), caja);
    }
}
