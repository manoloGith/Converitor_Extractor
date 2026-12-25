//! Operaciones de imagen: inclinación, giros y líneas dibujadas.

use ce_modelo::Enderezado;
use image::{GrayImage, Rgb, RgbImage, imageops};

/// Línea recta dibujada en la página: borde de tabla, subrayado o separador.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segmento {
    pub horizontal: bool,
    /// Coordenada fija: `y` si es horizontal, `x` si es vertical.
    pub posicion: f32,
    pub desde: f32,
    pub hasta: f32,
}

impl Segmento {
    pub fn desplazar(self, x: f32, y: f32) -> Self {
        let (a_traves, a_lo_largo) = if self.horizontal { (y, x) } else { (x, y) };
        Self { posicion: self.posicion + a_traves, desde: self.desde + a_lo_largo, hasta: self.hasta + a_lo_largo, ..self }
    }
    pub fn escalar(self, f: f32) -> Self {
        Self { posicion: self.posicion * f, desde: self.desde * f, hasta: self.hasta * f, ..self }
    }
}

/// Mapa de tinta: píxeles claramente más oscuros que su entorno.
struct Tinta {
    ancho: usize,
    alto: usize,
    datos: Vec<bool>,
}

impl Tinta {
    fn nueva(gris: &GrayImage) -> Self {
        let (ancho, alto) = (gris.width() as usize, gris.height() as usize);
        let px = gris.as_raw();
        let mut suma = vec![0u32; (ancho + 1) * (alto + 1)];
        for y in 0..alto {
            let mut fila = 0u32;
            for x in 0..ancho {
                fila += u32::from(px[y * ancho + x]);
                suma[(y + 1) * (ancho + 1) + x + 1] = suma[y * (ancho + 1) + x + 1] + fila;
            }
        }
        const R: usize = 12;
        const CONTRASTE: u32 = 18;
        let mut datos = vec![false; ancho * alto];
        for y in 0..alto {
            let (y0, y1) = (y.saturating_sub(R), (y + R + 1).min(alto));
            for x in 0..ancho {
                let (x0, x1) = (x.saturating_sub(R), (x + R + 1).min(ancho));
                let s = |x: usize, y: usize| suma[y * (ancho + 1) + x];
                let total = s(x1, y1) + s(x0, y0) - s(x0, y1) - s(x1, y0);
                let n = ((x1 - x0) * (y1 - y0)) as u32;
                datos[y * ancho + x] = (u32::from(px[y * ancho + x]) + CONTRASTE) * n < total;
            }
        }
        Self { ancho, alto, datos }
    }

    fn en(&self, x: usize, y: usize) -> bool {
        self.datos[y * self.ancho + x]
    }
}

/// Calcula cuántos grados está inclinada la página en sentido horario, hasta ±6°.
///
/// Prueba varios ángulos y elige el que mejor alinea la tinta en filas.
pub fn estimar_inclinacion(imagen: &RgbImage) -> f32 {
    let f = 900.0 / imagen.width().max(imagen.height()) as f32;
    let pequena = if f < 1.0 {
        let (w, h) = ((imagen.width() as f32 * f) as u32, (imagen.height() as f32 * f) as u32);
        imageops::thumbnail(imagen, w.max(1), h.max(1))
    } else {
        imagen.clone()
    };
    let tinta = Tinta::nueva(&imageops::grayscale(&pequena));
    let puntos: Vec<(f32, f32)> = (0..tinta.alto)
        .flat_map(|y| (0..tinta.ancho).map(move |x| (x, y)))
        .filter(|&(x, y)| tinta.en(x, y))
        .map(|(x, y)| (x as f32, y as f32))
        .collect();
    if puntos.len() < 200 {
        return 0.0;
    }
    let margen = tinta.ancho as f32 * 0.12;
    let nitidez = |grados: f32| -> f64 {
        let t = grados.to_radians().tan();
        let mut filas = vec![0u32; tinta.alto + 2 * margen as usize + 2];
        for &(x, y) in &puntos {
            filas[(y - x * t + margen).max(0.0) as usize] += 1;
        }
        filas.windows(2).map(|w| (f64::from(w[0]) - f64::from(w[1])).powi(2)).sum()
    };
    let mejor = |centro: f32, radio: i32, paso: f32| {
        (-radio..=radio)
            .map(|i| centro + i as f32 * paso)
            .map(|g| (g, nitidez(g)))
            .fold((0.0, f64::MIN), |a, b| if b.1 > a.1 { b } else { a })
    };
    let (grueso, _) = mejor(0.0, 24, 0.25);
    let (fino, puntuacion) = mejor(grueso, 6, 0.05);
    // Solo se corrige si mejora de verdad: girar siempre pierde algo de nitidez.
    if fino.abs() < 0.12 || puntuacion < nitidez(0.0) * 1.05 { 0.0 } else { fino }
}

