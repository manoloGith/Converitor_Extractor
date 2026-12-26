//! Cambios en la cuadrícula de una tabla.

use crate::rejilla;
use ce_modelo::{Celda, Linea, Palabra, Rect, Tabla};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CambioTabla {
    /// Parte una fila en dos por su hueco más claro.
    DividirFila(u32),
    DividirColumna(u32),
    /// Junta una fila con la siguiente.
    UnirFilas(u32),
    UnirColumnas(u32),
    BorrarFila(u32),
    BorrarColumna(u32),
    /// Une la celda de una fila y una columna con la de su derecha.
    UnirDerecha(u32, u32),
    UnirAbajo(u32, u32),
    SepararCelda(u32, u32),
    /// Dibuja una línea en un punto de la página. Solo divide las celdas que cruza
    /// entre `desde` y `hasta`: en una tabla de tres columnas puede ir por una sola.
    Trazar { eje: Eje, en: f32, desde: f32, hasta: f32 },
    /// Quita la línea que hay antes de una fila o columna y une lo que separaba.
    QuitarLinea { eje: Eje, linea: u32 },
    /// Lleva una línea a otro sitio de la página. El texto cambia de celda si hace falta.
    MoverLinea { eje: Eje, linea: u32, en: f32 },
    /// Une todas las celdas entre dos esquinas, dadas por su fila y su columna.
    Combinar { desde: (u32, u32), hasta: (u32, u32) },
}

/// Las filas y las columnas se tratan igual: solo cambia el eje.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Eje {
    Filas,
    Columnas,
}
use Eje::{Columnas, Filas};

impl Eje {
    pub(crate) fn otro(self) -> Self {
        if self == Filas { Columnas } else { Filas }
    }
    pub(crate) fn posicion(self, c: &mut Celda) -> &mut u32 {
        if self == Filas { &mut c.fila } else { &mut c.columna }
    }
    pub(crate) fn unidas(self, c: &mut Celda) -> &mut u32 {
        if self == Filas { &mut c.filas_unidas } else { &mut c.columnas_unidas }
    }
    /// Primera posición que ocupa la celda y la siguiente a la última.
    pub(crate) fn rango(self, c: &Celda) -> (u32, u32) {
        if self == Filas { (c.fila, c.fila + c.filas_unidas) } else { (c.columna, c.columna + c.columnas_unidas) }
    }
    pub(crate) fn medidas(self, t: &mut Tabla) -> &mut Vec<f32> {
        if self == Filas { &mut t.altos } else { &mut t.anchos }
    }
    pub(crate) fn total(self, t: &mut Tabla) -> &mut u32 {
        if self == Filas { &mut t.filas } else { &mut t.columnas }
    }
    pub(crate) fn bordes(self, r: &Rect) -> (f32, f32) {
        if self == Filas { (r.y, r.abajo()) } else { (r.x, r.derecha()) }
    }
    pub(crate) fn centro(self, r: &Rect) -> f32 {
        if self == Filas { r.centro().1 } else { r.centro().0 }
    }
}

/// Aplica el cambio, o explica por qué no se puede.
///
/// Devuelve las celdas, por su orden en `celdas`, en las que una línea nueva ha caído
/// encima de una palabra: conviene volver a leerlas en la imagen.
pub fn cambiar_tabla(t: &mut Tabla, origen: (f32, f32), cambio: CambioTabla) -> Result<Vec<usize>, &'static str> {
    let mut cortadas = Vec::new();
    match cambio {
        CambioTabla::DividirFila(n) => dividir(t, origen.1, Filas, n)?,
        CambioTabla::DividirColumna(n) => dividir(t, origen.0, Columnas, n)?,
        CambioTabla::UnirFilas(n) => unir(t, Filas, n)?,
        CambioTabla::UnirColumnas(n) => unir(t, Columnas, n)?,
        CambioTabla::BorrarFila(n) => borrar(t, Filas, n)?,
        CambioTabla::BorrarColumna(n) => borrar(t, Columnas, n)?,
        CambioTabla::UnirDerecha(f, c) => unir_celdas(t, Columnas, f, c)?,
        CambioTabla::UnirAbajo(f, c) => unir_celdas(t, Filas, f, c)?,
        CambioTabla::SepararCelda(f, c) => separar(t, origen, f, c)?,
        CambioTabla::Trazar { eje, en, desde, hasta } => cortadas = rejilla::trazar(t, origen, eje, en, (desde, hasta))?,
        CambioTabla::QuitarLinea { eje, linea } => rejilla::quitar(t, eje, linea)?,
        CambioTabla::MoverLinea { eje, linea, en } => cortadas = rejilla::mover(t, origen, eje, linea, en)?,
        CambioTabla::Combinar { desde, hasta } => rejilla::combinar(t, desde, hasta)?,
    }
    recolocar(t, origen);
    Ok(t.celdas.iter().enumerate().filter(|(_, c)| cortadas.contains(&(c.fila, c.columna))).map(|(i, _)| i).collect())
}

