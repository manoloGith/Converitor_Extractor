use ce_modelo::{Bloque, Rect};

/// Margen que se perdona cuando dos bloques se pisan un poco.
const TOLERANCIA: f32 = 3.0;

/// Coloca los bloques en orden de lectura y devuelve cuántas columnas tiene la página.
///
/// Encabezados al principio y pies al final. El cuerpo se divide por los huecos
/// verticales (columnas) y horizontales (franjas), de fuera hacia dentro.
pub fn ordenar(bloques: Vec<Bloque>, ancho: f32, alto: f32) -> (Vec<Bloque>, u32) {
    let (marginales, cuerpo): (Vec<_>, Vec<_>) = bloques.into_iter().partition(|b| b.tipo.es_marginal());
    let (mut arriba, mut abajo): (Vec<_>, Vec<_>) =
        marginales.into_iter().partition(|b| b.caja.centro().1 < alto / 2.0);
    for grupo in [&mut arriba, &mut abajo] {
        grupo.sort_by(|a, b| a.caja.y.total_cmp(&b.caja.y).then(a.caja.x.total_cmp(&b.caja.x)));
    }
    let mut columnas = 1;
    let mut salida = arriba;
    dividir(cuerpo, ancho, &mut salida, &mut columnas);
    salida.append(&mut abajo);
    (salida, columnas)
}

fn dividir(mut bloques: Vec<Bloque>, ancho_pagina: f32, salida: &mut Vec<Bloque>, columnas: &mut u32) {
    if bloques.len() <= 1 {
        salida.append(&mut bloques);
        return;
    }
    // Franjas horizontales separadas por espacio en blanco.
    let mut franjas = cortar(bloques, |r| (r.y, r.abajo()));
    if franjas.len() == 1 {
        let franja = franjas.remove(0);
        let mut partes = cortar(franja, |r| (r.x, r.derecha()));
        if partes.len() == 1 {
            // Bloques entrelazados: no hay corte limpio.
            let mut resto = partes.remove(0);
            resto.sort_by(|a, b| a.caja.y.total_cmp(&b.caja.y).then(a.caja.x.total_cmp(&b.caja.x)));
            salida.append(&mut resto);
            return;
        }
        contar_columnas(&partes, columnas);
        for parte in partes {
            dividir(parte, ancho_pagina, salida, columnas);
        }
        return;
    }
    // Las franjas seguidas que comparten el mismo hueco vertical son columnas:
    // se lee entera la primera antes de pasar a la segunda.
    let mut i = 0;
    while i < franjas.len() {
        let mut fin = i + 1;
        let mut j = i + 1;
        while j < franjas.len() {
            let cajas: Vec<Rect> = franjas[i..=j].iter().flatten().map(|b| b.caja).collect();
            let Some((hueco, medio)) = hueco_vertical(&cajas) else { break };
            let a_los_dos_lados = |f: &[Bloque]| {
                f.iter().any(|b| b.caja.x < medio) && f.iter().any(|b| b.caja.x > medio)
            };
            // Con un hueco estrecho son columnas de texto y pueden acabar a distinta
            // altura. Con uno ancho solo se unen franjas con contenido a los dos lados.
            let estrecho = hueco < 0.1 * ancho_pagina && lado_menor(&cajas, medio) > 0.15 * ancho_pagina;
            let etiqueta = lado_menor(&cajas, medio) < 0.1 * ancho_pagina;
            if estrecho || (!etiqueta && a_los_dos_lados(&franjas[i]) && a_los_dos_lados(&franjas[j])) {
                fin = j + 1;
            }
            j += 1;
        }
        let grupo: Vec<Bloque> = franjas[i..fin].iter_mut().flat_map(std::mem::take).collect();
        if fin - i == 1 {
            dividir(grupo, ancho_pagina, salida, columnas);
        } else {
            let partes = cortar(grupo, |r| (r.x, r.derecha()));
            contar_columnas(&partes, columnas);
            for parte in partes {
                dividir(parte, ancho_pagina, salida, columnas);
            }
        }
        i = fin;
    }
}

/// Solo cuentan como columnas las que tienen varias líneas de texto.
fn contar_columnas(partes: &[Vec<Bloque>], columnas: &mut u32) {
    let con_texto = partes.iter().filter(|p| p.iter().map(|b| b.lineas.len()).sum::<usize>() >= 5);
    *columnas = (*columnas).max(con_texto.count() as u32);
}