/// Endereza la imagen: primero los cuartos de vuelta y luego la inclinación.
pub fn enderezar(imagen: RgbImage, giro: Enderezado) -> RgbImage {
    let imagen = match giro.cuartos % 4 {
        1 => imageops::rotate90(&imagen),
        2 => imageops::rotate180(&imagen),
        3 => imageops::rotate270(&imagen),
        _ => imagen,
    };
    if giro.grados == 0.0 {
        return imagen;
    }
    let (w, h) = imagen.dimensions();
    let solo_grados = Enderezado { cuartos: 0, grados: giro.grados };
    RgbImage::from_fn(w, h, |x, y| {
        let (ox, oy) = solo_grados.a_original((x as f32, y as f32), w as f32, h as f32);
        imageops::interpolate_bilinear(&imagen, ox, oy).unwrap_or(Rgb([255; 3]))
    })
}

/// Busca las líneas rectas de la página. El resultado va en píxeles.
pub fn buscar_segmentos(imagen: &RgbImage, ppp: f32) -> Vec<Segmento> {
    let tinta = Tinta::nueva(&imageops::grayscale(imagen));
    let mut segmentos = en_direccion(&tinta, true, ppp);
    segmentos.extend(en_direccion(&tinta, false, ppp));
    segmentos
}

fn en_direccion(tinta: &Tinta, horizontal: bool, ppp: f32) -> Vec<Segmento> {
    let (largo, grosor) = if horizontal { (tinta.ancho, tinta.alto) } else { (tinta.alto, tinta.ancho) };
    let en = |a: usize, b: usize| if horizontal { tinta.en(a, b) } else { tinta.en(b, a) };
    // Un borde vertical puede medir solo lo que una fila; uno horizontal es más largo.
    let minimo = (ppp * if horizontal { 0.3 } else { 0.16 }) as usize;
    let hueco_maximo = (ppp * 0.02).ceil() as usize;
    let grosor_maximo = (ppp * 0.05).ceil() as usize;

    // Una línea es una cadena de tramos en filas seguidas. Si la página está algo
    // curvada, baja o sube despacio y cada fila solo contiene una parte.
    let mut abiertas: Vec<Traza> = Vec::new();
    let mut cerradas: Vec<Traza> = Vec::new();
    for b in 1..grosor.saturating_sub(1) {
        // Tramos de esta fila, admitiendo un píxel de desvío y pequeños cortes.
        let (mut inicio, mut fin, mut tinta_real) = (None, 0usize, 0usize);
        for a in 0..=largo {
            let hay = a < largo && (en(a, b) || en(a, b - 1) || en(a, b + 1));
            if hay {
                inicio.get_or_insert(a);
                fin = a;
                tinta_real += 1;
            } else if let Some(i) = inicio
                && (a == largo || a - fin > hueco_maximo)
            {
                if fin - i >= minimo && tinta_real * 100 >= (fin - i) * 92 {
                    match abiertas.iter_mut().find(|t| t.sigue(b, i, fin, hueco_maximo)) {
                        Some(t) => t.tramos.push((b, i, fin)),
                        None => abiertas.push(Traza { tramos: vec![(b, i, fin)] }),
                    }
                }
                inicio = None;
                tinta_real = 0;
            }
        }
        let (siguen, acaban): (Vec<_>, Vec<_>) = abiertas.into_iter().partition(|t| t.ultima() + 1 > b);
        abiertas = siguen;
        cerradas.extend(acaban);
    }
    cerradas.extend(abiertas);

    cerradas
        .into_iter()
        .filter_map(|t| {
            let (desde, hasta) = t.extremos();
            // El grosor medio incluye los dos píxeles de margen de la búsqueda.
            let area: usize = t.tramos.iter().map(|(_, i, f)| f - i).sum();
            if area > (grosor_maximo + 2) * (hasta - desde) {
                return None;
            }
            // Una línea corta con tinta a ambos lados es texto. Las largas no hace
            // falta comprobarlas, y pueden tener letras pegadas.
            let larga = (hasta - desde) as f32 > ppp;
            let separacion = (ppp * 0.025).ceil() as usize + 1;
            let recta = t.recta();
            let ocupacion = |signo: f32| {
                let lado = |a: usize| recta(a as f32) + signo * (separacion + area / (hasta - desde) / 2) as f32;
                let con_tinta = (desde..hasta)
                    .filter(|&a| lado(a) >= 0.0 && (lado(a) as usize) < grosor && en(a, lado(a) as usize));
                con_tinta.count() as f32 / (hasta - desde) as f32
            };
            let (antes, despues) = (ocupacion(-1.0), ocupacion(1.0));
            (larga || (antes.min(despues) < 0.2 && antes.max(despues) < 0.6)).then(|| Segmento {
                horizontal,
                posicion: recta((desde + hasta) as f32 / 2.0),
                desde: desde as f32,
                hasta: hasta as f32,
            })
        })
        .collect()
}

