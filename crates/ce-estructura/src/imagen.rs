//! Operaciones de imagen: inclinación, giros y líneas dibujadas.

use serde::{Deserialize, Serialize};
use crate::redondas::buscar_redondas;
use ce_modelo::{Control, Enderezado, Rect, TipoControl};
use image::{GrayImage, Rgb, RgbImage, imageops};

/// Línea recta dibujada en la página: borde de tabla, subrayado o separador.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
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
#[derive(Clone)]
pub(crate) struct Tinta {
    pub(crate) ancho: usize,
    pub(crate) alto: usize,
    datos: Vec<bool>,
}

impl Tinta {
    pub(crate) fn borrar(&mut self, r: &Rect) {
        let limite = |v: f32, n: usize| (v.max(0.0) as usize).min(n);
        let (x0, x1) = (limite(r.x, self.ancho), limite(r.derecha().ceil(), self.ancho));
        for y in limite(r.y, self.alto)..limite(r.abajo().ceil(), self.alto) {
            self.datos[y * self.ancho + x0..y * self.ancho + x1].fill(false);
        }
    }

    pub(crate) fn nueva(gris: &GrayImage) -> Self {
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

    pub(crate) fn en(&self, x: usize, y: usize) -> bool {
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
    let gris = imageops::grayscale(imagen);
    let tinta = Tinta::nueva(&gris);
    let mut segmentos = Vec::new();
    for horizontal in [true, false] {
        let seguidos = en_direccion(&gris, &tinta, horizontal, false, ppp);
        // Los puntos de una línea también se ven como línea seguida donde están más juntos.
        let cerca = ppp * 0.03;
        let nueva = |p: &Segmento| {
            !seguidos.iter().any(|s| (s.posicion - p.posicion).abs() < cerca && s.desde < p.hasta && p.desde < s.hasta)
        };
        segmentos.extend(en_direccion(&gris, &tinta, horizontal, true, ppp).into_iter().filter(nueva));
        segmentos.extend(seguidos);
    }
    segmentos
}

/// Cuánto más oscura es una línea que lo que tiene a los lados, en desviaciones típicas.
///
/// En una trama de puntos o un fondo sucio salen alineaciones casuales que apenas se
/// distinguen de su alrededor. `linea` da la posición de la línea en cada punto.
fn contraste(gris: &GrayImage, horizontal: bool, (desde, hasta): (usize, usize), linea: &dyn Fn(f32) -> f32, separacion: f32) -> f32 {
    // Media y desviación de los píxeles que van en paralelo a la línea, a esa distancia.
    let tira = |distancia: f32| {
        let (mut n, mut suma, mut cuadrados) = (0.0f32, 0.0, 0.0);
        for a in desde..hasta {
            let b = (linea(a as f32) + distancia).round();
            let (x, y) = if horizontal { (a as f32, b) } else { (b, a as f32) };
            if x >= 0.0 && y >= 0.0 && x < gris.width() as f32 && y < gris.height() as f32 {
                let v = f32::from(gris.get_pixel(x as u32, y as u32)[0]);
                (n, suma, cuadrados) = (n + 1.0, suma + v, cuadrados + v * v);
            }
        }
        let media = suma / n.max(1.0);
        (media, (cuadrados / n.max(1.0) - media * media).max(0.0).sqrt())
    };
    let oscura = (-1..=1).map(|d| tira(d as f32).0).fold(f32::MAX, f32::min);
    // Basta con distinguirse por un lado: el borde de una franja oscura solo es claro por fuera.
    let (antes, despues) = (tira(-separacion), tira(separacion));
    let (claro, desviacion) = if antes.0 > despues.0 { antes } else { despues };
    (claro - oscura) / desviacion.max(4.0)
}

/// Si las rayas o los puntos se repiten siempre a la misma distancia.
fn es_regular(tinta: impl Iterator<Item = bool>) -> bool {
    let mut antes = false;
    let mut inicios = Vec::new();
    for (i, hay) in tinta.enumerate() {
        if hay && !antes {
            inicios.push(i);
        }
        antes = hay;
    }
    let pasos: Vec<f32> = inicios.windows(2).map(|w| (w[1] - w[0]) as f32).collect();
    // El paso puede no ser un número entero de píxeles, y al escanear se borra algún punto.
    let con_paso = |paso: f32| {
        let vale = |p: &&f32| (1..=8).any(|k| (**p - k as f32 * paso).abs() <= 0.6);
        pasos.iter().filter(vale).count() * 100 >= pasos.len() * 75
    };
    pasos.len() >= 6 && (8..=48).any(|cuartos| con_paso(cuartos as f32 / 4.0))
}

fn en_direccion(gris: &GrayImage, tinta: &Tinta, horizontal: bool, punteadas: bool, ppp: f32) -> Vec<Segmento> {
    let (largo, grosor) = if horizontal { (tinta.ancho, tinta.alto) } else { (tinta.alto, tinta.ancho) };
    let en = |a: usize, b: usize| if horizontal { tinta.en(a, b) } else { tinta.en(b, a) };
    // Un borde vertical puede medir solo lo que una fila; uno horizontal es más largo.
    let minimo = match (horizontal, punteadas) {
        (true, false) => 0.3,
        (true, true) => 0.9,
        (false, false) => 0.16,
        (false, true) => 0.2,
    };
    let minimo = (ppp * minimo) as usize;
    // De una línea punteada se ve más o menos la mitad.
    let visible = if punteadas { 40..92 } else { 92..101 };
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
                let largo = fin - i;
                if largo >= minimo && visible.contains(&(tinta_real * 100 / largo).min(100)) {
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
            let medio = recta((desde + hasta) as f32 / 2.0);
            let ocupacion = |signo: f32| {
                let lado = |a: usize| recta(a as f32) + signo * (separacion + area / (hasta - desde) / 2) as f32;
                let con_tinta = (desde..hasta)
                    .filter(|&a| lado(a) >= 0.0 && (lado(a) as usize) < grosor && en(a, lado(a) as usize));
                con_tinta.count() as f32 / (hasta - desde) as f32
            };
            let (antes, despues) = (ocupacion(-1.0), ocupacion(1.0));
            // Los puntos de una línea punteada solo se distinguen del texto si no hay nada al lado.
            let limpia = if punteadas {
                let regular = |linea: &dyn Fn(f32) -> f32| {
                    es_regular((desde..hasta).map(|a| {
                        let b = linea(a as f32).round();
                        (-1..=1).map(|d| b + d as f32).any(|b| b >= 0.0 && (b as usize) < grosor && en(a, b as usize))
                    }))
                };
                antes.max(despues) < 0.05 && (regular(&recta) || regular(&|_| medio))
            } else {
                larga || (antes.min(despues) < 0.2 && antes.max(despues) < 0.6)
            };
            // Las letras pegadas pueden torcer la recta: se prueba también sin inclinación.
            let contraste = |linea: &dyn Fn(f32) -> f32| contraste(gris, horizontal, (desde, hasta), linea, separacion as f32);
            (limpia && contraste(&|_| medio).max(contraste(&recta)) > 0.9).then_some(Segmento {
                horizontal,
                posicion: medio,
                desde: desde as f32,
                hasta: hasta as f32,
            })
        })
        .collect()
}

/// Busca casillas impresas, cuadradas y redondas, y mira si están marcadas. Las
/// cajas van en píxeles.
///
/// Una casilla cuadrada es un cuadro suelto de 6,5 a 24 puntos: los de una cuadrícula
/// comparten sus lados con los vecinos y no cuentan. Las redondas salen como
/// [`TipoControl::Opcion`].
pub fn buscar_casillas(imagen: &RgbImage, ppp: f32) -> Vec<Control> {
    let gris = imageops::grayscale(imagen);
    let tinta = Tinta::nueva(&gris);
    let (minimo, maximo) = ((ppp * 0.09) as usize, (ppp * 0.33) as usize);
    let dibujos = dibujos_sueltos(&tinta);
    // Tinta en un punto, con un píxel de margen a los lados.
    let cerca = |x: usize, y: usize| {
        (y.saturating_sub(1)..=(y + 1).min(tinta.alto - 1))
            .any(|y| (x.saturating_sub(1)..=(x + 1).min(tinta.ancho - 1)).any(|x| tinta.en(x, y)))
    };
    // Entre una mota de suciedad y una marca clara hay una franja dudosa.
    let casilla = |caja: Rect| {
        let relleno = parte_escrita(&gris, &caja);
        Control {
            tipo: TipoControl::Casilla,
            caja,
            nombre: String::new(),
            valor: String::new(),
            marcado: relleno >= 0.055,
            confianza: if (0.03..0.08).contains(&relleno) { 0.6 } else { 0.97 },
        }
    };
    let mut salida: Vec<Control> = cuadros_sueltos(&tinta, &dibujos, minimo, maximo)
        .into_iter()
        // Un cuadro relleno de color es la leyenda de un gráfico.
        .filter(|c| parte_escrita(&gris, c) < 0.85)
        .map(casilla)
        .collect();
    // Los que tocan otra cosa, como una equis que se sale, se buscan por sus lados.
    for y in 1..tinta.alto.saturating_sub(minimo + 1) {
        let mut x = 0;
        while x < tinta.ancho {
            let en_fila = |x: usize| tinta.en(x, y) || tinta.en(x, y - 1);
            if !en_fila(x) {
                x += 1;
                continue;
            }
            let inicio = x;
            while x < tinta.ancho && en_fila(x) {
                x += 1;
            }
            let lado = x - inicio;
            if !(minimo..=maximo).contains(&lado) {
                continue;
            }
            let ya = |c: &Control| c.caja.ampliar(3.0).contiene((inicio as f32 + lado as f32 / 2.0, y as f32));
            if salida.iter().any(ya) {
                continue;
            }
            let (x0, x1) = (inicio, x - 1);
            let columna = |x: usize, h: usize| (y..=y + h).filter(|&y| cerca(x, y)).count() * 100 >= (h + 1) * 92;
            let base = |h: usize| (x0..=x1).filter(|&x| cerca(x, y + h)).count() * 100 >= (x1 - x0 + 1) * 92;
            let (h0, h1) = (lado * 4 / 5, (lado * 17 / 10).min(tinta.alto - y - 2));
            // El borde de abajo tiene grosor: vale el último renglón que lo cumple.
            let Some(h) = (h0..=h1).rev().find(|&h| base(h)) else { continue };
            if !columna(x0, h) || !columna(x1, h) {
                continue;
            }
            let c = Rect::desde_bordes(x0 as f32, y as f32, x1 as f32, (y + h) as f32);
            if !es_cuadrado_suelto(&tinta, &c) {
                continue;
            }
            salida.push(casilla(c));
        }
    }
    salida.extend(buscar_redondas(&gris, &tinta, &dibujos, minimo, maximo));
    salida
}

/// Caja `(x0, y0, x1, y1)`, con los bordes incluidos, de cada dibujo aislado.
fn dibujos_sueltos(tinta: &Tinta) -> Vec<(usize, usize, usize, usize)> {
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
        salida.push((x0, y0, x1, y1));
    }
    salida
}

