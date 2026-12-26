//! Repaso de los títulos de una página escaneada con una IA muy pequeña.
//!
//! El detector de zonas mira la página de lejos y se deja títulos cortos o en
//! negrita. Aquí se mira cada bloque de cerca: grosor y tamaño de la letra,
//! mayúsculas, posición y lo que tiene alrededor. Es una regresión logística con
//! los pesos de `titulos.txt`, que genera `herramientas/entrenar/titulos.py`.

use ce_modelo::{Bloque, Rect, TipoBloque, es_marca_lista};
use image::RgbImage;

const PESOS: &str = include_str!("titulos.txt");
/// Seguridad con la que un bloque pasa a ser título.
const ES_TITULO: f32 = 0.6;
const NOMBRES: [&str; 24] = [
    "tamano", "grosor", "lineas", "palabras", "mayusculas", "punto", "dos_puntos", "centrado", "ancho", "arriba",
    "abajo", "altura", "cifras", "marca", "contacto", "sigue_texto", "confianza", "empieza_minuscula", "titulo",
    "leyenda", "encabezado", "nota", "firma_debajo", "aislado",
];

/// Cambia a título los bloques que lo parecen. Los que ya lo eran se quedan.
///
/// `escala` son los píxeles por punto de `imagen`.
pub fn revisar_titulos(bloques: &mut [Bloque], imagen: &RgbImage, escala: f32) {
    let pesos = pesos();
    for (i, rasgos) in rasgos_de_titulo(bloques, imagen, escala) {
        let suma = pesos.0 + rasgos.iter().zip(&pesos.1).map(|(r, p)| r * p).sum::<f32>();
        if 1.0 / (1.0 + (-suma).exp()) > ES_TITULO {
            bloques[i].tipo = TipoBloque::Titulo;
        }
    }
}

/// Término fijo y peso de cada rasgo, en el orden de [`NOMBRES`].
fn pesos() -> (f32, Vec<f32>) {
    let valor = |nombre: &str| {
        let renglon = PESOS.lines().find_map(|l| l.strip_prefix(nombre)?.strip_prefix(' '));
        renglon.and_then(|v| v.trim().parse().ok()).unwrap_or(0.0)
    };
    (valor("fijo"), NOMBRES.iter().map(|n| valor(n)).collect())
}

pub fn nombres_de_rasgos() -> &'static [&'static str] {
    &NOMBRES
}

/// Lo que mira la IA de cada bloque que podría ser un título, con su posición en la lista.
pub fn rasgos_de_titulo(bloques: &[Bloque], imagen: &RgbImage, escala: f32) -> Vec<(usize, Vec<f32>)> {
    let Some(pagina) = Rect::envolver(bloques.iter().map(|b| &b.caja)) else { return Vec::new() };
    let (ancho, alto) = (imagen.width() as f32 / escala, imagen.height() as f32 / escala);
    let grosores: Vec<f32> = bloques
        .iter()
        .map(|b| mediana(b.lineas.iter().map(|l| grosor(imagen, &l.caja.escalar(escala))).filter(|&g| g > 0.0).collect()))
        .collect();
    // Letra corriente de la página: la de los párrafos, que pesan según lo que ocupan.
    let corriente = |valor: &dyn Fn(usize) -> Vec<f32>| {
        let de = |f: &dyn Fn(&Bloque) -> bool| -> Vec<f32> {
            (0..bloques.len()).filter(|&i| f(&bloques[i])).flat_map(valor).filter(|&v| v > 0.0).collect()
        };
        let parrafos = de(&|b| matches!(b.tipo, TipoBloque::Parrafo | TipoBloque::Lista));
        mediana(if parrafos.is_empty() { de(&|_| true) } else { parrafos }).max(0.1)
    };
    let letra = corriente(&|i| bloques[i].lineas.iter().flat_map(|l| l.palabras.iter().map(|_| l.caja.alto)).collect());
    let trazo = corriente(&|i| vec![grosores[i]; bloques[i].lineas.len()]);

    let candidato = |b: &Bloque| {
        let tipo = matches!(
            b.tipo,
            TipoBloque::Titulo | TipoBloque::Parrafo | TipoBloque::Leyenda | TipoBloque::Encabezado | TipoBloque::NotaPie
        );
        tipo && (1..=6).contains(&b.lineas.len()) && b.texto().chars().filter(|c| c.is_alphabetic()).count() >= 3
    };
    let mut salida = Vec::new();
    for (i, b) in bloques.iter().enumerate().filter(|(_, b)| candidato(b)) {
        let c = &b.caja;
        let alto_linea = mediana(b.lineas.iter().map(|l| l.caja.alto).collect()).max(1.0);
        let texto = b.texto();
        let texto = texto.trim_end_matches(['"', '”', '\'', ' ']);
        let letras: Vec<char> = texto.chars().filter(|c| c.is_alphabetic()).collect();
        let parte = |n: usize, de: usize| n as f32 / de.max(1) as f32;
        let si = |v: bool| if v { 1.0 } else { 0.0 };

        let vecinos = || bloques.iter().enumerate().filter(|&(j, o)| j != i && o.caja.solape_x(c) > 0.0).map(|(_, o)| o);
        let encima = vecinos().filter(|o| o.caja.centro().1 < c.centro().1).map(|o| c.y - o.caja.abajo()).reduce(f32::min);
        let debajo = vecinos()
            .filter(|o| o.caja.centro().1 > c.centro().1)
            .min_by(|a, b| a.caja.y.total_cmp(&b.caja.y));
        let hueco = |h: Option<f32>| h.map_or(4.0, |h| (h / alto_linea).clamp(0.0, 4.0));
        let (arriba, abajo) = (hueco(encima), hueco(debajo.map(|o| o.caja.y - c.abajo())));
        let minusculas = texto.to_lowercase();

        salida.push((i, vec![
            (alto_linea / letra).ln(),
            (grosores[i] / trazo).max(0.4).ln(),
            b.lineas.len() as f32,
            (texto.split_whitespace().count().max(1) as f32).ln(),
            parte(letras.iter().filter(|c| c.is_uppercase()).count(), letras.len()),
            si(texto.ends_with(['.', ',', ';'])),
            si(texto.ends_with(':')),
            si((c.centro().0 - pagina.centro().0).abs() < 0.03 * ancho && c.ancho < 0.8 * pagina.ancho),
            c.ancho / pagina.ancho.max(1.0),
            arriba,
            abajo,
            c.y / alto,
            parte(texto.chars().filter(char::is_ascii_digit).count(), texto.chars().count()),
            si(b.lineas[0].palabras.first().is_some_and(|p| es_marca_lista(&p.texto))),
            si(["@", "www", "http", "tel"].iter().any(|t| minusculas.contains(t))),
            si(debajo.is_some_and(|o| matches!(o.tipo, TipoBloque::Parrafo | TipoBloque::Lista | TipoBloque::Tabla))),
            if b.tipo == TipoBloque::Titulo { b.confianza } else { 0.0 },
            si(letras[0].is_lowercase()),
            si(b.tipo == TipoBloque::Titulo),
            si(b.tipo == TipoBloque::Leyenda),
            si(b.tipo == TipoBloque::Encabezado),
            si(b.tipo == TipoBloque::NotaPie),
            // El cargo de quien firma va pegado a la firma o al sello.
            si(vecinos().any(|o| {
                matches!(o.tipo, TipoBloque::Imagen | TipoBloque::Sello)
                    && o.caja.y > 0.5 * alto
                    && o.caja.ampliar(alto_linea).interseccion(c) > 0.0
            })),
            si(debajo.is_none()),
        ]));
    }
    salida
}

