//! Casillas redondas: los círculos de «elija una» y los de las hojas de respuestas.

use crate::imagen::Tinta;
use ce_modelo::{Control, Palabra, Rect, TipoControl};
use image::GrayImage;

/// Círculo dibujado, en píxeles.
#[derive(Debug, Clone, Copy)]
struct Circulo {
    x: f32,
    y: f32,
    radio: f32,
    /// Parte oscura del interior, de 0 a 1.
    relleno: f32,
}

impl Circulo {
    fn parecido(&self, otro: &Circulo) -> bool {
        (self.radio - otro.radio).abs() <= (0.15 * self.radio.max(otro.radio)).max(1.5)
    }

    /// En la misma fila o columna, sin llegar a tocarse.
    fn alineado(&self, otro: &Circulo) -> bool {
        let (dx, dy) = ((self.x - otro.x).abs(), (self.y - otro.y).abs());
        let cerca = 0.5 * self.radio;
        (dy < cerca && dx > 2.6 * self.radio) || (dx < cerca && dy > 2.2 * self.radio && dy < 14.0 * self.radio)
    }

    fn distancia(&self, otro: &Circulo) -> f32 {
        (self.x - otro.x).hypot(self.y - otro.y)
    }
}

/// Valor provisional de un círculo con algo impreso dentro.
const LETRA_SIN_LEER: &str = "?";

/// Un círculo macizo: relleno por completo a mano, o una viñeta.
const MACIZO: f32 = 0.88;

/// Busca círculos impresos y mira si están marcados.
///
/// Nunca van solos: hay al menos dos iguales y alineados, porque sirven para
/// elegir. Es lo que los distingue de la letra «O» y de los adornos.
pub(crate) fn buscar_redondas(
    gris: &GrayImage,
    tinta: &Tinta,
    dibujos: &[(usize, usize, usize, usize)],
    minimo: usize,
    maximo: usize,
) -> Vec<Control> {
    let mut huecos: Vec<Circulo> = Vec::new();
    let mut macizos: Vec<Circulo> = Vec::new();
    for &(x0, y0, x1, y1) in dibujos {
        let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
        if !(minimo..=maximo).contains(&w) || w.abs_diff(h) * 100 > 12 * w.max(h) + 100 || pegado(dibujos, (x0, y0, x1, y1)) {
            continue;
        }
        let mut c = Circulo {
            x: (x0 + x1) as f32 / 2.0,
            y: (y0 + y1) as f32 / 2.0,
            radio: (w + h) as f32 / 4.0,
            relleno: 0.0,
        };
        if contorno(tinta, &c) < 0.95 || !esquinas_limpias(tinta, &c) || !sobre_papel(gris, &c) {
            continue;
        }
        c.relleno = relleno(gris, &c);
        if c.relleno >= MACIZO {
            macizos.push(c);
        } else if trazo(tinta, &c) <= 0.3 {
            huecos.push(c);
        }
    }
    let con_pareja = |c: &Circulo, v: &[Circulo]| v.iter().any(|o| c.parecido(o) && c.alineado(o));
    // Un macizo solo cuenta si hay huecos como él: si no, es una viñeta.
    macizos.retain(|m| con_pareja(m, &huecos));
    let mut buenos: Vec<Circulo> =
        huecos.iter().filter(|c| con_pareja(c, &huecos) || con_pareja(c, &macizos)).copied().collect();
    buenos.extend(macizos);
    let tapados = tapados(gris, tinta, &buenos);
    buenos.extend(tapados);

    buenos
        .iter()
        .map(|c| {
            // Dentro puede haber una letra impresa. Lo normal de su grupo es no estar marcado.
            let igual = |o: &&Circulo| (c.radio - o.radio).abs() <= (0.08 * c.radio).max(1.5);
            let mut grupo: Vec<f32> = buenos.iter().filter(igual).map(|o| o.relleno).collect();
            grupo.sort_by(f32::total_cmp);
            let vacio = grupo[grupo.len() / 4];
            let limite = if vacio < 0.05 { 0.07 } else { (vacio + 0.3).min(0.75) };
            let margen = 0.3 * limite;
            Control {
                tipo: TipoControl::Opcion,
                caja: Rect::desde_bordes(c.x - c.radio, c.y - c.radio, c.x + c.radio, c.y + c.radio),
                nombre: String::new(),
                valor: if vacio < 0.05 { "" } else { LETRA_SIN_LEER }.into(),
                marcado: c.relleno >= limite,
                confianza: if (c.relleno - limite).abs() < margen { 0.6 } else { 0.97 },
            }
        })
        .collect()
}

