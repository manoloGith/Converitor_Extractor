//! Dibujar, mover y quitar líneas de una tabla, y combinar sus celdas.
//!
//! La línea `n` de un eje es la que hay antes de la fila o columna `n`.

use crate::tablas::{Eje, juntar, partir, recolocar, suma};
use ce_modelo::{Celda, Linea, Rect, Tabla};

/// Medida mínima de una fila o una columna, en puntos.
const MINIMO: f32 = 4.0;
/// Distancia a la que una línea nueva se considera la misma que otra.
const MISMA: f32 = 3.0;

/// Fila y columna de una celda.
pub(crate) type Sitio = (u32, u32);

fn sitio(eje: Eje, posicion: u32, otra: u32) -> Sitio {
    if eje == Eje::Filas { (posicion, otra) } else { (otra, posicion) }
}

/// La línea pasa por encima de la palabra, y no solo roza su borde.
fn corta(eje: Eje, r: &Rect, en: f32) -> bool {
    let (a, b) = eje.bordes(r);
    en > a + 0.2 * r.alto && en < b - 0.2 * r.alto
}

/// Las filas se cortan por renglones enteros y las columnas, por palabras.
fn cortada(eje: Eje, lineas: &[Linea], en: f32) -> bool {
    lineas.iter().any(|l| if eje == Eje::Filas { corta(eje, &l.caja, en) } else { l.palabras.iter().any(|p| corta(eje, &p.caja, en)) })
}

/// Posiciones de todas las líneas de un eje, incluidos los dos bordes de la tabla.
pub(crate) fn lineas(t: &mut Tabla, origen: f32, eje: Eje) -> Vec<f32> {
    let medidas = eje.medidas(t).clone();
    (0..=medidas.len() as u32).map(|n| origen + suma(&medidas, 0, n)).collect()
}

pub(crate) fn trazar(t: &mut Tabla, origen: (f32, f32), eje: Eje, en: f32, (desde, hasta): (f32, f32)) -> Result<Vec<Sitio>, &'static str> {
    let (mio, otro) = if eje == Eje::Filas { (origen.1, origen.0) } else { (origen.0, origen.1) };
    let todas = lineas(t, mio, eje);
    let cruzadas = lineas(t, otro, eje.otro());
    let ultima = todas.len() - 1;
    if en <= todas[0] + MISMA || en >= todas[ultima] - MISMA {
        return Err("la línea tiene que ir por dentro de la tabla");
    }
    let (desde, hasta) = (desde.min(hasta), desde.max(hasta));
    // Se divide la celda si el trazo recorre más de la mitad de ella.
    let recorrida = |c: &Celda| {
        let (a, b) = eje.otro().rango(c);
        let (a, b) = (cruzadas[a as usize], cruzadas[b as usize]);
        hasta.min(b) - desde.max(a) > 0.5 * (b - a)
    };
    let cerca = (1..ultima).find(|&k| (todas[k] - en).abs() <= MISMA);
    // Encima de una línea que ya existe, solo se separan las celdas que la cruzan unidas.
    let n = cerca.unwrap_or_else(|| todas.iter().rposition(|&p| p < en).map_or(1, |k| k + 1)) as u32;
    let en = cerca.map_or(en, |k| todas[k]);
    let cruza = |c: &Celda| {
        let (a, b) = eje.rango(c);
        recorrida(c) && if cerca.is_some() { a < n && n < b } else { a < n && n <= b }
    };
    if !t.celdas.iter().any(cruza) {
        return Err(if cerca.is_some() { "ahí ya hay una línea" } else { "el trazo es demasiado corto para dividir una celda" });
    }
    let partidas: Vec<bool> = t.celdas.iter().map(cruza).collect();
    if cerca.is_none() {
        // Una franja nueva: de momento todas las celdas que toca la abarcan entera.
        let medidas = eje.medidas(t);
        let antes = en - todas[n as usize - 1];
        medidas.insert(n as usize, medidas[n as usize - 1] - antes);
        medidas[n as usize - 1] = antes;
        *eje.total(t) += 1;
        for c in &mut t.celdas {
            let (a, b) = eje.rango(c);
            if a >= n {
                *eje.posicion(c) += 1;
            } else if b >= n {
                *eje.unidas(c) += 1;
            }
        }
    }
    let mut leer = Vec::new();
    let mut nuevas = Vec::new();
    for (c, _) in t.celdas.iter_mut().zip(partidas).filter(|(_, p)| *p) {
        let (a, b) = eje.rango(c);
        if cortada(eje, &c.lineas, en) {
            let otra = eje.otro().rango(c).0;
            leer.extend([sitio(eje, a, otra), sitio(eje, n, otra)]);
        }
        let (antes, despues) = partir(std::mem::take(&mut c.lineas), eje, en);
        let mut segunda = Celda { lineas: despues, ..c.clone() };
        (*eje.posicion(&mut segunda), *eje.unidas(&mut segunda)) = (n, b - n);
        *eje.unidas(c) = n - a;
        c.lineas = antes;
        nuevas.push(segunda);
    }
    t.celdas.extend(nuevas);
    Ok(leer)
}

