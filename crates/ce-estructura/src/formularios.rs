//! Páginas de formulario: qué textos forman cada dato, cada etiqueta y cada párrafo.
//!
//! En un formulario los recuadros están tan juntos que las reglas del texto corrido
//! mezclan los de al lado. Aquí el texto se corta en tramos y un modelo pequeño
//! decide, de dos en dos, si son del mismo bloque ([`rasgos`]).

use crate::imagen::Segmento;
use crate::lineas::agrupar_en_lineas;
use crate::modelos::{ES_TEXTO, VAN_JUNTOS};
use crate::zonas::{TipoZona, Zona};
use ce_modelo::{Palabra, Rect, es_marca_lista};

/// Distancia, en puntos, a la que se considera que dos líneas se tocan.
const CERCA: f32 = 3.0;

/// Palabras seguidas de un renglón, sin huecos ni líneas en medio.
#[derive(Debug, Clone)]
pub struct Tramo {
    pub caja: Rect,
    pub palabras: Vec<Palabra>,
    /// Zona del detector en la que está.
    pub zona: Option<usize>,
    /// Recuadro dibujado que lo encierra.
    pub recuadro: Option<usize>,
}

/// Recuadros cerrados más pequeños que se pueden formar con las líneas dibujadas.
pub fn recuadros(segmentos: &[Segmento]) -> Vec<Rect> {
    let mut horizontales: Vec<&Segmento> = segmentos.iter().filter(|s| s.horizontal).collect();
    horizontales.sort_by(|a, b| a.posicion.total_cmp(&b.posicion));
    let verticales: Vec<&Segmento> = segmentos.iter().filter(|s| !s.horizontal).collect();
    // Al escribir encima de un recuadro se borra parte de su borde.
    let cubre = |s: &Segmento, desde: f32, hasta: f32| s.hasta.min(hasta) - s.desde.max(desde) > 0.6 * (hasta - desde);
    let mut salida: Vec<Rect> = Vec::new();
    for (i, arriba) in horizontales.iter().enumerate() {
        for abajo in &horizontales[i + 1..] {
            let (y0, y1) = (arriba.posicion, abajo.posicion);
            if !(8.0..=70.0).contains(&(y1 - y0)) {
                continue;
            }
            let (x0, x1) = (arriba.desde.max(abajo.desde) - CERCA, arriba.hasta.min(abajo.hasta) + CERCA);
            let mut lados: Vec<f32> =
                verticales.iter().filter(|v| v.posicion >= x0 && v.posicion <= x1 && cubre(v, y0, y1)).map(|v| v.posicion).collect();
            // En un mal escaneado falta algún lado: vale donde acaban a la vez el de arriba y el de abajo.
            for (a, b) in [(arriba.desde, abajo.desde), (arriba.hasta, abajo.hasta)] {
                if !lados.is_empty() && (a - b).abs() < CERCA && !lados.iter().any(|l| (l - a).abs() < 2.0 * CERCA) {
                    lados.push(a);
                }
            }
            lados.sort_by(f32::total_cmp);
            salida.extend(lados.windows(2).filter(|l| l[1] - l[0] > 12.0).map(|l| Rect::desde_bordes(l[0], y0, l[1], y1)));
        }
    }
    salida.sort_by(|a, b| a.area().total_cmp(&b.area()));
    let mut buenos: Vec<Rect> = Vec::new();
    for r in salida {
        // Los que encierran a otro son marcos o dos filas juntas.
        if !buenos.iter().any(|b| b.dentro_de(&r) > 0.8) {
            buenos.push(r);
        }
    }
    buenos
}

/// Corta las palabras en tramos. Cada una lleva la zona en la que está.
pub fn tramos(palabras: Vec<(Palabra, Option<usize>)>, recuadros: &[Rect], segmentos: &[Segmento]) -> Vec<Tramo> {
    let en = |p: &Palabra| recuadros.iter().position(|r| r.ampliar(1.0).contiene(p.caja.centro()));
    // La clave es el recuadro y la zona.
    type Clave = (Option<usize>, Option<usize>);
    let mut grupos: Vec<(Clave, Vec<Palabra>)> = Vec::new();
    for (p, zona) in palabras {
        let clave = (en(&p), zona);
        match grupos.iter_mut().find(|(c, _)| *c == clave) {
            Some((_, g)) => g.push(p),
            None => grupos.push((clave, vec![p])),
        }
    }
    let mut salida = Vec::new();
    for ((recuadro, zona), palabras) in grupos {
        for l in agrupar_en_lineas(palabras) {
            let mut trozos: Vec<Vec<Palabra>> = Vec::new();
            for p in l.palabras {
                let sigue = |q: &Palabra| {
                    p.caja.x - q.caja.derecha() < 0.9 * q.caja.alto.min(p.caja.alto) && !hay_linea(&q.caja, &p.caja, segmentos)
                };
                match trozos.last_mut() {
                    Some(t) if t.last().is_some_and(sigue) => t.push(p),
                    _ => trozos.push(vec![p]),
                }
            }
            salida.extend(trozos.into_iter().map(|palabras| Tramo {
                caja: Rect::envolver(palabras.iter().map(|p| &p.caja)).unwrap_or_default(),
                palabras,
                zona,
                recuadro,
            }));
        }
    }
    salida
}

