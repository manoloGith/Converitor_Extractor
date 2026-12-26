use crate::imagen::Segmento;
use crate::lineas::{agrupar_en_lineas, alineacion};
use ce_modelo::{Alineacion, Celda, Linea, Palabra, Rect, Tabla};

/// Distancia, en puntos, a la que dos líneas se consideran la misma o se tocan.
const CERCA: f32 = 3.0;

/// Reconstruye las tablas dibujadas con líneas, incluidas las celdas unidas.
///
/// Devuelve cada tabla con su caja y las celdas todavía sin texto.
pub fn tablas_con_bordes(segmentos: &[Segmento]) -> Vec<(Rect, Tabla)> {
    componentes(segmentos).iter().filter_map(|c| construir(c)).collect()
}

/// Separa los segmentos en grupos que se tocan entre sí.
fn componentes(segmentos: &[Segmento]) -> Vec<Vec<Segmento>> {
    let mut grupo: Vec<usize> = (0..segmentos.len()).collect();
    fn raiz(g: &mut [usize], mut i: usize) -> usize {
        while g[i] != i {
            g[i] = g[g[i]];
            i = g[i];
        }
        i
    }
    for i in 0..segmentos.len() {
        for j in 0..i {
            let (a, b) = (&segmentos[i], &segmentos[j]);
            let toca = |s: &Segmento, v: f32| v > s.desde - CERCA && v < s.hasta + CERCA;
            if a.horizontal != b.horizontal && toca(a, b.posicion) && toca(b, a.posicion) {
                let (ra, rb) = (raiz(&mut grupo, i), raiz(&mut grupo, j));
                grupo[ra] = rb;
            }
        }
    }
    let mut salida: Vec<(usize, Vec<Segmento>)> = Vec::new();
    for (i, s) in segmentos.iter().enumerate() {
        let r = raiz(&mut grupo, i);
        match salida.iter_mut().find(|(q, _)| *q == r) {
            Some((_, v)) => v.push(*s),
            None => salida.push((r, vec![*s])),
        }
    }
    salida.into_iter().map(|(_, v)| v).collect()
}

fn agrupar_posiciones(mut v: Vec<f32>) -> Vec<f32> {
    v.sort_by(f32::total_cmp);
    let mut salida: Vec<(f32, u32)> = Vec::new();
    for p in v {
        match salida.last_mut() {
            Some((suma, n)) if p - *suma / *n as f32 <= CERCA => {
                *suma += p;
                *n += 1;
            }
            _ => salida.push((p, 1)),
        }
    }
    salida.into_iter().map(|(s, n)| s / n as f32).collect()
}

