use crate::imagen::Segmento;
use crate::lineas::{agrupar_en_lineas, alineacion};
use ce_modelo::{Alineacion, Celda, Linea, Palabra, Rect, Tabla};

/// Distancia, en puntos, a la que dos líneas se consideran la misma o se tocan.
const CERCA: f32 = 3.0;

/// Reconstruye las tablas dibujadas con líneas, incluidas las celdas unidas.
///
/// Devuelve cada tabla con su caja y las celdas todavía sin texto.
pub fn tablas_con_bordes(segmentos: &[Segmento]) -> Vec<(Rect, Tabla)> {
    componentes(segmentos).into_iter().filter_map(|c| construir(&sin_sueltos(c))).collect()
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

/// Quita las verticales cortas que no llegan a ninguna línea horizontal o se salen de la tabla.
///
/// Suelen ser rasgos de una firma, un sello o un dibujo que toca la tabla. Las que siguen
/// a otra en la misma columna se quedan: son un borde que se ha leído a trozos.
fn sin_sueltos(segmentos: Vec<Segmento>) -> Vec<Segmento> {
    let alturas = segmentos.iter().filter(|s| s.horizontal).map(|s| s.posicion);
    let (arriba, abajo) = alturas.fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(y), b.max(y)));
    let sobra = |i: usize| {
        let s = &segmentos[i];
        let llega = |y: f32| {
            segmentos.iter().any(|h| {
                h.horizontal && (h.posicion - y).abs() < 2.0 * CERCA && s.posicion > h.desde - CERCA && s.posicion < h.hasta + CERCA
            })
        };
        let sola = || {
            !segmentos.iter().enumerate().any(|(j, v)| j != i && !v.horizontal && (v.posicion - s.posicion).abs() <= CERCA)
        };
        let fuera = (arriba - s.desde).max(0.0) + (s.hasta - abajo).max(0.0);
        let suelta = fuera > 0.5 * (s.hasta - s.desde) || !(llega(s.desde) || llega(s.hasta));
        !s.horizontal && s.hasta - s.desde < 45.0 && suelta && sola()
    };
    (0..segmentos.len()).filter(|&i| !sobra(i)).map(|i| segmentos[i]).collect()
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

/// Reparte las palabras entre las celdas y repasa las filas y columnas que quedan.
/// Devuelve las que no caben en ninguna.
pub(crate) fn rellenar(tabla: &mut Tabla, palabras: Vec<Palabra>) -> Vec<Palabra> {
    let fuera = repartir(tabla, palabras);
    separar_celdas(tabla);
    separar_filas(tabla);
    quitar_columnas_vacias(tabla);
    fuera
}