/// Los dibujos con forma de cuadro, aunque estén algo torcidos.
fn cuadros_sueltos(tinta: &Tinta, dibujos: &[(usize, usize, usize, usize)], minimo: usize, maximo: usize) -> Vec<Rect> {
    let mut salida = Vec::new();
    for &(x0, y0, x1, y1) in dibujos {
        let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
        if !(minimo..=maximo).contains(&w) || h * 5 < w * 4 || h * 10 > w * 17 {
            continue;
        }
        // Cada lado tiene tinta de punta a punta; en una letra redonda faltan las esquinas.
        let banda = (w.min(h) * 14 / 100).max(3);
        let lleno = |n: usize, hay: &dyn Fn(usize, usize) -> bool| (0..n).filter(|&i| (0..banda).any(|k| hay(i, k))).count() * 100 >= n * 94;
        let lados = lleno(w, &|i, k| tinta.en(x0 + i, y0 + k))
            && lleno(w, &|i, k| tinta.en(x0 + i, y1 - k))
            && lleno(h, &|i, k| tinta.en(x0 + k, y0 + i))
            && lleno(h, &|i, k| tinta.en(x1 - k, y0 + i));
        // Un punto gordo o un cuadro macizo no es una casilla.
        let m = w.min(h) / 4;
        let (dentro_x, dentro_y) = (x0 + m..=x1 - m, y0 + m..=y1 - m);
        let total = dentro_x.clone().count() * dentro_y.clone().count();
        let escrito = dentro_y.flat_map(|y| dentro_x.clone().map(move |x| (x, y))).filter(|&(x, y)| tinta.en(x, y)).count();
        if lados && escrito * 10 < total * 7 {
            salida.push(Rect::desde_bordes(x0 as f32, y0 as f32, x1 as f32, y1 as f32));
        }
    }
    salida
}