/// Separa los bloques por los huecos que hay en una dirección.
fn cortar(mut bloques: Vec<Bloque>, rango: fn(&Rect) -> (f32, f32)) -> Vec<Vec<Bloque>> {
    bloques.sort_by(|a, b| rango(&a.caja).0.total_cmp(&rango(&b.caja).0));
    let mut partes: Vec<Vec<Bloque>> = Vec::new();
    let mut hasta = f32::MIN;
    for b in bloques {
        let (inicio, fin) = rango(&b.caja);
        match partes.last_mut() {
            Some(p) if inicio < hasta - TOLERANCIA => p.push(b),
            _ => partes.push(vec![b]),
        }
        hasta = hasta.max(fin);
    }
    partes
}

/// Ancho del lado más estrecho. Una etiqueta al margen («Que», «1.º») no es una columna.
fn lado_menor(cajas: &[Rect], medio: f32) -> f32 {
    let ancho = |izquierda: bool| {
        Rect::envolver(cajas.iter().filter(|c| (c.centro().0 < medio) == izquierda)).map_or(0.0, |r| r.ancho)
    };
    ancho(true).min(ancho(false))
}

/// Primer hueco vertical que ningún bloque cruza: su ancho y su centro.
fn hueco_vertical(cajas: &[Rect]) -> Option<(f32, f32)> {
    let mut cajas = cajas.to_vec();
    cajas.sort_by(|a, b| a.x.total_cmp(&b.x));
    let mut hasta = cajas.first()?.derecha();
    for c in &cajas[1..] {
        if c.x >= hasta - TOLERANCIA {
            return Some((c.x - hasta, (c.x + hasta) / 2.0));
        }
        hasta = hasta.max(c.derecha());
    }
    None
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use ce_modelo::{Alineacion, Linea, TipoBloque};

    fn bloque(id: &str, tipo: TipoBloque, x0: f32, y0: f32, x1: f32, y1: f32) -> Bloque {
        let caja = Rect::desde_bordes(x0, y0, x1, y1);
        let lineas = vec![Linea { caja, palabras: vec![] }; ((y1 - y0) / 12.0) as usize];
        Bloque { id: id.into(), tipo, tipo_detectado: None, caja, confianza: 1.0, nivel: None,
            alineacion: Alineacion::Izquierda, lineas, tabla: None, archivo_imagen: None }
    }
    fn p(id: &str, x0: f32, y0: f32, x1: f32, y1: f32) -> Bloque {
        bloque(id, TipoBloque::Parrafo, x0, y0, x1, y1)
    }
    fn leer(b: Vec<Bloque>) -> (String, u32) {
        let (b, c) = ordenar(b, 600.0, 800.0);
        (b.iter().map(|b| b.id.as_str()).collect(), c)
    }

    #[test]
    fn dos_columnas_con_titulo_y_alturas_distintas() {
        let r = leer(vec![
            bloque("Z", TipoBloque::NumeroPagina, 290.0, 780.0, 310.0, 790.0),
            p("E", 310.0, 300.0, 550.0, 400.0), p("D", 310.0, 100.0, 550.0, 290.0),
            p("C", 50.0, 420.0, 290.0, 700.0), p("B", 50.0, 100.0, 290.0, 410.0),
            p("A", 50.0, 40.0, 550.0, 80.0),
            bloque("H", TipoBloque::Encabezado, 50.0, 10.0, 200.0, 20.0),
        ]);
        assert_eq!(r, ("HABCDEZ".into(), 2));
    }

    #[test]
    fn datos_enfrentados_no_son_columnas() {
        // Factura: título, dos direcciones enfrentadas, fecha y tabla.
        let r = leer(vec![
            p("A", 50.0, 40.0, 250.0, 70.0), p("B", 50.0, 100.0, 170.0, 150.0),
            p("C", 380.0, 100.0, 550.0, 150.0), p("D", 50.0, 170.0, 280.0, 190.0),
            p("E", 50.0, 210.0, 550.0, 400.0),
        ]);
        assert_eq!(r, ("ABCDE".into(), 1));
    }

    #[test]
    fn etiquetas_al_margen() {
        let r = leer(vec![
            p("A", 50.0, 40.0, 75.0, 52.0), p("B", 90.0, 40.0, 550.0, 100.0),
            p("C", 50.0, 120.0, 75.0, 132.0), p("D", 90.0, 120.0, 550.0, 180.0),
        ]);
        assert_eq!(r.0, "ABCD");
    }

    #[test]
    fn bloque_ancho_entre_columnas() {
        let r = leer(vec![
            p("A", 50.0, 40.0, 290.0, 200.0), p("B", 310.0, 40.0, 550.0, 200.0),
            p("C", 50.0, 220.0, 550.0, 300.0),
            p("D", 50.0, 320.0, 290.0, 500.0), p("E", 310.0, 320.0, 550.0, 500.0),
        ]);
        assert_eq!(r.0, "ABCDE");
    }
}
