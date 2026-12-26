//! Tablas con las líneas que ha puesto una persona, o que se han aprendido de ella.

use crate::tablas::repartir;
use ce_modelo::{Alineacion, Celda, Palabra, Rect, Tabla};

/// Celdas que ocupan varias filas o columnas: fila, columna, filas y columnas.
pub type Union = (u32, u32, u32, u32);

/// Tabla sin texto con las líneas en las posiciones dadas, bordes incluidos.
pub fn rejilla_vacia(xs: &[f32], ys: &[f32], uniones: &[Union], con_bordes: bool) -> Tabla {
    let (filas, columnas) = (ys.len().saturating_sub(1) as u32, xs.len().saturating_sub(1) as u32);
    let caben = |u: &&Union| u.2 > 0 && u.3 > 0 && u.0 + u.2 <= filas && u.1 + u.3 <= columnas;
    let mut puestas: Vec<Union> = Vec::new();
    for u in uniones.iter().filter(caben) {
        let pisa = |v: &Union| u.0 < v.0 + v.2 && v.0 < u.0 + u.2 && u.1 < v.1 + v.3 && v.1 < u.1 + u.3;
        if !puestas.iter().any(pisa) {
            puestas.push(*u);
        }
    }
    let sueltas = (0..filas).flat_map(|f| (0..columnas).map(move |c| (f, c, 1, 1)));
    let tapada = |s: &Union| puestas.iter().any(|u| (u.0..u.0 + u.2).contains(&s.0) && (u.1..u.1 + u.3).contains(&s.1));
    let mut todas: Vec<Union> = sueltas.filter(|s| !tapada(s)).collect();
    todas.extend(&puestas);
    todas.sort();
    let celdas = todas
        .into_iter()
        .map(|(fila, columna, filas_unidas, columnas_unidas)| Celda {
            fila,
            columna,
            filas_unidas,
            columnas_unidas,
            caja: Rect::desde_bordes(
                xs[columna as usize],
                ys[fila as usize],
                xs[(columna + columnas_unidas) as usize],
                ys[(fila + filas_unidas) as usize],
            ),
            alineacion: Alineacion::Izquierda,
            lineas: Vec::new(),
        })
        .collect();
    let medidas = |v: &[f32]| v.windows(2).map(|w| w[1] - w[0]).collect();
    Tabla { filas, columnas, con_bordes, anchos: medidas(xs), altos: medidas(ys), celdas }
}

/// Aplica unas líneas aprendidas en un documento a la tabla del mismo sitio en otro igual.
///
/// Las columnas son las aprendidas. Las filas pueden ser otras, porque una factura
/// tiene más renglones que otra: solo se toman las aprendidas si la tabla mide lo mismo.
pub fn con_rejilla(hallada: &Tabla, caja: Rect, xs: &[f32], ys: &[f32], uniones: &[Union], palabras: Vec<Palabra>) -> (Rect, Tabla) {
    let mut suyas = vec![caja.y];
    suyas.extend(hallada.altos.iter().scan(caja.y, |y, a| {
        *y += a;
        Some(*y)
    }));
    let alto = |v: &[f32]| v[v.len() - 1] - v[0];
    let mismas = suyas.len() == ys.len();
    let igual_de_alta = (alto(&suyas) - alto(ys)).abs() < 8.0;
    let (filas, uniones): (&[f32], Vec<Union>) = if mismas {
        (&suyas, uniones.to_vec())
    } else if igual_de_alta {
        (ys, uniones.to_vec())
    } else {
        // Con otro número de filas, solo se sabe que la cabecera es igual.
        (&suyas, uniones.iter().filter(|u| u.0 == 0 && u.2 == 1).copied().collect())
    };
    let mut tabla = rejilla_vacia(xs, filas, &uniones, hallada.con_bordes);
    repartir(&mut tabla, palabras);
    (Rect::desde_bordes(xs[0], filas[0], xs[xs.len() - 1], filas[filas.len() - 1]), tabla)
}

/// Celdas, por su orden, por las que pasa alguna palabra leída de corrido por encima de una línea.
///
/// Leyendo cada una por separado, el OCR no puede juntar lo que hay a los dos lados.
pub fn palabras_partidas(tabla: &Tabla, palabras: &[Palabra]) -> Vec<usize> {
    let cruza = |c: &Celda, p: &Palabra| {
        let y = p.caja.centro().1;
        let comun = c.caja.solape_x(&p.caja);
        y > c.caja.y && y < c.caja.abajo() && comun > 0.25 * p.caja.alto && comun < p.caja.ancho - 0.25 * p.caja.alto
    };
    // El texto digital ya viene separado.
    let leidas: Vec<&Palabra> = palabras.iter().filter(|p| p.estilo.is_none()).collect();
    (0..tabla.celdas.len()).filter(|&i| leidas.iter().any(|p| cruza(&tabla.celdas[i], p))).collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn palabra(texto: &str, x: f32, y: f32) -> Palabra {
        let caja = Rect { x, y, ancho: 5.0 * texto.chars().count() as f32, alto: 10.0 };
        Palabra { texto: texto.into(), caja, confianza: 0.9, estilo: None, texto_ocr: None, lecturas: vec![] }
    }

    #[test]
    fn columnas_aprendidas_con_mas_filas() {
        let xs = [0.0, 50.0, 100.0, 200.0];
        let uniones = [(0, 0, 1, 2), (1, 0, 2, 1)];
        // La tabla hallada tiene cuatro filas y solo dos columnas; la aprendida tenía tres.
        let hallada = rejilla_vacia(&[0.0, 100.0, 200.0], &[0.0, 20.0, 40.0, 60.0, 80.0], &[], true);
        let palabras: Vec<Palabra> = (0..4).flat_map(|f| [5.0, 55.0, 105.0].map(|x| palabra("dato", x, 20.0 * f as f32 + 5.0))).collect();
        let caja = Rect::desde_bordes(0.0, 0.0, 200.0, 80.0);
        let (c, t) = con_rejilla(&hallada, caja, &xs, &[0.0, 20.0, 40.0, 60.0], &uniones, palabras);
        assert_eq!((c, t.filas, t.columnas, t.celdas.len()), (caja, 4, 3, 11));
        assert_eq!(t.celda(0, 1).unwrap().texto(), "dato dato");
        assert_eq!(t.celda(2, 1).unwrap().texto(), "dato");
        // Las uniones que se salen o se pisan no cuentan.
        assert_eq!(rejilla_vacia(&xs, &[0.0, 1.0, 2.0], &[(0, 0, 2, 2), (1, 1, 1, 2), (0, 2, 3, 1)], false).celdas.len(), 3);
    }

    #[test]
    fn encuentra_lo_leido_por_encima_de_una_linea() {
        let t = rejilla_vacia(&[0.0, 14.0, 100.0], &[0.0, 20.0, 40.0], &[], true);
        assert_eq!(palabras_partidas(&t, &[palabra("1ABDON", 4.0, 5.0), palabra("23", 1.0, 25.0)]), [0, 1]);
    }
}