/// Una letra «O» tiene otra pegada a un lado, o una cerca a cada lado.
fn pegado(dibujos: &[(usize, usize, usize, usize)], (x0, y0, x1, y1): (usize, usize, usize, usize)) -> bool {
    let alto = y1 - y0 + 1;
    let (mut izquierda, mut derecha) = (usize::MAX, usize::MAX);
    for &(a0, b0, a1, b1) in dibujos {
        let h = b1 - b0 + 1;
        if h * 2 > alto && h < alto * 2 && b0 < y1 && b1 > y0 {
            if a0 > x1 {
                derecha = derecha.min(a0 - x1);
            } else if a1 < x0 {
                izquierda = izquierda.min(x0 - a1);
            }
        }
    }
    let (junto, cerca) = ((alto * 24 / 100).max(3), alto * 7 / 10);
    izquierda.min(derecha) <= junto || izquierda.max(derecha) <= cerca
}

fn en(tinta: &Tinta, x: f32, y: f32) -> bool {
    let (x, y) = (x.round(), y.round());
    x >= 0.0 && y >= 0.0 && (x as usize) < tinta.ancho && (y as usize) < tinta.alto && tinta.en(x as usize, y as usize)
}

const ANGULOS: usize = 48;

fn direcciones() -> impl Iterator<Item = (f32, f32)> {
    (0..ANGULOS).map(|i| (i as f32 * std::f32::consts::TAU / ANGULOS as f32).sin_cos())
}

/// Parte de la circunferencia que está dibujada.
fn contorno(tinta: &Tinta, c: &Circulo) -> f32 {
    let grueso = (0.18 * c.radio).max(2.0);
    let hay = |(s, k): &(f32, f32)| {
        let pasos = (grueso + 1.5).ceil() as i32;
        (0..=pasos).any(|i| {
            let r = c.radio + 1.0 - i as f32;
            en(tinta, c.x + r * k, c.y + r * s)
        })
    };
    direcciones().filter(hay).count() as f32 / ANGULOS as f32
}

/// En un cuadro hay tinta donde un círculo ya no llega.
fn esquinas_limpias(tinta: &Tinta, c: &Circulo) -> bool {
    let con_tinta = |(sx, sy): &(f32, f32)| {
        let (desde, hasta) = ((1.18 * c.radio + 1.0) as i32, (1.45 * c.radio) as i32);
        (desde..=hasta).any(|r| {
            let d = r as f32 * std::f32::consts::FRAC_1_SQRT_2;
            en(tinta, c.x + sx * d, c.y + sy * d)
        })
    };
    [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)].iter().filter(|e| con_tinta(e)).count() <= 1
}

/// Alrededor está el papel: un punto claro sobre fondo oscuro es un adorno.
fn sobre_papel(gris: &GrayImage, c: &Circulo) -> bool {
    let tono = |x: f32, y: f32| {
        let (x, y) = (x.clamp(0.0, gris.width() as f32 - 1.0), y.clamp(0.0, gris.height() as f32 - 1.0));
        gris.get_pixel(x as u32, y as u32)[0]
    };
    let mediana = |mut v: Vec<u8>| {
        v.sort_unstable();
        f32::from(v[v.len() / 2])
    };
    let r = 1.3 * c.radio + 1.0;
    let fuera = mediana(direcciones().map(|(s, k)| tono(c.x + r * k, c.y + r * s)).collect());
    let borde = mediana(direcciones().map(|(s, k)| (0..4).map(|i| tono(c.x + (c.radio - i as f32) * k, c.y + (c.radio - i as f32) * s)).min().unwrap_or(0)).collect());
    let centro = mediana(direcciones().map(|(s, k)| tono(c.x + 0.6 * c.radio * k, c.y + 0.6 * c.radio * s)).collect());
    borde + 10.0 < fuera && centro < fuera + 25.0
}

/// Grosor habitual del trazo, en radios.
fn trazo(tinta: &Tinta, c: &Circulo) -> f32 {
    let grosor = |(s, k): (f32, f32)| {
        let hay = |i: &i32| en(tinta, c.x + (c.radio - *i as f32) * k, c.y + (c.radio - *i as f32) * s);
        let inicio = (-1..4).find(hay).unwrap_or(4);
        (inicio..c.radio as i32).take_while(hay).count() as f32 / c.radio
    };
    let mut grosores: Vec<f32> = direcciones().map(grosor).collect();
    grosores.sort_by(f32::total_cmp);
    grosores[ANGULOS / 2]
}