/// Si hay una línea dibujada entre dos textos, puestos al lado o uno sobre otro.
fn hay_linea(a: &Rect, b: &Rect, segmentos: &[Segmento]) -> bool {
    let (ca, cb) = (a.centro(), b.centro());
    segmentos.iter().any(|s| {
        let ((desde, hasta), (medio0, medio1), comun) = if s.horizontal {
            ((ca.1.min(cb.1), ca.1.max(cb.1)), (a.x.max(b.x), a.derecha().min(b.derecha())), a.solape_x(b) > 0.0)
        } else {
            ((a.derecha().min(b.derecha()) - 1.0, a.x.max(b.x) + 1.0), (a.y.max(b.y), a.abajo().min(b.abajo())), a.solape_y(b) > 0.0)
        };
        comun && s.posicion > desde && s.posicion < hasta && s.desde < medio1 && s.hasta > medio0
    })
}

/// Tramos vecinos entre los que hay que decidir: cada uno con el de su derecha y con los de debajo.
pub fn parejas(tramos: &[Tramo]) -> Vec<(usize, usize)> {
    let mut salida = Vec::new();
    for (i, a) in tramos.iter().enumerate() {
        let a = &a.caja;
        let al_lado = |b: &Rect| b.x > a.x && a.solape_y(b) > 0.5 * a.alto.min(b.alto) && b.x - a.derecha() < 8.0 * a.alto;
        let derecha = tramos.iter().enumerate().filter(|(j, b)| *j != i && al_lado(&b.caja));
        salida.extend(derecha.min_by(|(_, b), (_, c)| b.caja.x.total_cmp(&c.caja.x)).map(|(j, _)| (i, j)));

        let debajo = |b: &Rect| {
            b.centro().1 > a.centro().1 && a.solape_y(b) <= 0.5 * a.alto.min(b.alto) && a.solape_x(b) > 0.0 && b.y - a.abajo() < 2.5 * a.alto.max(b.alto)
        };
        let vecinos: Vec<usize> = (0..tramos.len()).filter(|&j| j != i && debajo(&tramos[j].caja)).collect();
        salida.extend(vecinos.iter().copied().filter(|&j| {
            let b = &tramos[j].caja;
            // Si hay otro renglón en medio, no son vecinos.
            !vecinos.iter().any(|&k| {
                let c = &tramos[k].caja;
                k != j && c.solape_x(b) > 0.3 * b.ancho.min(c.ancho) && c.centro().1 < b.y && c.solape_x(a) > 0.3 * a.ancho.min(c.ancho)
            })
        }).map(|j| (i, j)));
    }
    salida
}

/// Lo que el modelo ve de dos tramos vecinos.
pub const RASGOS: [&str; 30] = [
    "al_lado", "hueco", "hueco_abajo", "alto", "izquierda", "derecha", "comun", "ancho_a", "ancho_b", "ancho_medio",
    "palabras_a", "palabras_b", "dos_puntos_a", "dos_puntos_b", "punto_a", "minuscula_b", "cifras_a", "cifras_b",
    "mayusculas_a", "mayusculas_b", "marca_b", "recuadro", "linea", "misma_zona", "zona_a", "zona_b", "en_fila_a",
    "en_fila_b", "confianza", "hueco_tipico",
];

/// Todo lo que hace falta de la página para describir a dos tramos.
pub struct Contexto<'a> {
    pub tramos: &'a [Tramo],
    pub zonas: &'a [Zona],
    pub segmentos: &'a [Segmento],
    /// Hueco habitual entre dos renglones, en veces su alto.
    hueco_tipico: f32,
    ancho: f32,
}