fn construir(segmentos: &[Segmento]) -> Option<(Rect, Tabla)> {
    let mut segmentos = segmentos.to_vec();
    let de = |segs: &[Segmento], h: bool| segs.iter().filter(|s| s.horizontal == h).map(|s| s.posicion).collect::<Vec<_>>();
    let ys = agrupar_posiciones(de(&segmentos, true));
    let mut xs = agrupar_posiciones(de(&segmentos, false));
    if ys.len() < 2 || xs.is_empty() {
        return None;
    }
    // Muchas tablas no dibujan los bordes laterales: se añaden donde acaban las horizontales.
    let (arriba, abajo) = (ys[0], ys[ys.len() - 1]);
    let extremo = |f: fn(f32, f32) -> f32, g: fn(&Segmento) -> f32| {
        segmentos.iter().filter(|s| s.horizontal).map(g).reduce(f)
    };
    let izquierda = extremo(f32::min, |s| s.desde)?;
    let derecha = extremo(f32::max, |s| s.hasta)?;
    for (x, falta) in [(izquierda, xs[0] - izquierda > 3.0 * CERCA), (derecha, derecha - xs[xs.len() - 1] > 3.0 * CERCA)] {
        if falta {
            xs.push(x);
            segmentos.push(Segmento { horizontal: false, posicion: x, desde: arriba, hasta: abajo });
        }
    }
    xs.sort_by(f32::total_cmp);
    if xs.len() < 2 {
        return None;
    }
    let (filas, columnas) = (ys.len() - 1, xs.len() - 1);

    // Hay borde si alguna línea cubre la mayor parte del lado que separa dos celdas.
    let hay_borde = |horizontal: bool, posicion: f32, desde: f32, hasta: f32| {
        let cubierto: f32 = segmentos
            .iter()
            .filter(|s| s.horizontal == horizontal && (s.posicion - posicion).abs() <= CERCA + 1.0)
            .map(|s| (s.hasta.min(hasta) - s.desde.max(desde)).max(0.0))
            .sum();
        cubierto > 0.6 * (hasta - desde)
    };
    let mut usada = vec![false; filas * columnas];
    let mut celdas = Vec::new();
    for f in 0..filas {
        for c in 0..columnas {
            if usada[f * columnas + c] {
                continue;
            }
            // Crece a la derecha y luego hacia abajo mientras no haya bordes en medio.
            let mut ancho = 1;
            while c + ancho < columnas
                && !usada[f * columnas + c + ancho]
                && !hay_borde(false, xs[c + ancho], ys[f], ys[f + 1])
            {
                ancho += 1;
            }
            let mut alto = 1;
            while f + alto < filas
                && (c..c + ancho).all(|k| !hay_borde(true, ys[f + alto], xs[k], xs[k + 1]))
                && (c + 1..c + ancho).all(|k| !hay_borde(false, xs[k], ys[f + alto], ys[f + alto + 1]))
            {
                alto += 1;
            }
            for i in f..f + alto {
                usada[i * columnas + c..i * columnas + c + ancho].fill(true);
            }
            celdas.push(Celda {
                fila: f as u32,
                columna: c as u32,
                filas_unidas: alto as u32,
                columnas_unidas: ancho as u32,
                caja: Rect::desde_bordes(xs[c], ys[f], xs[c + ancho], ys[f + alto]),
                alineacion: Alineacion::Izquierda,
                lineas: Vec::new(),
            });
        }
    }
    // Un recuadro, o varios apilados, son marcos y no una tabla.
    if celdas.len() < 2 || celdas.iter().all(|c| c.columnas_unidas as usize == columnas) {
        return None;
    }
    let tabla = Tabla {
        filas: filas as u32,
        columnas: columnas as u32,
        con_bordes: true,
        anchos: xs.windows(2).map(|w| w[1] - w[0]).collect(),
        altos: ys.windows(2).map(|w| w[1] - w[0]).collect(),
        celdas,
    };
    Some((Rect::desde_bordes(xs[0], ys[0], xs[columnas], ys[filas]), tabla))
}

/// Reparte las palabras entre las celdas de una tabla. Devuelve las que no caben en ninguna.
pub(crate) fn rellenar(tabla: &mut Tabla, palabras: Vec<Palabra>) -> Vec<Palabra> {
    let mut por_celda: Vec<Vec<Palabra>> = vec![Vec::new(); tabla.celdas.len()];
    let mut fuera = Vec::new();
    for p in palabras.into_iter().flat_map(|p| partir_por_bordes(p, &tabla.celdas)) {
        match tabla.celdas.iter().position(|c| c.caja.contiene(p.caja.centro())) {
            Some(i) => por_celda[i].push(p),
            None => fuera.push(p),
        }
    }
    for (celda, ps) in tabla.celdas.iter_mut().zip(por_celda) {
        celda.lineas = agrupar_en_lineas(ps);
        celda.alineacion = alineacion(&celda.lineas, &celda.caja);
    }
    fuera
}