/// Parte oscura del interior, lejos del borde.
fn relleno(gris: &GrayImage, c: &Circulo) -> f32 {
    let (ancho, alto) = (gris.width() as f32, gris.height() as f32);
    let tonos = |r: f32, redondo: bool| -> Vec<u8> {
        let (x0, x1) = ((c.x - r).max(0.0) as u32, (c.x + r).min(ancho - 1.0) as u32);
        let (y0, y1) = ((c.y - r).max(0.0) as u32, (c.y + r).min(alto - 1.0) as u32);
        (y0..=y1)
            .flat_map(|y| (x0..=x1).map(move |x| (x, y)))
            .filter(|&(x, y)| !redondo || (x as f32 - c.x).hypot(y as f32 - c.y) <= r)
            .map(|(x, y)| gris.get_pixel(x, y)[0])
            .collect()
    };
    let mut todo = tonos(1.5 * c.radio, false);
    todo.sort_unstable();
    let papel = f32::from(todo[todo.len() * 9 / 10]);
    let dentro = tonos((0.68 * c.radio).min(c.radio - 3.0).max(1.0), true);
    dentro.iter().filter(|&&v| f32::from(v) < 0.68 * papel).count() as f32 / dentro.len().max(1) as f32
}

/// Círculos que tocan otra cosa, como una equis que se sale. Se buscan por su
/// contorno en los cruces de las filas y columnas de los demás.
fn tapados(gris: &GrayImage, tinta: &Tinta, vistos: &[Circulo]) -> Vec<Circulo> {
    let mut salida: Vec<Circulo> = Vec::new();
    let mut probar = |x: f32, y: f32, radio: f32| {
        let previsto = Circulo { x, y, radio, relleno: 0.0 };
        if vistos.iter().chain(&salida).any(|v| v.distancia(&previsto) < 1.5 * radio) {
            return;
        }
        let holgura = (0.35 * radio).ceil() as i32;
        let candidatos = (-holgura..=holgura)
            .flat_map(|i| (-holgura..=holgura).map(move |j| (i, j)))
            .map(|(i, j)| Circulo { x: x + i as f32, y: y + j as f32, ..previsto });
        let mejor = candidatos.map(|c| (contorno_exacto(tinta, &c), c)).max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((parte, mut c)) = mejor
            && parte >= 0.85
        {
            c.relleno = relleno(gris, &c);
            // Vacío no lo tapa nada: habría salido como dibujo suelto.
            if c.relleno > 0.07 {
                salida.push(c);
            }
        }
    };
    // Un representante de cada columna y de cada fila.
    let distintos = |eje: fn(&Circulo) -> f32| {
        let mut v: Vec<Circulo> = Vec::new();
        for c in vistos {
            if !v.iter().any(|o| c.parecido(o) && (eje(c) - eje(o)).abs() < 0.5 * c.radio) {
                v.push(*c);
            }
        }
        v
    };
    let filas = distintos(|c| c.y);
    for a in distintos(|c| c.x) {
        for b in filas.iter().filter(|b| a.parecido(b)) {
            probar(a.x, b.y, a.radio);
        }
    }
    salida
}

/// Como [`contorno`], pero exige que por fuera esté limpio en buena parte: en una
/// mancha o en un texto apretado cualquier circunferencia tiene tinta.
fn contorno_exacto(tinta: &Tinta, c: &Circulo) -> f32 {
    let fuera = direcciones().filter(|(s, k)| en(tinta, c.x + (c.radio + 3.0) * k, c.y + (c.radio + 3.0) * s)).count();
    if fuera * 3 > ANGULOS {
        return 0.0;
    }
    let hay = |(s, k): &(f32, f32)| (0..3).any(|i| en(tinta, c.x + (c.radio - i as f32) * k, c.y + (c.radio - i as f32) * s));
    direcciones().filter(hay).count() as f32 / ANGULOS as f32
}