impl<'a> Contexto<'a> {
    pub fn nuevo(tramos: &'a [Tramo], zonas: &'a [Zona], segmentos: &'a [Segmento], ancho: f32, parejas: &[(usize, usize)]) -> Self {
        let mut huecos: Vec<f32> = parejas
            .iter()
            .map(|&(a, b)| (&tramos[a].caja, &tramos[b].caja))
            .filter(|(a, b)| a.solape_y(b) <= 0.5 * a.alto.min(b.alto))
            .map(|(a, b)| (b.y - a.abajo()) / a.alto.max(1.0))
            .collect();
        huecos.sort_by(f32::total_cmp);
        let hueco_tipico = huecos.get(huecos.len() / 3).copied().unwrap_or(0.0);
        Self { tramos, zonas, segmentos, hueco_tipico, ancho }
    }

    pub fn rasgos(&self, a: usize, b: usize) -> [f32; RASGOS.len()] {
        let si = |v: bool| f32::from(u8::from(v));
        let (ta, tb) = (&self.tramos[a], &self.tramos[b]);
        let (ca, cb) = (&ta.caja, &tb.caja);
        let al_lado = ca.solape_y(cb) > 0.5 * ca.alto.min(cb.alto);
        let alto = ca.alto.min(cb.alto).max(1.0);
        let texto = |t: &Tramo| t.palabras.iter().map(|p| p.texto.as_str()).collect::<Vec<_>>().join(" ");
        let (xa, xb) = (texto(ta), texto(tb));
        let parte = |t: &str, f: fn(char) -> bool| t.chars().filter(|c| f(*c)).count() as f32 / t.chars().count().max(1) as f32;
        let tipo = |t: &Tramo| t.zona.map_or(0.0, |z| match self.zonas[z].tipo {
            TipoZona::Texto => 1.0,
            TipoZona::Titulo | TipoZona::TituloPrincipal => 2.0,
            TipoZona::Tabla => 3.0,
            TipoZona::Imagen => 4.0,
            _ => 5.0,
        });
        // Cuántos tramos comparten su renglón: muchos es una fila de datos.
        let en_fila = |c: &Rect| self.tramos.iter().filter(|t| t.caja.solape_y(c) > 0.5 * t.caja.alto.min(c.alto)).count().min(12) as f32;
        let palabras = |t: &Tramo| t.palabras.len().min(30) as f32;
        [
            si(al_lado),
            if al_lado { (cb.x - ca.derecha()) / alto } else { 0.0 },
            if al_lado { 0.0 } else { (cb.y - ca.abajo()) / alto },
            (cb.alto / ca.alto.max(1.0)).clamp(0.2, 5.0),
            ((cb.x - ca.x) / alto).clamp(-40.0, 40.0),
            ((cb.derecha() - ca.derecha()) / alto).clamp(-40.0, 40.0),
            ca.solape_x(cb) / ca.ancho.min(cb.ancho).max(1.0),
            ca.ancho / self.ancho,
            cb.ancho / self.ancho,
            ca.ancho.min(cb.ancho) / ca.ancho.max(cb.ancho).max(1.0),
            palabras(ta),
            palabras(tb),
            si(xa.ends_with(':')),
            si(xb.ends_with(':')),
            si(xa.ends_with(['.', ';', '!', '?'])),
            si(xb.starts_with(char::is_lowercase)),
            parte(&xa, char::is_numeric),
            parte(&xb, char::is_numeric),
            parte(&xa, char::is_uppercase),
            parte(&xb, char::is_uppercase),
            si(tb.palabras.first().is_some_and(|p| es_marca_lista(&p.texto))),
            match (ta.recuadro, tb.recuadro) {
                (Some(x), Some(y)) if x == y => 2.0,
                (None, None) => 1.0,
                _ => 0.0,
            },
            si(hay_linea(ca, cb, self.segmentos)),
            match (ta.zona, tb.zona) {
                (Some(x), Some(y)) if x == y => 2.0,
                (None, None) => 1.0,
                _ => 0.0,
            },
            tipo(ta),
            tipo(tb),
            en_fila(ca),
            en_fila(cb),
            ta.palabras.iter().chain(&tb.palabras).map(|p| p.confianza).fold(1.0, f32::min),
            self.hueco_tipico,
        ]
    }