/// Separa una palabra que el OCR ha leído de corrido por encima de un borde: `1ABDON`.
fn partir_por_bordes(p: Palabra, celdas: &[Celda]) -> Vec<Palabra> {
    let letras: Vec<char> = p.texto.chars().collect();
    // El texto digital ya viene separado, y sus cajas son exactas.
    if p.estilo.is_some() || letras.len() < 2 {
        return vec![p];
    }
    let y = p.caja.centro().1;
    let margen = 0.25 * p.caja.alto;
    let borde = celdas
        .iter()
        .filter(|c| y > c.caja.y && y < c.caja.abajo())
        .map(|c| c.caja.x)
        .find(|&x| x > p.caja.x + margen && x < p.caja.derecha() - margen);
    let Some(x) = borde else { return vec![p] };
    let ideal = (x - p.caja.x) / p.caja.ancho * letras.len() as f32;
    // Mejor si justo ahí se pasa de cifras a letras.
    let corte = (1..letras.len())
        .min_by(|&a, &b| {
            let coste = |i: usize| {
                let cambia = letras[i - 1].is_ascii_digit() != letras[i].is_ascii_digit();
                (i as f32 - ideal).abs() - if cambia { 1.5 } else { 0.0 }
            };
            coste(a).total_cmp(&coste(b))
        })
        .unwrap_or(1);
    let parte = |ls: &[char], x0: f32, x1: f32| Palabra {
        texto: ls.iter().collect(),
        caja: Rect::desde_bordes(x0, p.caja.y, x1, p.caja.abajo()),
        // Las del entero no valen para un trozo.
        lecturas: vec![],
        ..p.clone()
    };
    let resto = parte(&letras[corte..], x + 0.1, p.caja.derecha());
    let mut partes = vec![parte(&letras[..corte], p.caja.x, x - 0.1)];
    partes.extend(partir_por_bordes(resto, celdas));
    partes
}