/// Pone en `valor` la letra impresa dentro de cada círculo, «Ⓐ Ⓑ Ⓒ», a partir de lo
/// que ha leído el OCR, y quita los círculos que resultan ser dibujos.
///
/// La letra de un círculo relleno no se ve: se deduce de los de su columna.
pub(crate) fn poner_letras(opciones: &mut Vec<Control>, palabras: &[&Palabra]) {
    let con_letra = |c: &Control| c.valor == LETRA_SIN_LEER;
    let leidas: Vec<Option<char>> = opciones
        .iter()
        .map(|c| {
            let dentro = |p: &&&Palabra| c.caja.contiene(p.caja.centro());
            palabras.iter().filter(dentro).find_map(|p| letra_suelta(&p.texto)).filter(|_| con_letra(c))
        })
        .collect();
    let filas = seguidos(opciones, false);
    let columnas = seguidos(opciones, true);
    let mut letras: Vec<Option<char>> = vec![None; opciones.len()];
    for (tiras, vertical) in [(&filas, false), (&columnas, true)] {
        for tira in tiras {
            // Las tiras paralelas a esta, una debajo de otra, llevan las mismas letras.
            let inicio = |t: &[usize]| {
                let c = &opciones[t[0]].caja;
                if vertical { c.centro().1 } else { c.centro().0 }
            };
            let radio = opciones[tira[0]].caja.ancho / 2.0;
            let iguales = tiras.iter().filter(|t| t.len() == tira.len() && (inicio(t) - inicio(tira)).abs() < radio);
            let vistas: Vec<(usize, char)> =
                iguales.flat_map(|t| t.iter().enumerate()).filter_map(|(i, &o)| Some((i, leidas[o]?))).collect();
            let Some(orden) = letras_en_orden(&vistas, tira.len()) else { continue };
            for (&o, letra) in tira.iter().zip(orden) {
                letras[o].get_or_insert(letra);
            }
        }
    }
    let mut i = 0;
    opciones.retain_mut(|c| {
        let letra = letras[i];
        i += 1;
        if con_letra(c) {
            c.valor = letra.map(String::from).unwrap_or_default();
            return letra.is_some();
        }
        true
    });
}

/// Letra o cifra que el OCR ha leído en un círculo: «A», «②», «©».
fn letra_suelta(texto: &str) -> Option<char> {
    let mut letras = texto.chars().filter(|c| !matches!(c, '(' | ')' | '.' | ','));
    let c = letras.next()?;
    if letras.next().is_some() {
        return None;
    }
    let desde = |base: char, c: char, primera: char| char::from_u32(primera as u32 + (c as u32 - base as u32));
    match c {
        '①'..='⑨' => desde('①', c, '1'),
        '⓪' => Some('0'),
        'Ⓐ'..='Ⓩ' => desde('Ⓐ', c, 'A'),
        'ⓐ'..='ⓩ' => desde('ⓐ', c, 'a'),
        '©' => Some('C'),
        '®' => Some('R'),
        c => c.is_ascii_alphanumeric().then_some(c),
    }
}

/// Grupos de dos o más círculos iguales y a la misma distancia, por filas o por columnas.
fn seguidos(opciones: &[Control], vertical: bool) -> Vec<Vec<usize>> {
    let eje = |i: usize| {
        let (x, y) = opciones[i].caja.centro();
        if vertical { (y, x) } else { (x, y) }
    };
    let radio = |i: usize| opciones[i].caja.ancho / 2.0;
    let mut orden: Vec<usize> = (0..opciones.len()).collect();
    orden.sort_by(|&a, &b| eje(a).0.total_cmp(&eje(b).0));
    let mut tiras: Vec<Vec<usize>> = Vec::new();
    for i in orden {
        let sigue = |t: &Vec<usize>| {
            let u = t[t.len() - 1];
            let paso = eje(i).0 - eje(u).0;
            let antes = t.len().checked_sub(2).map(|k| eje(u).0 - eje(t[k]).0);
            (eje(i).1 - eje(u).1).abs() < 0.6 * radio(i)
                && (radio(i) - radio(u)).abs() < 0.2 * radio(i)
                && paso > 1.8 * radio(i)
                && paso < antes.map_or(8.0 * radio(i), |a| 1.35 * a)
        };
        match tiras.iter_mut().find(|t| sigue(t)) {
            Some(t) => t.push(i),
            None => tiras.push(vec![i]),
        }
    }
    tiras.retain(|t| t.len() >= 2);
    tiras
}