    /// Reúne los tramos que forman un mismo bloque.
    pub fn agrupar(&self, parejas: Vec<(usize, usize)>) -> Vec<Vec<usize>> {
        let mut grupo: Vec<usize> = (0..self.tramos.len()).collect();
        for (a, b) in parejas {
            if grupo[a] != grupo[b] && VAN_JUNTOS.valor(&self.rasgos(a, b)) > 0.0 {
                let (de, a) = (grupo[b], grupo[a]);
                grupo.iter_mut().filter(|g| **g == de).for_each(|g| *g = a);
            }
        }
        let mut salida: Vec<Vec<usize>> = vec![Vec::new(); self.tramos.len()];
        grupo.into_iter().enumerate().for_each(|(i, g)| salida[g].push(i));
        salida.retain(|g| !g.is_empty());
        salida
    }
}

/// Lo que el modelo ve de una zona que el detector ha tomado por una imagen.
pub const RASGOS_IMAGEN: [&str; 14] = [
    "confianza", "ancho", "alto", "palabras", "renglones", "largo", "cubierto", "seguridad", "letra", "letras_distintas",
    "lineas", "recuadros", "cifras", "minusculas",
];

/// Describe una zona de imagen y las palabras que se han leído dentro. `letra` es el alto habitual de la página.
pub fn rasgos_imagen(zona: &Zona, palabras: &[Palabra], letra: f32, segmentos: &[Segmento], recuadros: &[Rect], ancho: f32) -> [f32; RASGOS_IMAGEN.len()] {
    let n = palabras.len().max(1) as f32;
    let renglones = agrupar_en_lineas(palabras.to_vec());
    let altos = || palabras.iter().map(|p| p.caja.alto);
    let letras = || palabras.iter().flat_map(|p| p.texto.chars());
    let parte = |f: fn(char) -> bool| letras().filter(|c| f(*c)).count() as f32 / letras().count().max(1) as f32;
    let medio = altos().sum::<f32>() / n;
    let dentro = |s: &&Segmento| {
        let medio = (s.desde + s.hasta) / 2.0;
        zona.caja.contiene(if s.horizontal { (medio, s.posicion) } else { (s.posicion, medio) })
    };
    [
        zona.confianza,
        zona.caja.ancho / ancho,
        zona.caja.alto / ancho,
        palabras.len().min(200) as f32,
        renglones.len().min(60) as f32,
        palabras.len() as f32 / renglones.len().max(1) as f32,
        palabras.iter().map(|p| p.caja.area()).sum::<f32>() / zona.caja.area().max(1.0),
        palabras.iter().map(|p| p.confianza).sum::<f32>() / n,
        medio / letra.max(1.0),
        altos().map(|a| (a - medio).abs()).sum::<f32>() / n / medio.max(1.0),
        segmentos.iter().filter(dentro).count().min(60) as f32,
        recuadros.iter().filter(|r| zona.caja.contiene(r.centro())).count().min(30) as f32,
        parte(char::is_numeric),
        parte(char::is_lowercase),
    ]
}

/// Si lo que el detector ha tomado por una imagen es en realidad texto.
pub fn es_texto(rasgos: &[f32; RASGOS_IMAGEN.len()]) -> bool {
    ES_TEXTO.valor(rasgos) > 0.0
}

/// Si en una zona hay varios recuadros separados unos de otros, como los de un formulario.
/// Los que se tocan son las celdas de una tabla.
pub fn hay_formulario(recuadros: &[Rect], zona: &Rect) -> bool {
    let toca = |a: &Rect, b: &Rect| {
        let cerca = |v: f32, w: f32| (v - w).abs() < CERCA;
        (cerca(a.derecha(), b.x) || cerca(b.derecha(), a.x)) && a.solape_y(b) > 0.5 * a.alto.min(b.alto)
            || (cerca(a.abajo(), b.y) || cerca(b.abajo(), a.y)) && a.solape_x(b) > 0.5 * a.ancho.min(b.ancho)
    };
    let suelto = |r: &&Rect| !recuadros.iter().any(|o| o != *r && toca(r, o));
    recuadros.iter().filter(|r| zona.contiene(r.centro())).filter(suelto).count() >= 3
}