/// Reconstruye una tabla sin líneas a partir de los huecos entre sus columnas.
///
/// Devuelve las palabras si no encuentra al menos dos columnas y dos filas.
pub fn tabla_sin_bordes(caja: Rect, palabras: Vec<Palabra>) -> Result<Tabla, Vec<Palabra>> {
    let lineas = agrupar_en_lineas(palabras);
    let devolver = |ls: Vec<Linea>| ls.into_iter().flat_map(|l| l.palabras).collect::<Vec<_>>();
    let mut altos: Vec<f32> = lineas.iter().map(|l| l.caja.alto).collect();
    altos.sort_by(f32::total_cmp);
    let Some(&alto) = altos.get(altos.len() / 2) else { return Err(Vec::new()) };

    // Un hueco de columna puede quedar tapado por alguna fila, como un encabezado común.
    let permitidas = lineas.len() / 6;
    let pasos = caja.ancho.ceil().max(1.0) as usize;
    let libre: Vec<bool> = (0..pasos)
        .map(|i| {
            let x = caja.x + i as f32;
            let tapan = lineas.iter().filter(|l| {
                l.palabras.iter().any(|p| x >= p.caja.x - 0.5 && x <= p.caja.derecha() + 0.5)
            });
            tapan.count() <= permitidas
        })
        .collect();
    // Un hueco que se repite en muchas filas no es un espacio normal, aunque sea estrecho.
    let minimo = alto * if lineas.len() >= 4 { 0.45 } else { 0.7 };
    let mut cortes = Vec::new();
    let mut i = 0;
    while i < pasos {
        let inicio = i;
        while i < pasos && libre[i] {
            i += 1;
        }
        // Los márgenes exteriores no separan columnas.
        if inicio > 0 && i < pasos && (i - inicio) as f32 >= minimo {
            cortes.push(caja.x + (inicio + i) as f32 / 2.0);
        }
        i = i.max(inicio) + 1;
    }
    let xs: Vec<f32> = [caja.x].into_iter().chain(cortes).chain([caja.derecha()]).collect();
    let columnas = xs.len() - 1;
    if columnas < 2 || lineas.len() < 2 {
        return Err(devolver(lineas));
    }
    let columna_de = |x: f32| (0..columnas).rfind(|&c| x >= xs[c]).unwrap_or(0);

    // Cada fila es una línea o varias, si la siguiente solo continúa alguna celda.
    let mut filas: Vec<Vec<Linea>> = Vec::new();
    let distancias: Vec<f32> = lineas.windows(2).map(|w| w[1].caja.y - w[0].caja.y).collect();
    let mut ordenadas = distancias.clone();
    ordenadas.sort_by(f32::total_cmp);
    let tipica = ordenadas[ordenadas.len() / 2];
    for (n, linea) in lineas.into_iter().enumerate() {
        let empieza_vacia = linea.palabras.first().is_some_and(|p| columna_de(p.caja.centro().0) > 0);
        let continua = n > 0 && empieza_vacia && distancias[n - 1] < 0.8 * tipica;
        match filas.last_mut() {
            Some(f) if continua => f.push(linea),
            _ => filas.push(vec![linea]),
        }
    }
    let mut ys = vec![caja.y];
    for w in filas.windows(2) {
        let fin = w[0].iter().map(|l| l.caja.abajo()).fold(f32::MIN, f32::max);
        ys.push((fin + w[1][0].caja.y) / 2.0);
    }
    ys.push(caja.abajo().max(ys[ys.len() - 1] + alto));

    let mut celdas = Vec::new();
    for (f, fila) in filas.into_iter().enumerate() {
        // Trozos de texto seguido; el que cruza un corte ocupa varias columnas.
        let mut trozos: Vec<(usize, usize, Vec<Palabra>)> = Vec::new();
        for p in fila.into_iter().flat_map(|l| l.palabras) {
            let (c0, c1) = (columna_de(p.caja.x + 0.5), columna_de(p.caja.derecha() - 0.5));
            let pegado = trozos.iter_mut().find(|(a, b, ps)| {
                let hueco = ps.last().map_or(f32::MAX, |q: &Palabra| p.caja.x - q.caja.derecha());
                (c0 <= *b && c1 >= *a) || (c0 == *b + 1 && hueco > 0.0 && hueco < 0.45 * alto)
            });
            match pegado {
                Some((a, b, ps)) => {
                    *a = (*a).min(c0);
                    *b = (*b).max(c1);
                    ps.push(p);
                }
                None => trozos.push((c0, c1, vec![p])),
            }
        }
        trozos.sort_by_key(|t| t.0);
        // Al crecer, un trozo puede haber alcanzado las columnas de otro: son la misma celda.
        trozos.dedup_by(|b, a| {
            let juntos = b.0 <= a.1;
            if juntos {
                a.1 = a.1.max(b.1);
                a.2.append(&mut b.2);
            }
            juntos
        });
        let mut siguiente = 0;
        let mut celda = |c0: usize, c1: usize, ps: Vec<Palabra>| {
            let caja = Rect::desde_bordes(xs[c0], ys[f], xs[c1 + 1], ys[f + 1]);
            let lineas = agrupar_en_lineas(ps);
            celdas.push(Celda {
                fila: f as u32,
                columna: c0 as u32,
                filas_unidas: 1,
                columnas_unidas: (c1 - c0 + 1) as u32,
                caja,
                alineacion: alineacion(&lineas, &caja),
                lineas,
            });
        };
        for (c0, c1, ps) in trozos {
            (siguiente..c0).for_each(|c| celda(c, c, Vec::new()));
            celda(c0, c1, ps);
            siguiente = c1 + 1;
        }
        (siguiente..columnas).for_each(|c| celda(c, c, Vec::new()));
    }
    Ok(Tabla {
        filas: ys.len() as u32 - 1,
        columnas: columnas as u32,
        con_bordes: false,
        anchos: xs.windows(2).map(|w| w[1] - w[0]).collect(),
        altos: ys.windows(2).map(|w| w[1] - w[0]).collect(),
        celdas,
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn h(y: f32, desde: f32, hasta: f32) -> Segmento {
        Segmento { horizontal: true, posicion: y, desde, hasta }
    }
    fn v(x: f32, desde: f32, hasta: f32) -> Segmento {
        Segmento { horizontal: false, posicion: x, desde, hasta }
    }
    fn palabra(texto: &str, x: f32, y: f32) -> Palabra {
        let caja = Rect { x, y, ancho: 5.0 * texto.chars().count() as f32, alto: 10.0 };
        Palabra { texto: texto.into(), caja, confianza: 1.0, estilo: None, texto_ocr: None, lecturas: vec![] }
    }

    #[test]
    fn una_celda_de_varias_lineas_puede_ocupar_columnas_de_otra() {
        let p = |t: &str, x: f32, y: f32, ancho: f32| Palabra {
            texto: t.into(),
            caja: Rect { x, y, ancho, alto: 10.0 },
            confianza: 1.0,
            estilo: None,
            texto_ocr: None,
            lecturas: vec![],
        };
        let mut palabras: Vec<Palabra> = (0..12)
            .flat_map(|f| (0..3).map(move |c| (f, c)))
            .map(|(f, c)| p("dato", 100.0 * c as f32, 30.0 * f as f32, 40.0))
            .collect();
        // Segunda línea de la última celda, que empieza en la columna anterior.
        palabras.push(p("continuación", 110.0, 342.0, 125.0));
        let caja = Rect::envolver(palabras.iter().map(|p| &p.caja)).unwrap();
        let t = tabla_sin_bordes(caja, palabras).unwrap();
        assert_eq!(t.columnas, 3);
        for f in 0..t.filas {
            let ancho: u32 = t.celdas.iter().filter(|c| c.fila == f).map(|c| c.columnas_unidas).sum();
            assert_eq!(ancho, 3, "fila {f}");
        }
    }

    #[test]
    fn celdas_unidas_en_filas_y_columnas() {
        // Asignatura (2 filas) | Horario (2 columnas) / Día | Hora
        let s = [h(0.0, 0.0, 300.0), h(20.0, 100.0, 300.0), h(40.0, 0.0, 300.0), h(60.0, 0.0, 300.0),
            v(0.0, 0.0, 60.0), v(100.0, 0.0, 60.0), v(200.0, 20.0, 60.0), v(300.0, 0.0, 60.0)];
        let t = tablas_con_bordes(&s);
        assert_eq!(t.len(), 1);
        let t = &t[0].1;
        assert_eq!((t.filas, t.columnas, t.celdas.len()), (3, 3, 7));
        assert_eq!(t.celda(1, 0).unwrap().filas_unidas, 2);
        assert_eq!(t.celda(0, 2).unwrap().columnas_unidas, 2);
    }

    #[test]
    fn separa_palabras_pegadas_por_un_borde() {
        let s = [h(0.0, 0.0, 100.0), h(20.0, 0.0, 100.0), h(40.0, 0.0, 100.0),
            v(0.0, 0.0, 40.0), v(14.0, 0.0, 40.0), v(100.0, 0.0, 40.0)];
        let mut t = tablas_con_bordes(&s).remove(0).1;
        let fuera = rellenar(&mut t, vec![palabra("1ABDON", 4.0, 5.0), palabra("23BLANC", 2.0, 25.0)]);
        assert!(fuera.is_empty());
        let textos: Vec<String> = t.celdas.iter().map(Celda::texto).collect();
        assert_eq!(textos, ["1", "ABDON", "23", "BLANC"]);
    }

    #[test]
    fn un_marco_no_es_tabla_y_las_abiertas_se_cierran() {
        let marco = [h(0.0, 0.0, 100.0), h(50.0, 0.0, 100.0), v(0.0, 0.0, 50.0), v(100.0, 0.0, 50.0)];
        assert!(tablas_con_bordes(&marco).is_empty());
        let abierta = [h(0.0, 0.0, 100.0), h(20.0, 0.0, 100.0), h(40.0, 0.0, 100.0), v(50.0, 0.0, 40.0)];
        let t = tablas_con_bordes(&abierta);
        assert_eq!((t[0].1.filas, t[0].1.columnas), (2, 2));
    }

    #[test]
    fn columnas_por_huecos() {
        let ps = vec![
            palabra("Zona", 0.0, 0.0), palabra("2015", 100.0, 0.0), palabra("2025", 160.0, 0.0),
            palabra("Delta", 0.0, 20.0), palabra("del", 28.0, 20.0), palabra("Ebro", 46.0, 20.0),
            palabra("8.020", 100.0, 20.0), palabra("8.340", 160.0, 20.0),
            palabra("Daimiel", 0.0, 40.0), palabra("1.430", 160.0, 40.0),
        ];
        let t = tabla_sin_bordes(Rect::desde_bordes(0.0, 0.0, 190.0, 50.0), ps).unwrap();
        assert_eq!((t.filas, t.columnas), (3, 3));
        assert_eq!(t.celda(1, 0).unwrap().texto(), "Delta del Ebro");
        assert_eq!(t.celda(2, 1).unwrap().texto(), "");
        assert_eq!(t.celda(2, 2).unwrap().texto(), "1.430");
    }

    #[test]
    fn un_parrafo_no_es_una_tabla() {
        let ps = vec![palabra("uno", 0.0, 0.0), palabra("dos", 18.0, 0.0), palabra("tres", 0.0, 12.0)];
        assert_eq!(tabla_sin_bordes(Rect::desde_bordes(0.0, 0.0, 60.0, 25.0), ps).unwrap_err().len(), 3);
    }
}