/// Ordena las celdas y ajusta sus cajas a las medidas de filas y columnas.
pub(crate) fn recolocar(t: &mut Tabla, origen: (f32, f32)) {
    let (anchos, altos) = (t.anchos.clone(), t.altos.clone());
    for c in &mut t.celdas {
        c.caja = Rect {
            x: origen.0 + suma(&anchos, 0, c.columna),
            y: origen.1 + suma(&altos, 0, c.fila),
            ancho: suma(&anchos, c.columna, c.columna + c.columnas_unidas),
            alto: suma(&altos, c.fila, c.fila + c.filas_unidas),
        };
    }
    t.celdas.sort_by_key(|c| (c.fila, c.columna));
}

pub(crate) fn suma(medidas: &[f32], desde: u32, hasta: u32) -> f32 {
    medidas.iter().take(hasta as usize).skip(desde as usize).sum()
}

fn dividir(t: &mut Tabla, origen: f32, eje: Eje, n: u32) -> Result<(), &'static str> {
    let medida = *eje.medidas(t).get(n as usize).ok_or("esa fila o columna no existe")?;
    let inicio = origen + suma(eje.medidas(t), 0, n);
    let propias = |c: &Celda| eje.rango(c) == (n, n + 1);
    let cajas: Vec<(f32, f32)> = t
        .celdas
        .iter()
        .filter(|c| propias(c))
        .flat_map(|c| &c.lineas)
        .flat_map(|l| if eje == Filas { vec![l.caja] } else { l.palabras.iter().map(|p| p.caja).collect() })
        .map(|r| eje.bordes(&r))
        .collect();
    let corte = mejor_corte(cajas, inicio, inicio + medida);
    let mut nuevas = Vec::new();
    for c in &mut t.celdas {
        let (a, b) = eje.rango(c);
        if a > n {
            *eje.posicion(c) += 1;
        } else if b > n + 1 || a < n && b > n {
            *eje.unidas(c) += 1;
        } else if a == n {
            let (antes, despues) = partir(std::mem::take(&mut c.lineas), eje, corte);
            let mut otra = Celda { lineas: despues, ..c.clone() };
            *eje.posicion(&mut otra) += 1;
            c.lineas = antes;
            nuevas.push(otra);
        }
    }
    t.celdas.extend(nuevas);
    let medidas = eje.medidas(t);
    medidas[n as usize] = corte - inicio;
    medidas.insert(n as usize + 1, inicio + medida - corte);
    *eje.total(t) += 1;
    Ok(())
}

/// Centro del hueco más ancho entre los intervalos; sin huecos, la mitad.
fn mejor_corte(mut cajas: Vec<(f32, f32)>, desde: f32, hasta: f32) -> f32 {
    cajas.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut mejor = (0.0, (desde + hasta) / 2.0);
    let Some(&(_, mut fin)) = cajas.first() else { return mejor.1 };
    for (a, b) in cajas {
        if a - fin > mejor.0 {
            mejor = (a - fin, (a + fin) / 2.0);
        }
        fin = fin.max(b);
    }
    mejor.1.clamp(desde, hasta)
}

pub(crate) fn partir(lineas: Vec<Linea>, eje: Eje, corte: f32) -> (Vec<Linea>, Vec<Linea>) {
    let antes = |r: &Rect| if eje == Filas { r.centro().1 < corte } else { r.centro().0 < corte };
    if eje == Filas {
        return lineas.into_iter().partition(|l| antes(&l.caja));
    }
    let (mut a, mut b) = (Vec::new(), Vec::new());
    for l in lineas {
        let (pa, pb): (Vec<Palabra>, Vec<Palabra>) = l.palabras.into_iter().partition(|p| antes(&p.caja));
        a.extend(linea_de(pa));
        b.extend(linea_de(pb));
    }
    (a, b)
}

fn linea_de(palabras: Vec<Palabra>) -> Option<Linea> {
    Some(Linea { caja: Rect::envolver(palabras.iter().map(|p| &p.caja))?, palabras })
}