pub(crate) fn quitar(t: &mut Tabla, eje: Eje, n: u32) -> Result<(), &'static str> {
    if n == 0 || n >= *eje.total(t) {
        return Err("el borde de la tabla no se puede quitar");
    }
    for k in 0..*eje.otro().total(t) {
        combinar(t, sitio(eje, n - 1, k), sitio(eje, n, k))?;
    }
    // Ya no empieza ni termina ninguna celda en esa línea.
    for c in &mut t.celdas {
        if eje.rango(c).0 >= n {
            *eje.posicion(c) -= 1;
        } else if eje.rango(c).1 > n {
            *eje.unidas(c) -= 1;
        }
    }
    let medidas = eje.medidas(t);
    medidas[n as usize - 1] += medidas[n as usize];
    medidas.remove(n as usize);
    *eje.total(t) -= 1;
    Ok(())
}

pub(crate) fn mover(t: &mut Tabla, origen: (f32, f32), eje: Eje, n: u32, en: f32) -> Result<Vec<Sitio>, &'static str> {
    if n == 0 || n >= *eje.total(t) {
        return Err("para cambiar el tamaño de la tabla, estira su recuadro");
    }
    let todas = lineas(t, if eje == Eje::Filas { origen.1 } else { origen.0 }, eje);
    let k = n as usize;
    let (minimo, maximo) = (todas[k - 1] + MINIMO, todas[k + 1] - MINIMO);
    if minimo > maximo {
        return Err("no queda sitio para mover la línea");
    }
    let en = en.clamp(minimo, maximo);
    let medidas = eje.medidas(t);
    (medidas[k - 1], medidas[k]) = (en - todas[k - 1], todas[k + 1] - en);
    recolocar(t, origen);
    // Lo que ha quedado al otro lado pasa a la celda de enfrente.
    let mut leer = Vec::new();
    let mut mudanza: Vec<(bool, Linea)> = Vec::new();
    for c in &mut t.celdas {
        let (a, b) = eje.rango(c);
        if a != n && b != n {
            continue;
        }
        if cortada(eje, &c.lineas, en) {
            leer.push((c.fila, c.columna));
        }
        let (antes, despues) = partir(std::mem::take(&mut c.lineas), eje, en);
        let (suyas, ajenas) = if b == n { (antes, despues) } else { (despues, antes) };
        c.lineas = suyas;
        mudanza.extend(ajenas.into_iter().map(|l| (b == n, l)));
    }
    for (al_otro_lado, l) in mudanza {
        let centro = eje.otro().centro(&l.caja);
        let destino = t.celdas.iter_mut().find(|c| {
            let (a, b) = eje.rango(c);
            let (y0, y1) = eje.otro().bordes(&c.caja);
            (if al_otro_lado { a == n } else { b == n }) && centro >= y0 && centro <= y1
        });
        // Un renglón que se sale por arriba o por abajo se queda en la celda más próxima.
        let destino = match destino {
            Some(d) => d,
            None => {
                let lejos = |c: &Celda| {
                    let (y0, y1) = eje.otro().bordes(&c.caja);
                    (y0 - centro).max(centro - y1)
                };
                let lado = t.celdas.iter_mut().filter(|c| if al_otro_lado { eje.rango(c).0 == n } else { eje.rango(c).1 == n });
                lado.min_by(|a, b| lejos(a).total_cmp(&lejos(b))).ok_or("esa línea no separa nada")?
            }
        };
        if cortada(eje, std::slice::from_ref(&l), en) {
            leer.push((destino.fila, destino.columna));
        }
        juntar(destino, Celda { lineas: vec![l], ..destino.clone() }, Eje::Columnas);
    }
    Ok(leer)
}