/// Descarta letras, que tienen las esquinas redondas, y celdas, cuyas líneas siguen.
fn es_cuadrado_suelto(tinta: &Tinta, c: &Rect) -> bool {
    let en = |x: f32, y: f32| {
        x >= 0.0 && y >= 0.0 && (x as usize) < tinta.ancho && (y as usize) < tinta.alto && tinta.en(x as usize, y as usize)
    };
    let alrededor = |x: f32, y: f32| (-1..=1).any(|i| (-1..=1).any(|j| en(x + i as f32, y + j as f32)));
    let esquinas = [(c.x, c.y), (c.derecha(), c.y), (c.x, c.abajo()), (c.derecha(), c.abajo())];
    let fuera = 6.0;
    let prolongadas = esquinas
        .iter()
        .flat_map(|&(x, y)| {
            let (sx, sy) = (if x == c.x { -fuera } else { fuera }, if y == c.y { -fuera } else { fuera });
            [(x + sx, y), (x, y + sy)]
        })
        .filter(|&(x, y)| alrededor(x, y))
        .count();
    // El interior junto al borde está limpio en algún lado: si no, es una mancha.
    let m = 0.2 * c.ancho.min(c.alto);
    let dentro = c.ampliar(-m);
    let puntos = 12;
    let limpio = (0..puntos).filter(|i| {
        let f = *i as f32 / (puntos - 1) as f32;
        !en(dentro.x + dentro.ancho * f, dentro.y) || !en(dentro.x + dentro.ancho * f, dentro.abajo())
    });
    // Una letra redonda («O», «D», «p») sobresale por el centro de sus lados.
    let sobresale = |punto: &dyn Fn(f32) -> (f32, f32)| {
        let con_tinta = (0..puntos).filter(|&i| {
            let (x, y) = punto(0.15 + 0.7 * i as f32 / (puntos - 1) as f32);
            en(x, y)
        });
        con_tinta.count() * 3 > puntos
    };
    let grosor = |x: f32, y: f32, dx: f32, dy: f32| (0..6).take_while(|&i| en(x + dx * i as f32, y + dy * i as f32)).count() as f32;
    let (mx, my) = c.centro();
    let lejos = 3.0;
    let redonda = sobresale(&|f| (c.x + c.ancho * f, c.y - lejos))
        || sobresale(&|f| (c.x - lejos, c.y + c.alto * f))
        || sobresale(&|f| (c.derecha() + lejos, c.y + c.alto * f))
        || sobresale(&|f| (c.x + c.ancho * f, c.abajo() + lejos));
    let gruesa = grosor(c.x, my, 1.0, 0.0).max(grosor(mx, c.y, 0.0, 1.0)) > 0.25 * c.ancho.min(c.alto);
    !redonda && !gruesa && esquinas.iter().all(|&(x, y)| alrededor(x, y)) && prolongadas < 3 && limpio.count() >= puntos / 3
}