/// Grosor medio de los trazos de una línea de texto, en píxeles. Cero si no se distingue.
fn grosor(imagen: &RgbImage, caja: &Rect) -> f32 {
    let (x0, y0) = (caja.x.max(0.0) as u32, caja.y.max(0.0) as u32);
    let (x1, y1) = ((caja.derecha() as u32 + 1).min(imagen.width()), (caja.abajo() as u32 + 1).min(imagen.height()));
    if x1 < x0 + 4 || y1 < y0 + 4 {
        return 0.0;
    }
    let (ancho, alto) = ((x1 - x0) as usize, (y1 - y0) as usize);
    let luz: Vec<u8> = (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| (x, y)))
        .map(|(x, y)| {
            let p = imagen.get_pixel(x, y);
            ((u32::from(p[0]) * 299 + u32::from(p[1]) * 587 + u32::from(p[2]) * 114) / 1000) as u8
        })
        .collect();
    let mut orden = luz.clone();
    orden.sort_unstable();
    let (oscuro, claro) = (orden[orden.len() / 50], orden[orden.len() * 49 / 50]);
    if claro - oscuro < 40 {
        return 0.0;
    }
    let medio = (u16::from(claro) + u16::from(oscuro)) / 2;
    let mut tinta: Vec<bool> = luz.iter().map(|&v| u16::from(v) < medio).collect();
    // Letra clara sobre fondo oscuro.
    if tinta.iter().filter(|&&t| t).count() * 2 > tinta.len() {
        tinta.iter_mut().for_each(|t| *t = !*t);
    }
    let bordes = (0..alto)
        .flat_map(|y| (0..ancho).map(move |x| (x, y)))
        .map(|(x, y)| {
            let t = tinta[y * ancho + x];
            usize::from(x + 1 < ancho && tinta[y * ancho + x + 1] != t) + usize::from(y + 1 < alto && tinta[(y + 1) * ancho + x] != t)
        })
        .sum::<usize>();
    2.0 * tinta.iter().filter(|&&t| t).count() as f32 / bordes.max(1) as f32
}

fn mediana(mut v: Vec<f32>) -> f32 {
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn hay_un_peso_para_cada_rasgo() {
        for n in NOMBRES.iter().chain(&["fijo"]) {
            assert!(PESOS.lines().any(|l| l.split(' ').next() == Some(n)), "falta {n}");
        }
        assert_eq!(pesos().1.len(), NOMBRES.len());
    }

    #[test]
    fn la_negrita_tiene_el_trazo_mas_grueso() {
        let mut im = RgbImage::from_pixel(200, 60, image::Rgb([250; 3]));
        for x in 0..200 {
            for y in 5..20 {
                if x % 10 < 2 {
                    im.put_pixel(x, y, image::Rgb([20; 3]));
                }
                if x % 10 < 4 {
                    im.put_pixel(x, y + 30, image::Rgb([20; 3]));
                }
            }
        }
        let g = |y| grosor(&im, &Rect { x: 0.0, y, ancho: 199.0, alto: 20.0 });
        assert!(g(32.0) > 1.6 * g(2.0), "{} {}", g(32.0), g(2.0));
    }
}