/// Filas y columnas del rectángulo entre dos esquinas, sin partir ninguna celda unida.
fn rango(t: &Tabla, a: Sitio, b: Sitio) -> (u32, u32, u32, u32) {
    let (mut f0, mut f1) = (a.0.min(b.0), a.0.max(b.0) + 1);
    let (mut c0, mut c1) = (a.1.min(b.1), a.1.max(b.1) + 1);
    loop {
        let antes = (f0, f1, c0, c1);
        for c in &t.celdas {
            let (fa, fb) = Eje::Filas.rango(c);
            let (ca, cb) = Eje::Columnas.rango(c);
            if fa < f1 && fb > f0 && ca < c1 && cb > c0 {
                (f0, f1, c0, c1) = (f0.min(fa), f1.max(fb), c0.min(ca), c1.max(cb));
            }
        }
        if antes == (f0, f1, c0, c1) {
            return antes;
        }
    }
}

/// Celdas, por su orden, del rectángulo entre dos esquinas. Son las que uniría
/// [`Combinar`](crate::CambioTabla::Combinar).
pub fn celdas_entre(t: &Tabla, a: Sitio, b: Sitio) -> Vec<usize> {
    let (f0, f1, c0, c1) = rango(t, a, b);
    let dentro = |c: &Celda| (f0..f1).contains(&c.fila) && (c0..c1).contains(&c.columna);
    (0..t.celdas.len()).filter(|&i| dentro(&t.celdas[i])).collect()
}