/// Letras de una tira de `n` círculos según lo leído en ella y en sus paralelas.
fn letras_en_orden(vistas: &[(usize, char)], n: usize) -> Option<Vec<char>> {
    // Lo normal es que vayan seguidas: «A B C D», «1 2 3 4 5».
    let base = |&(i, c): &(usize, char)| (c as u32).checked_sub(i as u32);
    let votos = |b: Option<u32>| vistas.iter().filter(|v| base(v) == b).count();
    let mejor = vistas.iter().map(base).max_by_key(|&b| votos(b))?;
    if votos(mejor) >= 2 && 2 * votos(mejor) > vistas.len() {
        let seguidas: Option<Vec<char>> = (0..n as u32).map(|i| char::from_u32(mejor? + i)).collect();
        return seguidas.filter(|v| v.iter().all(char::is_ascii_alphanumeric));
    }
    // Si no, «V F»: la más leída en cada sitio, sin repetir.
    let mut salida: Vec<char> = Vec::new();
    for i in 0..n {
        let aqui: Vec<char> = vistas.iter().filter(|v| v.0 == i).map(|v| v.1).collect();
        let veces = |c: char| aqui.iter().filter(|&&o| o == c).count();
        let c = aqui.iter().copied().max_by_key(|&c| veces(c)).filter(|&c| 2 * veces(c) > aqui.len())?;
        if salida.contains(&c) {
            return None;
        }
        salida.push(c);
    }
    Some(salida)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::imagen::buscar_casillas;
    use image::{Rgb, RgbImage};

    fn circulo(im: &mut RgbImage, x: i32, y: i32, dibujar: impl Fn(f32, i32, i32) -> bool) {
        for dy in -20..=20i32 {
            for dx in -20..=20i32 {
                if dibujar(((dx * dx + dy * dy) as f32).sqrt(), dx, dy) {
                    im.put_pixel((x + dx) as u32, (y + dy) as u32, Rgb([40; 3]));
                }
            }
        }
    }

    #[test]
    fn redondas_vacias_marcadas_y_tapadas() {
        let mut im = RgbImage::from_pixel(700, 400, Rgb([245; 3]));
        let borde = |d: f32| (12.0..14.0).contains(&d);
        circulo(&mut im, 60, 60, |d, _, _| borde(d));
        circulo(&mut im, 200, 60, |d, _, _| borde(d) || d < 6.0);
        circulo(&mut im, 340, 60, |d, _, _| d < 14.0);
        circulo(&mut im, 60, 160, |d, _, _| borde(d));
        // Una equis que se sale del círculo.
        circulo(&mut im, 200, 160, |d, x, y| borde(d) || ((x - y).abs() < 2 || (x + y).abs() < 2) && x.abs() < 18);
        // Un punto gordo suelto es una viñeta, y un círculo suelto, un adorno.
        circulo(&mut im, 500, 250, |d, _, _| d < 14.0);
        circulo(&mut im, 600, 330, |d, _, _| borde(d));
        let mut c = buscar_casillas(&im, 200.0);
        assert!(c.iter().all(|c| c.tipo == TipoControl::Opcion), "{c:?}");
        c.sort_by_key(|c| (c.caja.centro().1 as i32 / 50, c.caja.centro().0 as i32));
        let vistos: Vec<_> = c.iter().map(|c| ((c.caja.centro().0 / 10.0).round() as i32, c.marcado)).collect();
        assert_eq!(vistos, [(6, false), (20, true), (34, true), (6, false), (20, true)]);
    }

    #[test]
    fn deduce_la_letra_tapada() {
        let caja = |i: usize, f: usize| Rect { x: 50.0 + 30.0 * i as f32, y: 100.0 + 20.0 * f as f32, ancho: 10.0, alto: 10.0 };
        let mut opciones = Vec::new();
        let mut palabras = Vec::new();
        for f in 0..3 {
            for i in 0..4 {
                let marcado = i == f;
                opciones.push(Control { tipo: TipoControl::Opcion, caja: caja(i, f), nombre: String::new(), valor: LETRA_SIN_LEER.into(), marcado, confianza: 1.0 });
                if !marcado {
                    let texto = ["A", "Ⓑ", "©", "D"][i];
                    palabras.push(Palabra { texto: texto.into(), caja: caja(i, f), confianza: 1.0, estilo: None, texto_ocr: None, lecturas: vec![] });
                }
            }
        }
        // Un icono dentro de un círculo no es una opción.
        opciones.push(Control { caja: caja(12, 9), ..opciones[0].clone() });
        poner_letras(&mut opciones, &palabras.iter().collect::<Vec<_>>());
        assert_eq!(opciones.iter().map(|c| c.valor.as_str()).collect::<String>(), "ABCD".repeat(3));
    }
}