/// Reparte las palabras entre las celdas sin cambiar ninguna línea de la tabla.
/// Devuelve las que no caben en ninguna.
pub fn repartir(tabla: &mut Tabla, palabras: Vec<Palabra>) -> Vec<Palabra> {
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

/// Divide una celda ancha si su texto deja libre el borde de las columnas que tiene debajo.
///
/// Pasa en las cabeceras oscuras, donde las líneas entre columnas no se distinguen.
fn separar_celdas(tabla: &mut Tabla) {
    let mut xs = vec![tabla.celdas.iter().map(|c| c.caja.x).fold(f32::MAX, f32::min)];
    for ancho in &tabla.anchos {
        xs.push(xs[xs.len() - 1] + ancho);
    }
    let mut celdas = Vec::with_capacity(tabla.celdas.len());
    for c in std::mem::take(&mut tabla.celdas) {
        let alto = c.lineas.iter().map(|l| l.caja.alto).fold(0.0, f32::max);
        // Hueco sin texto alrededor de una vertical, si hay texto a los dos lados.
        let hueco = |x: f32| {
            let palabras = || c.lineas.iter().flat_map(|l| &l.palabras).map(|p| &p.caja);
            let izquierda = palabras().filter(|p| p.centro().0 < x).map(Rect::derecha).reduce(f32::max)?;
            let derecha = palabras().filter(|p| p.centro().0 >= x).map(|p| p.x).reduce(f32::min)?;
            (izquierda < x && derecha > x).then_some(derecha - izquierda)
        };
        let (primera, ultima) = (c.columna as usize, (c.columna + c.columnas_unidas) as usize);
        let cortes: Vec<usize> = (primera + 1..ultima).filter(|&k| hueco(xs[k]).is_some_and(|h| h > 1.8 * alto)).collect();
        // Ha de haber un texto por columna; si no, la celda es ancha de verdad.
        let con_texto = |k: usize| c.lineas.iter().flat_map(|l| &l.palabras).any(|p| (xs[k]..xs[k + 1]).contains(&p.caja.centro().0));
        let completa = cortes.len() + 1 == ultima - primera && (primera..ultima).all(con_texto);
        let cortes = if completa { cortes } else { Vec::new() };
        let bordes: Vec<usize> = [primera].into_iter().chain(cortes).chain([ultima]).collect();
        for w in bordes.windows(2) {
            let caja = Rect::desde_bordes(xs[w[0]], c.caja.y, xs[w[1]], c.caja.abajo());
            let dentro = |p: &&Palabra| bordes.len() == 2 || caja.contiene(p.caja.centro());
            let lineas = agrupar_en_lineas(c.lineas.iter().flat_map(|l| &l.palabras).filter(dentro).cloned().collect());
            celdas.push(Celda {
                columna: w[0] as u32,
                columnas_unidas: (w[1] - w[0]) as u32,
                alineacion: alineacion(&lineas, &caja),
                caja,
                lineas,
                ..c.clone()
            });
        }
    }
    tabla.celdas = celdas;
}

/// Quita las columnas estrechas sin nada escrito: son bordes dobles o la marca de un doblez.
fn quitar_columnas_vacias(tabla: &mut Tabla) {
    let izquierda = tabla.celdas.iter().map(|c| c.caja.x).fold(f32::MAX, f32::min);
    let mut k = 0;
    while k < tabla.columnas {
        let suya = |c: &&Celda| c.columna <= k && k < c.columna + c.columnas_unidas;
        let sobra = tabla.columnas > 2
            && tabla.anchos[k as usize] < 9.0
            && tabla.celdas.iter().filter(suya).all(|c| c.columnas_unidas > 1 || c.lineas.is_empty());
        if !sobra {
            k += 1;
            continue;
        }
        // Su sitio pasa a la columna con la que ya estaba unida en más filas.
        let ancho = tabla.anchos.remove(k as usize);
        let unidas = |f: &dyn Fn(&Celda) -> bool| tabla.celdas.iter().filter(|c| c.columnas_unidas > 1 && f(c)).count();
        let a_la_siguiente = k == 0
            || k + 1 < tabla.columnas && unidas(&|c| c.columna == k) > unidas(&|c| c.columna + c.columnas_unidas == k + 1);
        tabla.anchos[if a_la_siguiente { k } else { k - 1 } as usize] += ancho;
        tabla.columnas -= 1;
        tabla.celdas.retain(|c| c.columna != k || c.columnas_unidas > 1);
        for c in &mut tabla.celdas {
            if c.columna > k {
                c.columna -= 1;
            } else if c.columna + c.columnas_unidas > k {
                c.columnas_unidas -= 1;
            }
        }
        let mut xs = vec![izquierda];
        for a in &tabla.anchos {
            xs.push(xs[xs.len() - 1] + a);
        }
        for c in &mut tabla.celdas {
            let (x0, x1) = (xs[c.columna as usize], xs[(c.columna + c.columnas_unidas) as usize]);
            c.caja = Rect::desde_bordes(x0, c.caja.y, x1, c.caja.abajo());
        }
    }
}

/// Separa en filas los renglones de una tabla que solo tiene líneas entre las columnas.
///
/// Es lo habitual en las cuentas: una línea bajo la cabecera, otra sobre el total y,
/// entre ellas, un importe en cada renglón. Se nota en que alguna columna es una pila
/// de números y cada uno está a la altura de un renglón de las demás.
fn separar_filas(tabla: &mut Tabla) {
    let mut f = 0;
    while f < tabla.filas {
        let cortes = cortes_de_fila(tabla, f);
        if !cortes.is_empty() {
            partir_fila(tabla, f, &cortes);
        }
        f += cortes.len() as u32 + 1;
    }
}

/// Alturas por las que hay que cortar una fila. Vacío si no tiene varias dentro.
fn cortes_de_fila(tabla: &Tabla, fila: u32) -> Vec<f32> {
    let celdas: Vec<&Celda> = tabla.celdas.iter().filter(|c| c.fila <= fila && fila < c.fila + c.filas_unidas).collect();
    let numerica = |c: &&&Celda| c.lineas.len() >= 3 && c.lineas.iter().filter(|l| es_numero(l)).count() * 5 >= c.lineas.len() * 4;
    let numericas = celdas.iter().filter(numerica).count();
    if numericas == 0 || celdas.iter().any(|c| c.filas_unidas > 1 && !c.lineas.is_empty()) {
        return Vec::new();
    }
    // Renglones de toda la fila, con cuántas celdas tiene cada uno. Se comparan sus
    // centros: en letra pequeña las cajas de dos renglones seguidos se pisan.
    let mut lineas: Vec<&Linea> = celdas.iter().flat_map(|c| &c.lineas).collect();
    lineas.sort_by(|a, b| a.caja.centro().1.total_cmp(&b.caja.centro().1));
    let mut renglones: Vec<Vec<f32>> = Vec::new();
    for l in &lineas {
        let y = l.caja.centro().1;
        match renglones.last_mut() {
            Some(r) if y - r[0] < 0.55 * l.caja.alto => r.push(y),
            _ => renglones.push(vec![y]),
        }
    }
    // En un texto de varias líneas junto a unos números, estos no van a la par.
    let acompanados = renglones.iter().filter(|r| r.len() >= 2).count();
    if renglones.len() < 3 || acompanados * 3 < renglones.len() * 2 {
        return Vec::new();
    }
    let centro = |r: &[f32]| r.iter().sum::<f32>() / r.len() as f32;
    renglones.windows(2).map(|w| (centro(&w[0]) + centro(&w[1])) / 2.0).collect()
}

/// Un importe, un porcentaje, una cantidad o un guion en su lugar.
fn es_numero(l: &Linea) -> bool {
    let t = l.texto();
    let cifras = t.chars().filter(char::is_ascii_digit).count();
    let letras = t.chars().filter(|c| c.is_alphabetic()).count();
    (cifras > 0 && letras == 0) || matches!(t.as_str(), "-" | "–" | "—")
}

fn partir_fila(tabla: &mut Tabla, fila: u32, cortes: &[f32]) {
    let mas = cortes.len() as u32;
    let arriba = tabla.celdas.iter().map(|c| c.caja.y).fold(f32::MAX, f32::min);
    let y0 = arriba + tabla.altos[..fila as usize].iter().sum::<f32>();
    let y1 = y0 + tabla.altos[fila as usize];
    let ys: Vec<f32> = [y0].into_iter().chain(cortes.iter().copied()).chain([y1]).collect();
    let mut celdas = Vec::with_capacity(tabla.celdas.len());
    for mut c in std::mem::take(&mut tabla.celdas) {
        if c.fila > fila {
            c.fila += mas;
        } else if c.fila + c.filas_unidas > fila + 1 || c.fila < fila {
            c.filas_unidas += mas;
        } else if c.fila == fila {
            for i in 0..=mas {
                let caja = Rect::desde_bordes(c.caja.x, ys[i as usize], c.caja.derecha(), ys[i as usize + 1]);
                let lineas: Vec<Linea> = c.lineas.iter().filter(|l| caja.contiene(l.caja.centro())).cloned().collect();
                celdas.push(Celda { fila: fila + i, caja, alineacion: alineacion(&lineas, &caja), lineas, ..c.clone() });
            }
            continue;
        }
        celdas.push(c);
    }
    celdas.sort_by_key(|c| (c.fila, c.columna));
    tabla.celdas = celdas;
    tabla.altos.splice(fila as usize..=fila as usize, ys.windows(2).map(|w| w[1] - w[0]));
    tabla.filas += mas;
}

/// Separa una palabra que el OCR ha leído de corrido por encima de un borde: `1ABDON`.
fn partir_por_bordes(p: Palabra, celdas: &[Celda]) -> Vec<Palabra> {
    let letras: Vec<char> = p.texto.chars().collect();
    // El texto digital ya viene separado, y sus cajas son exactas.
    if p.estilo.is_some() || letras.len() < 2 {
        return vec![p];
    }
    let y = p.caja.centro().1;
    // La caja de una palabra se sale un poco de sus letras: tiene que asomar más de media.
    let margen = (0.25 * p.caja.alto).max(0.6 * p.caja.ancho / letras.len() as f32);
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

/// Centro del trozo más ancho del hueco por el que pasan menos líneas de texto.
///
/// Así el corte no parte un nombre largo que invade el hueco.
fn mas_libre(tapan: &[usize], inicio: usize) -> f32 {
    let menos = tapan.iter().min().copied().unwrap_or(0);
    let (mut mejor, mut desde) = ((0, 0), 0);
    for i in 0..=tapan.len() {
        if i == tapan.len() || tapan[i] > menos {
            if i - desde > mejor.1 - mejor.0 {
                mejor = (desde, i);
            }
            desde = i + 1;
        }
    }
    inicio as f32 + (mejor.0 + mejor.1) as f32 / 2.0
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
    let tapan: Vec<usize> = (0..pasos)
        .map(|i| {
            let x = caja.x + i as f32;
            let toca = |l: &&Linea| l.palabras.iter().any(|p| x >= p.caja.x - 0.5 && x <= p.caja.derecha() + 0.5);
            lineas.iter().filter(toca).count()
        })
        .collect();
    // Un hueco que se repite en muchas filas no es un espacio normal, aunque sea estrecho.
    let minimo = alto * if lineas.len() >= 4 { 0.45 } else { 0.7 };
    let mut cortes = Vec::new();
    let mut i = 0;
    while i < pasos {
        let inicio = i;
        while i < pasos && tapan[i] <= permitidas {
            i += 1;
        }
        // Los márgenes exteriores no separan columnas.
        if inicio > 0 && i < pasos && (i - inicio) as f32 >= minimo {
            cortes.push(caja.x + mas_libre(&tapan[inicio..i], inicio));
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
            // Un texto que invade la columna siguiente no se lleva lo que hay en ella.
            if let Some((a, b, ps)) = trozos.last_mut()
                && *a < c0
                && c0 <= *b
                && ps.last().is_some_and(|q| p.caja.x - q.caja.derecha() > 0.8 * alto)
            {
                *b = c0 - 1;
            }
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
    fn no_corta_la_primera_letra_de_una_palabra_que_solo_roza_el_borde() {
        let s = [h(0.0, 0.0, 200.0), h(20.0, 0.0, 200.0), h(40.0, 0.0, 200.0),
            v(0.0, 0.0, 40.0), v(30.0, 0.0, 40.0), v(200.0, 0.0, 40.0)];
        let mut t = tablas_con_bordes(&s).remove(0).1;
        let apellido = Palabra { caja: Rect { x: 27.0, y: 4.0, ancho: 34.6, alto: 11.5 }, ..palabra("OLIVAS", 0.0, 0.0) };
        rellenar(&mut t, vec![palabra("154", 4.0, 5.0), apellido]);
        assert_eq!((t.celdas[0].texto().as_str(), t.celdas[1].texto().as_str()), ("154", "OLIVAS"));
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

    fn fila(textos: &[(&str, f32)], y: f32) -> Vec<Palabra> {
        textos.iter().map(|&(t, x)| palabra(t, x, y)).collect()
    }

    #[test]
    fn separa_los_renglones_de_una_cuenta_sin_lineas_entre_ellos() {
        // Solo hay líneas entre columnas, bajo la cabecera y al final.
        let mut s: Vec<Segmento> = [0.0, 20.0, 90.0].map(|y| h(y, 0.0, 300.0)).to_vec();
        s.extend([0.0, 200.0, 300.0].map(|x| v(x, 0.0, 90.0)));
        let (_, mut tabla) = tablas_con_bordes(&s).remove(0);
        let mut palabras = fila(&[("Cuenta", 5.0), ("Saldo", 210.0)], 5.0);
        for (i, (nombre, saldo)) in [("Caja", "1.200,00"), ("Bancos", "350,10"), ("Clientes", "-"), ("Total", "1.550,10")].into_iter().enumerate() {
            palabras.extend(fila(&[(nombre, 5.0), (saldo, 210.0)], 25.0 + 16.0 * i as f32));
        }
        assert!(rellenar(&mut tabla, palabras).is_empty());
        assert_eq!((tabla.filas, tabla.columnas, tabla.altos.len()), (5, 2, 5));
        let textos: Vec<String> = tabla.celdas.iter().filter(|c| c.columna == 1).map(|c| c.lineas[0].texto()).collect();
        assert_eq!(textos, ["Saldo", "1.200,00", "350,10", "-", "1.550,10"]);
    }

    #[test]
    fn no_parte_una_celda_de_texto_junto_a_un_numero() {
        let mut s: Vec<Segmento> = [0.0, 60.0, 120.0].map(|y| h(y, 0.0, 300.0)).to_vec();
        s.extend([0.0, 200.0, 300.0].map(|x| v(x, 0.0, 120.0)));
        let (_, mut tabla) = tablas_con_bordes(&s).remove(0);
        let mut palabras = Vec::new();
        for y in [5.0, 20.0, 35.0, 65.0, 80.0, 95.0] {
            palabras.push(palabra("descripción", 5.0, y));
        }
        palabras.extend([palabra("12,50", 210.0, 20.0), palabra("8,00", 210.0, 80.0)]);
        rellenar(&mut tabla, palabras);
        assert_eq!(tabla.filas, 2);
    }

    #[test]
    fn quita_la_columna_que_deja_un_borde_doble() {
        let mut s: Vec<Segmento> = [0.0, 20.0, 40.0].map(|y| h(y, 0.0, 306.0)).to_vec();
        s.extend([0.0, 100.0, 106.0, 306.0].map(|x| v(x, 0.0, 40.0)));
        let (_, mut tabla) = tablas_con_bordes(&s).remove(0);
        assert_eq!(tabla.columnas, 3);
        let mut palabras = fila(&[("a", 10.0), ("b", 150.0)], 5.0);
        palabras.extend(fila(&[("c", 10.0), ("d", 150.0)], 25.0));
        rellenar(&mut tabla, palabras);
        assert_eq!((tabla.columnas, tabla.celdas.len()), (2, 4));
        assert_eq!(tabla.anchos.iter().sum::<f32>(), 306.0);
        assert!(tabla.celdas.iter().all(|c| c.lineas.len() == 1));
    }

    #[test]
    fn un_rasgo_de_firma_no_crea_una_columna() {
        let mut s: Vec<Segmento> = [0.0, 50.0, 100.0].map(|y| h(y, 0.0, 300.0)).to_vec();
        s.extend([0.0, 150.0, 300.0].map(|x| v(x, 0.0, 100.0)));
        s.push(v(220.0, 95.0, 130.0));
        assert_eq!(tablas_con_bordes(&s)[0].1.columnas, 2);
    }
}