/// Parte del interior de una casilla que está escrita, de 0 a 1.
fn parte_escrita(gris: &GrayImage, c: &Rect) -> f32 {
    let m = (0.2 * c.ancho.min(c.alto)).max(3.0);
    let d = c.ampliar(-m);
    let valores = |r: &Rect| -> Vec<u8> {
        let (x0, y0) = (r.x.max(0.0) as u32, r.y.max(0.0) as u32);
        let (x1, y1) = ((r.derecha() as u32).min(gris.width() - 1), (r.abajo() as u32).min(gris.height() - 1));
        (y0..=y1).flat_map(|y| (x0..=x1).map(move |x| gris.get_pixel(x, y)[0])).collect()
    };
    let mut todo = valores(&c.ampliar(m));
    todo.sort_unstable();
    let papel = f32::from(todo[todo.len() * 9 / 10]);
    let dentro = valores(&d);
    dentro.iter().filter(|&&v| f32::from(v) < 0.68 * papel).count() as f32 / dentro.len().max(1) as f32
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
    fn encuentra_casillas_y_ve_si_estan_marcadas() {
        let mut im = RgbImage::from_pixel(600, 300, Rgb([245; 3]));
        let mut cuadro = |x0: u32, y0: u32, ancho: u32, alto: u32| {
            for i in 0..=ancho {
                for g in 0..2 {
                    im.put_pixel(x0 + i, y0 + g, Rgb([40; 3]));
                    im.put_pixel(x0 + i, y0 + alto + g, Rgb([40; 3]));
                }
            }
            for i in 0..=alto {
                for g in 0..2 {
                    im.put_pixel(x0 + g, y0 + i, Rgb([40; 3]));
                    im.put_pixel(x0 + ancho - g, y0 + i, Rgb([40; 3]));
                }
            }
        };
        cuadro(50, 50, 28, 28);
        cuadro(150, 50, 28, 28);
        // Una cuadrícula y un hueco alargado no son casillas.
        for i in 0..4 {
            cuadro(300 + i * 28, 50, 28, 28);
        }
        cuadro(50, 150, 200, 28);
        for i in 4..25 {
            for g in 0..3 {
                im.put_pixel(150 + i + g, 50 + i, Rgb([40; 3]));
                im.put_pixel(150 + i + g, 78 - i, Rgb([40; 3]));
            }
        }
        let c = buscar_casillas(&im, 200.0);
        assert_eq!(c.iter().map(|c| (c.caja.x as u32, c.marcado)).collect::<Vec<_>>(), [(50, false), (150, true)], "{c:?}");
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

    #[test]
    fn encuentra_lineas_punteadas_y_no_un_fondo_con_trama() {
        let mut im = RgbImage::from_pixel(800, 300, Rgb([245; 3]));
        for x in (50..700).filter(|x| x % 5 < 2) {
            im.put_pixel(x, 100, Rgb([70; 3]));
        }
        let s = buscar_segmentos(&im, 200.0);
        assert_eq!(s.len(), 1, "{s:?}");
        assert!(s[0].horizontal && (s[0].posicion - 100.0).abs() <= 1.0 && s[0].hasta - s[0].desde > 640.0);

        // Trama densa, con pocos píxeles más oscuros sin orden.
        let mut azar = 7u32;
        let trama = RgbImage::from_fn(800, 300, |_, _| {
            azar = azar.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            Rgb([if (azar >> 16).is_multiple_of(3) { 130 } else { 225 }; 3])
        });
        assert!(buscar_segmentos(&trama, 200.0).is_empty());
    }
}