/// Si los recuadros de una zona, aunque estén separados, son las casillas de una cuadrícula:
/// muchos y del mismo ancho, en varias filas y columnas. Es una tabla, como un plan de
/// estudios, y no un formulario, donde cada recuadro es tan ancho como su dato.
///
/// No hace falta que estén todos: de los rellenos de color solo se ve algún borde.
pub fn es_cuadricula(recuadros: &[Rect], zona: &Rect) -> bool {
    let dentro: Vec<&Rect> = recuadros.iter().filter(|r| zona.contiene(r.centro())).collect();
    let mut anchos: Vec<f32> = dentro.iter().map(|r| r.ancho).collect();
    anchos.sort_by(f32::total_cmp);
    let Some(&ancho) = anchos.get(anchos.len() / 2) else { return false };
    let iguales: Vec<&&Rect> = dentro.iter().filter(|r| (r.ancho - ancho).abs() < 0.1 * ancho).collect();
    let distintos = |valor: fn(&Rect) -> f32| {
        let mut v: Vec<f32> = iguales.iter().map(|r| valor(r)).collect();
        v.sort_by(f32::total_cmp);
        1 + v.windows(2).filter(|p| p[1] - p[0] > CERCA).count()
    };
    // Las casillas de una letra o una cifra también son todas iguales, pero muy estrechas.
    ancho > 30.0 && iguales.len() >= 8 && iguales.len() * 10 >= 8 * dentro.len() && distintos(|r| r.x) >= 3 && distintos(|r| r.y) >= 3
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn caja(r: &Rect) -> Vec<Segmento> {
        let h = |posicion| Segmento { horizontal: true, posicion, desde: r.x, hasta: r.derecha() };
        let v = |posicion| Segmento { horizontal: false, posicion, desde: r.y, hasta: r.abajo() };
        vec![h(r.y), h(r.abajo()), v(r.x), v(r.derecha())]
    }
    fn texto(t: &str, x: f32, y: f32, alto: f32) -> Vec<(Palabra, Option<usize>)> {
        let mut x = x;
        t.split(' ')
            .map(|t| {
                let caja = Rect { x, y, ancho: 0.5 * alto * t.chars().count() as f32, alto };
                x = caja.derecha() + 0.3 * alto;
                (Palabra { texto: t.into(), caja, confianza: 1.0, estilo: None, texto_ocr: None, lecturas: vec![] }, None)
            })
            .collect()
    }

    #[test]
    fn encuentra_los_recuadros_y_no_su_marco() {
        let (a, b) = (Rect::desde_bordes(50.0, 100.0, 200.0, 125.0), Rect::desde_bordes(210.0, 100.0, 400.0, 125.0));
        let marco = Rect::desde_bordes(40.0, 80.0, 410.0, 140.0);
        let segmentos: Vec<Segmento> = [a, b, marco].iter().flat_map(caja).collect();
        assert_eq!(recuadros(&segmentos), [a, b]);
    }

    #[test]
    fn una_cuadricula_no_es_un_formulario() {
        let zona = Rect::desde_bordes(0.0, 0.0, 600.0, 400.0);
        let casilla = |c: usize, f: usize, ancho: f32| Rect { x: 20.0 + 120.0 * c as f32, y: 20.0 + 40.0 * f as f32, ancho, alto: 25.0 };
        let en_filas = |ancho: fn(usize, usize) -> f32| -> Vec<Rect> { (0..12).map(|i| casilla(i % 4, i / 4, ancho(i % 4, i / 4))).collect() };
        assert!(es_cuadricula(&en_filas(|_, _| 100.0), &zona));
        assert!(!es_cuadricula(&en_filas(|c, f| 40.0 + 15.0 * ((c + f) % 4) as f32), &zona));
        assert!(!es_cuadricula(&en_filas(|_, _| 100.0)[..7], &zona));
    }

    #[test]
    fn cada_dato_va_con_su_etiqueta() {
        let cajas = [Rect::desde_bordes(50.0, 100.0, 125.0, 128.0), Rect::desde_bordes(130.0, 100.0, 220.0, 128.0)];
        let segmentos: Vec<Segmento> = cajas.iter().flat_map(caja).collect();
        let mut palabras = texto("NOMBRE:", 53.0, 101.0, 8.0);
        palabras.extend(texto("PRIMER APELLIDO:", 133.0, 101.0, 8.0));
        palabras.extend(texto("Begoña", 53.0, 111.0, 12.0));
        palabras.extend(texto("Íñiguez", 133.0, 111.0, 12.0));
        let tramos = tramos(palabras, &recuadros(&segmentos), &segmentos);
        let parejas = parejas(&tramos);
        let grupos = Contexto::nuevo(&tramos, &[], &segmentos, 600.0, &parejas).agrupar(parejas);
        let mut textos: Vec<String> = grupos
            .iter()
            .map(|g| g.iter().flat_map(|&i| &tramos[i].palabras).map(|p| p.texto.as_str()).collect::<Vec<_>>().join(" "))
            .collect();
        textos.sort();
        assert_eq!(textos, ["NOMBRE: Begoña", "PRIMER APELLIDO: Íñiguez"]);
    }
}