/// Une dos celdas vecinas. Si están en la misma fila, sus renglones a la misma altura también se unen.
pub(crate) fn juntar(a: &mut Celda, b: Celda, eje: Eje) {
    for l in b.lineas {
        let igual = a.lineas.iter_mut().find(|m| m.caja.solape_y(&l.caja) > 0.5 * l.caja.alto.min(m.caja.alto));
        match igual {
            Some(m) if eje == Columnas => {
                m.caja = m.caja.union(&l.caja);
                m.palabras.extend(l.palabras);
                m.palabras.sort_by(|x, y| x.caja.x.total_cmp(&y.caja.x));
            }
            _ => a.lineas.push(l),
        }
    }
    a.lineas.sort_by(|x, y| x.caja.centro().1.total_cmp(&y.caja.centro().1));
}

fn unir(t: &mut Tabla, eje: Eje, n: u32) -> Result<(), &'static str> {
    if n + 1 >= *eje.total(t) {
        return Err("no hay otra a continuación");
    }
    let toca = |c: &Celda, k: u32| (eje.rango(c).0..eje.rango(c).1).contains(&k);
    let entre = |c: &&Celda| toca(c, n) != toca(c, n + 1);
    if t.celdas.iter().filter(entre).any(|c| {
        let (a, b) = eje.rango(c);
        let cruzada = |d: &&Celda| entre(d) && eje.otro().rango(d) == eje.otro().rango(c);
        b - a > 1 || t.celdas.iter().filter(cruzada).count() != 2
    }) {
        return Err("separa antes las celdas unidas");
    }
    let (segundas, mut resto): (Vec<Celda>, Vec<Celda>) =
        std::mem::take(&mut t.celdas).into_iter().partition(|c| eje.rango(c) == (n + 1, n + 2));
    for b in segundas {
        let a = resto.iter_mut().find(|a| eje.rango(a) == (n, n + 1) && eje.otro().rango(a) == eje.otro().rango(&b));
        if let Some(a) = a {
            juntar(a, b, eje);
        }
    }
    for c in &mut resto {
        let (a, b) = eje.rango(c);
        if a <= n && b > n + 1 {
            *eje.unidas(c) -= 1;
        } else if a > n {
            *eje.posicion(c) -= 1;
        }
    }
    t.celdas = resto;
    let medidas = eje.medidas(t);
    medidas[n as usize] += medidas[n as usize + 1];
    medidas.remove(n as usize + 1);
    *eje.total(t) -= 1;
    Ok(())
}

fn borrar(t: &mut Tabla, eje: Eje, n: u32) -> Result<(), &'static str> {
    if *eje.total(t) < 2 || n >= *eje.total(t) {
        return Err("la tabla necesita al menos una fila y una columna");
    }
    t.celdas.retain(|c| eje.rango(c) != (n, n + 1));
    for c in &mut t.celdas {
        let (a, b) = eje.rango(c);
        if a > n {
            *eje.posicion(c) -= 1;
        } else if b > n {
            *eje.unidas(c) -= 1;
        }
    }
    eje.medidas(t).remove(n as usize);
    *eje.total(t) -= 1;
    Ok(())
}

fn indice(t: &Tabla, fila: u32, columna: u32) -> Option<usize> {
    let dentro = |(a, b): (u32, u32), n| (a..b).contains(&n);
    t.celdas.iter().position(|c| dentro(Filas.rango(c), fila) && dentro(Columnas.rango(c), columna))
}

fn unir_celdas(t: &mut Tabla, eje: Eje, fila: u32, columna: u32) -> Result<(), &'static str> {
    let i = indice(t, fila, columna).ok_or("esa celda no existe")?;
    let c = &t.celdas[i];
    let vecina = if eje == Columnas { indice(t, c.fila, eje.rango(c).1) } else { indice(t, eje.rango(c).1, c.columna) };
    let j = vecina.ok_or("no hay otra celda a continuación")?;
    if eje.otro().rango(&t.celdas[j]) != eje.otro().rango(c) {
        return Err("las dos celdas tienen que medir lo mismo");
    }
    let mut otra = t.celdas[j].clone();
    let a = &mut t.celdas[i];
    *eje.unidas(a) += *eje.unidas(&mut otra);
    juntar(a, otra, eje);
    t.celdas.remove(j);
    Ok(())
}