/// Une las celdas entre dos esquinas. Si alguna celda unida se sale, se une entera.
pub(crate) fn combinar(t: &mut Tabla, a: Sitio, b: Sitio) -> Result<(), &'static str> {
    if a.0.max(b.0) >= t.filas || a.1.max(b.1) >= t.columnas {
        return Err("esa celda no existe");
    }
    let (f0, f1, c0, c1) = rango(t, a, b);
    let dentro = |c: &Celda| (f0..f1).contains(&c.fila) && (c0..c1).contains(&c.columna);
    let (mut unidas, mut resto): (Vec<Celda>, Vec<Celda>) = std::mem::take(&mut t.celdas).into_iter().partition(dentro);
    unidas.sort_by_key(|c| (c.fila, c.columna));
    let mut unidas = unidas.into_iter();
    if let Some(mut c) = unidas.next() {
        unidas.for_each(|otra| juntar(&mut c, otra, Eje::Columnas));
        (c.filas_unidas, c.columnas_unidas) = (f1 - f0, c1 - c0);
        resto.push(c);
    }
    t.celdas = resto;
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::muestras::tabla;
    use crate::tablas::pruebas::{textos, valida};
    use crate::{CambioTabla, cambiar_tabla};
    use CambioTabla::*;
    use Eje::{Columnas, Filas};

    fn aplicar(t: &mut Tabla, c: CambioTabla) -> Result<Vec<usize>, &'static str> {
        let r = cambiar_tabla(t, (0.0, 0.0), c);
        valida(t);
        r
    }

    /// Dos filas de 20 y dos columnas de 50, con dos palabras de 6 puntos en cada celda.
    fn muestra() -> Tabla {
        tabla(&[&["a b", "c d"], &["e f", "g h"]])
    }

    #[test]
    fn trazar_de_lado_a_lado_y_quitar() {
        let mut t = muestra();
        assert_eq!(aplicar(&mut t, Trazar { eje: Columnas, en: 8.0, desde: 0.0, hasta: 40.0 }).unwrap(), [] as [usize; 0]);
        assert_eq!((t.columnas, t.anchos.as_slice()), (3, &[8.0, 42.0, 50.0][..]));
        assert_eq!(textos(&t), ["0,0:a", "0,1:b", "0,2:c d", "1,0:e", "1,1:f", "1,2:g h"]);
        aplicar(&mut t, QuitarLinea { eje: Columnas, linea: 1 }).unwrap();
        assert_eq!(t, muestra());
    }

    #[test]
    fn un_trazo_corto_solo_divide_lo_que_recorre() {
        let mut t = muestra();
        aplicar(&mut t, Trazar { eje: Columnas, en: 8.0, desde: 1.0, hasta: 18.0 }).unwrap();
        assert_eq!(textos(&t), ["0,0:a", "0,1:b", "0,2:c d", "1,0:e f", "1,2:g h"]);
        // Al alargarlo por encima de la misma línea se divide el resto.
        aplicar(&mut t, Trazar { eje: Columnas, en: 9.0, desde: 21.0, hasta: 40.0 }).unwrap();
        assert_eq!(textos(&t)[3..], ["1,0:e", "1,1:f", "1,2:g h"]);
        assert!(aplicar(&mut t, Trazar { eje: Columnas, en: 9.0, desde: 0.0, hasta: 40.0 }).is_err());
        assert!(aplicar(&mut t, Trazar { eje: Columnas, en: 30.0, desde: 0.0, hasta: 4.0 }).is_err());
        assert!(aplicar(&mut t, Trazar { eje: Filas, en: 0.5, desde: 0.0, hasta: 100.0 }).is_err());
    }

    #[test]
    fn avisa_de_las_palabras_que_corta() {
        let mut t = tabla(&[&["1ABDON", "x"], &["2", "y"]]);
        let leer = aplicar(&mut t, Trazar { eje: Columnas, en: 7.0, desde: 0.0, hasta: 40.0 }).unwrap();
        assert_eq!(leer, [0, 1]);
    }

    #[test]
    fn mover_cambia_el_texto_de_celda() {
        let mut t = muestra();
        assert_eq!(aplicar(&mut t, MoverLinea { eje: Columnas, linea: 1, en: 8.0 }).unwrap(), [] as [usize; 0]);
        assert_eq!(textos(&t), ["0,0:a", "0,1:b c d", "1,0:e", "1,1:f g h"]);
        aplicar(&mut t, MoverLinea { eje: Columnas, linea: 1, en: 50.0 }).unwrap();
        assert_eq!(t, muestra());
        // No puede pasar por encima de la siguiente.
        aplicar(&mut t, MoverLinea { eje: Filas, linea: 1, en: 500.0 }).unwrap();
        assert_eq!(t.altos, [36.0, 4.0]);
        assert!(aplicar(&mut t, MoverLinea { eje: Filas, linea: 0, en: 5.0 }).is_err());
    }

    #[test]
    fn combinar_un_rectangulo() {
        let mut t = tabla(&[&["a", "b", "c"], &["d", "e", "f"], &["g", "h", "i"]]);
        aplicar(&mut t, Combinar { desde: (1, 1), hasta: (0, 0) }).unwrap();
        assert_eq!(textos(&t)[..2], ["0,0:a b d e", "0,2:c"]);
        assert_eq!(t.celdas[0].lineas.len(), 2);
        // Toca una celda unida: entra entera.
        aplicar(&mut t, Combinar { desde: (1, 1), hasta: (1, 2) }).unwrap();
        assert_eq!(textos(&t), ["0,0:a b c d e f", "2,0:g", "2,1:h", "2,2:i"]);
        assert!(aplicar(&mut t, Combinar { desde: (0, 0), hasta: (3, 0) }).is_err());
        // Quitar una línea que termina en una celda unida no rompe la tabla.
        aplicar(&mut t, QuitarLinea { eje: Columnas, linea: 2 }).unwrap();
        assert_eq!(textos(&t), ["0,0:a b c d e f", "2,0:g", "2,1:h i"]);
        aplicar(&mut t, QuitarLinea { eje: Filas, linea: 1 }).unwrap();
        assert_eq!((t.filas, t.columnas), (2, 2));
    }
}