/// Tramos `(fila, desde, hasta)` que forman una misma línea dibujada.
struct Traza {
    tramos: Vec<(usize, usize, usize)>,
}

impl Traza {
    fn ultima(&self) -> usize {
        self.tramos[self.tramos.len() - 1].0
    }

    /// Si un tramo de la fila `b` toca a los de esta fila o la anterior.
    fn sigue(&self, b: usize, desde: usize, hasta: usize, hueco: usize) -> bool {
        self.tramos
            .iter()
            .rev()
            .take_while(|(f, _, _)| f + 1 >= b)
            .any(|&(_, i, f)| desde <= f + hueco && i <= hasta + hueco)
    }

    fn extremos(&self) -> (usize, usize) {
        let desde = self.tramos.iter().map(|t| t.1).min().unwrap_or(0);
        let hasta = self.tramos.iter().map(|t| t.2).max().unwrap_or(0);
        (desde, hasta.max(desde + 1))
    }

    /// Recta que mejor pasa por el centro de los tramos.
    fn recta(&self) -> impl Fn(f32) -> f32 + use<> {
        let puntos = || {
            self.tramos.iter().map(|&(b, i, f)| (f64::from((f - i) as u32), (i + f) as f64 / 2.0, b as f64))
        };
        let n: f64 = puntos().map(|(p, _, _)| p).sum();
        let (mx, my) = puntos().fold((0.0, 0.0), |(x, y), (p, a, b)| (x + p * a / n, y + p * b / n));
        let (sxy, sxx) = puntos()
            .fold((0.0, 0.0), |(xy, xx), (p, a, b)| (xy + p * (a - mx) * (b - my), xx + p * (a - mx).powi(2)));
        let m = if sxx > 0.0 { sxy / sxx } else { 0.0 };
        move |a| (my + m * (f64::from(a) - mx)) as f32
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn pagina_con_renglones() -> RgbImage {
        let mut im = RgbImage::from_pixel(800, 1000, Rgb([250; 3]));
        for renglon in 0..20 {
            for x in (80..720).filter(|x| x % 12 < 8) {
                for y in 0..10 {
                    im.put_pixel(x, 100 + renglon * 40 + y, Rgb([20; 3]));
                }
            }
        }
        im
    }

    #[test]
    fn mide_y_corrige_la_inclinacion() {
        let recta = pagina_con_renglones();
        assert_eq!(estimar_inclinacion(&recta), 0.0);
        for grados in [-3.0f32, 1.5] {
            // Enderezar con el ángulo contrario equivale a inclinar la página.
            let torcida = enderezar(recta.clone(), Enderezado { cuartos: 0, grados: -grados });
            let medida = estimar_inclinacion(&torcida);
            assert!((medida - grados).abs() < 0.15, "{grados}: {medida}");
            let otra = enderezar(torcida, Enderezado { cuartos: 0, grados: medida });
            assert_eq!(estimar_inclinacion(&otra), 0.0);
        }
    }

    #[test]
    fn encuentra_lineas_y_no_confunde_texto() {
        assert!(buscar_segmentos(&pagina_con_renglones(), 100.0).iter().all(|s| !s.horizontal));
        let mut im = RgbImage::from_pixel(600, 400, Rgb([245; 3]));
        for x in 50..550 {
            im.put_pixel(x, 200, Rgb([90; 3]));
        }
        for y in 100..300 {
            im.put_pixel(50, y, Rgb([90; 3]));
        }
        let s = buscar_segmentos(&im, 150.0);
        assert_eq!(s.len(), 2, "{s:?}");
        assert!(s[0].horizontal && (s[0].posicion - 200.0).abs() <= 1.0 && s[0].hasta - s[0].desde > 490.0);
    }

    #[test]
    fn sigue_una_linea_curvada() {
        let mut im = RgbImage::from_pixel(1200, 200, Rgb([245; 3]));
        for x in 50..1150u32 {
            let y = 100 + (x - 50) / 90;
            im.put_pixel(x, y, Rgb([60; 3]));
            im.put_pixel(x, y + 1, Rgb([60; 3]));
        }
        let s = buscar_segmentos(&im, 200.0);
        assert_eq!(s.len(), 1, "{s:?}");
        assert!(s[0].hasta - s[0].desde > 1080.0);
    }
}