fn separar(t: &mut Tabla, origen: (f32, f32), fila: u32, columna: u32) -> Result<(), &'static str> {
    let i = indice(t, fila, columna).ok_or("esa celda no existe")?;
    if (t.celdas[i].filas_unidas, t.celdas[i].columnas_unidas) == (1, 1) {
        return Err("esa celda no está unida a otra. Para partirla, dibuja una línea dentro");
    }
    let unida = t.celdas.remove(i);
    let primera = t.celdas.len();
    for f in unida.fila..unida.fila + unida.filas_unidas {
        for c in unida.columna..unida.columna + unida.columnas_unidas {
            t.celdas.push(Celda { fila: f, columna: c, filas_unidas: 1, columnas_unidas: 1, lineas: Vec::new(), ..unida.clone() });
        }
    }
    for l in unida.lineas {
        let mut trozos: Vec<Vec<Palabra>> = vec![Vec::new(); t.celdas.len() - primera];
        for p in l.palabras {
            // La palabra va a la última celda que empieza antes que su centro.
            let (x, y) = p.caja.centro();
            let k = (0..trozos.len())
                .rev()
                .find(|&k| {
                    let c = &t.celdas[primera + k];
                    x >= origen.0 + suma(&t.anchos, 0, c.columna) && y >= origen.1 + suma(&t.altos, 0, c.fila)
                })
                .unwrap_or(0);
            trozos[k].push(p);
        }
        for (k, palabras) in trozos.into_iter().enumerate() {
            t.celdas[primera + k].lineas.extend(linea_de(palabras));
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod pruebas {
    use super::*;
    use crate::muestras::tabla;
    use CambioTabla::*;

    pub(crate) fn textos(t: &Tabla) -> Vec<String> {
        t.celdas.iter().map(|c| format!("{},{}:{}", c.fila, c.columna, c.texto())).collect()
    }

    /// Cada posición tiene exactamente una celda y las medidas cuadran.
    pub(crate) fn valida(t: &Tabla) {
        assert_eq!((t.altos.len(), t.anchos.len()), (t.filas as usize, t.columnas as usize));
        let ocupadas: u32 = t.celdas.iter().map(|c| c.filas_unidas * c.columnas_unidas).sum();
        assert_eq!(ocupadas, t.filas * t.columnas);
        for f in 0..t.filas {
            for c in 0..t.columnas {
                assert!(t.celda(f, c).is_some(), "falta {f},{c}");
            }
        }
    }

    #[test]
    fn dividir_y_unir_se_deshacen() {
        for (dividir, unir) in [(DividirFila(0), UnirFilas(0)), (DividirColumna(1), UnirColumnas(1))] {
            let mut t = tabla(&[&["a b", "c d"], &["e f", "g h"]]);
            let antes = textos(&t);
            cambiar_tabla(&mut t, (0.0, 0.0), dividir).unwrap();
            valida(&t);
            assert_eq!(t.celdas.len(), 6);
            cambiar_tabla(&mut t, (0.0, 0.0), unir).unwrap();
            valida(&t);
            assert_eq!(textos(&t), antes);
        }
    }

    #[test]
    fn dividir_columna_reparte_las_palabras() {
        let mut t = tabla(&[&["a b", "x"], &["e f", "y"]]);
        cambiar_tabla(&mut t, (0.0, 0.0), DividirColumna(0)).unwrap();
        assert_eq!(textos(&t), ["0,0:a", "0,1:b", "0,2:x", "1,0:e", "1,1:f", "1,2:y"]);
    }

    #[test]
    fn unir_y_separar_celdas() {
        let mut t = tabla(&[&["a", "b", "c"], &["d", "e", "f"]]);
        let antes = textos(&t);
        cambiar_tabla(&mut t, (0.0, 0.0), UnirDerecha(0, 0)).unwrap();
        valida(&t);
        assert_eq!(textos(&t)[0], "0,0:a b");
        assert!(cambiar_tabla(&mut t, (0.0, 0.0), UnirAbajo(0, 0)).is_err());
        assert!(cambiar_tabla(&mut t, (0.0, 0.0), UnirFilas(0)).is_err());
        cambiar_tabla(&mut t, (0.0, 0.0), DividirColumna(0)).unwrap();
        valida(&t);
        assert_eq!(t.celda(0, 0).unwrap().columnas_unidas, 3);
        cambiar_tabla(&mut t, (0.0, 0.0), UnirColumnas(0)).unwrap();
        cambiar_tabla(&mut t, (0.0, 0.0), SepararCelda(0, 1)).unwrap();
        valida(&t);
        assert_eq!(textos(&t), antes);
    }

    #[test]
    fn borrar_respeta_las_celdas_unidas() {
        let mut t = tabla(&[&["a", "b"], &["c", "d"], &["e", "f"]]);
        cambiar_tabla(&mut t, (0.0, 0.0), UnirAbajo(0, 0)).unwrap();
        cambiar_tabla(&mut t, (0.0, 0.0), BorrarFila(0)).unwrap();
        valida(&t);
        assert_eq!(textos(&t), ["0,0:a c", "0,1:d", "1,0:e", "1,1:f"]);
        cambiar_tabla(&mut t, (0.0, 0.0), BorrarColumna(1)).unwrap();
        assert!(cambiar_tabla(&mut t, (0.0, 0.0), BorrarColumna(0)).is_err());
        valida(&t);
    }
}
