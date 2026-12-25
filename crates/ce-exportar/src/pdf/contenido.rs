//! Lectura del contenido de una página: el programa que dibuja su texto e imágenes.
//!
//! Solo se busca lo necesario para retirar el texto que dejaron otros OCR. Lo
//! demás se conserva byte a byte.

use std::ops::Range;

/// Matriz de transformación de PDF.
pub type Matriz = [f32; 6];

pub const IDENTIDAD: Matriz = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// Aplica primero `a` y después `b`.
pub fn multiplicar(a: &Matriz, b: &Matriz) -> Matriz {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

/// Parte del estado gráfico que interesa.
#[derive(Clone, Copy)]
pub struct Estado {
    pub matriz: Matriz,
    /// El modo de dibujo del texto es invisible (3 o 7).
    pub invisible: bool,
}

pub enum Orden<'a> {
    /// Escribe texto. `rango` incluye sus operandos.
    Texto { rango: Range<usize>, operador: &'a [u8], operandos: Vec<&'a [u8]> },
    /// Dibuja una imagen o un formulario con nombre.
    Objeto { nombre: &'a [u8] },
}

/// Recorre las órdenes de dibujo, siguiendo el estado gráfico.
///
/// Devuelve cuántas `q` quedan sin cerrar.
pub fn recorrer<'a>(datos: &'a [u8], inicial: Estado, mut f: impl FnMut(Orden<'a>, &Estado)) -> usize {
    let mut estado = inicial;
    let mut pila = Vec::new();
    let mut operandos: Vec<Range<usize>> = Vec::new();
    let mut i = 0;
    while let Some(ficha) = siguiente(datos, i) {
        i = ficha.end;
        let t = &datos[ficha.clone()];
        if !es_operador(t) {
            operandos.push(ficha);
            continue;
        }
        let numeros = || -> Vec<f32> {
            operandos.iter().filter_map(|r| std::str::from_utf8(&datos[r.clone()]).ok()?.parse().ok()).collect()
        };
        match t {
            b"q" => pila.push(estado),
            b"Q" => estado = pila.pop().unwrap_or(estado),
            b"cm" => {
                if let Ok(m) = Matriz::try_from(numeros()) {
                    estado.matriz = multiplicar(&m, &estado.matriz);
                }
            }
            b"Tr" => estado.invisible = matches!(numeros()[..], [3.0 | 7.0]),
            b"Do" => {
                if let Some(nombre) = operandos.last().and_then(|r| datos[r.clone()].strip_prefix(b"/")) {
                    f(Orden::Objeto { nombre }, &estado);
                }
            }
            b"Tj" | b"TJ" | b"'" | b"\"" => {
                let desde = operandos.first().map_or(ficha.start, |r| r.start);
                let operandos = operandos.iter().map(|r| &datos[r.clone()]).collect();
                f(Orden::Texto { rango: desde..ficha.end, operador: t, operandos }, &estado);
            }
            b"ID" => i = fin_imagen(datos, i),
            _ => {}
        }
        operandos.clear();
    }
    pila.len()
}

fn es_blanco(c: u8) -> bool {
    matches!(c, 0 | 9 | 10 | 12 | 13 | 32)
}

fn es_regular(c: u8) -> bool {
    !es_blanco(c) && !b"()<>[]{}/%".contains(&c)
}

fn es_operador(t: &[u8]) -> bool {
    (t[0].is_ascii_alphabetic() || t[0] == b'\'' || t[0] == b'"') && !matches!(t, b"true" | b"false" | b"null")
}

/// La ficha que empieza en `i` o después. Una lista o un diccionario es una sola ficha.
fn siguiente(d: &[u8], mut i: usize) -> Option<Range<usize>> {
    loop {
        match *d.get(i)? {
            c if es_blanco(c) => i += 1,
            b'%' => {
                while !matches!(d.get(i), None | Some(b'\n' | b'\r')) {
                    i += 1;
                }
            }
            _ => break,
        }
    }
    let inicio = i;
    let mut nivel = 0usize;
    loop {
        match d.get(i) {
            None => break,
            Some(b'(') => i = fin_cadena(d, i),
            Some(b'<') if d.get(i + 1) == Some(&b'<') => {
                nivel += 1;
                i += 2;
            }
            Some(b'>') if d.get(i + 1) == Some(&b'>') => {
                nivel = nivel.saturating_sub(1);
                i += 2;
            }
            Some(b'<') => i = d[i..].iter().position(|&c| c == b'>').map_or(d.len(), |n| i + n + 1),
            Some(b'[') => {
                nivel += 1;
                i += 1;
            }
            Some(b']') => {
                nivel = nivel.saturating_sub(1);
                i += 1;
            }
            Some(b'%') if nivel > 0 => {
                while !matches!(d.get(i), None | Some(b'\n' | b'\r')) {
                    i += 1;
                }
            }
            Some(&c) => {
                i += 1;
                if c == b'/' || es_regular(c) {
                    while d.get(i).is_some_and(|&c| es_regular(c)) {
                        i += 1;
                    }
                }
            }
        }
        if nivel == 0 {
            break;
        }
    }
    Some(inicio..i)
}

fn fin_cadena(d: &[u8], mut i: usize) -> usize {
    let mut nivel = 0;
    while let Some(c) = d.get(i) {
        i += 1;
        match c {
            b'\\' => i += 1,
            b'(' => nivel += 1,
            b')' => {
                nivel -= 1;
                if nivel == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    i.min(d.len())
}

/// Final de los datos de una imagen incluida en el contenido (`BI … ID … EI`).
fn fin_imagen(d: &[u8], desde: usize) -> usize {
    let mut i = desde;
    while i + 2 <= d.len() {
        let suelta = &d[i..i + 2] == b"EI"
            && i > desde
            && es_blanco(d[i - 1])
            && d.get(i + 2).is_none_or(|&c| es_blanco(c));
        // Los datos pueden contener «EI» por casualidad: lo que sigue debe ser texto.
        let resto = &d[(i + 2).min(d.len())..(i + 12).min(d.len())];
        if suelta && resto.iter().all(|&c| matches!(c, 9 | 10 | 13 | 32..=126)) {
            return i + 2;
        }
        i += 1;
    }
    d.len()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn textos(datos: &[u8]) -> Vec<(String, bool, f32)> {
        let mut v = Vec::new();
        recorrer(datos, Estado { matriz: IDENTIDAD, invisible: false }, |o, e| {
            if let Orden::Texto { rango, .. } = o {
                v.push((String::from_utf8_lossy(&datos[rango]).into_owned(), e.invisible, e.matriz[0]));
            }
        });
        v
    }

    #[test]
    fn sigue_el_estado_y_las_cadenas() {
        let d = b"q 2 0 0 2 0 0 cm BT 3 Tr (a \\) Tj (b)) Tj [(c) -20 <64>]TJ ET Q\n% (x) Tj\nBT /F1 9 Tf (d)' ET";
        assert_eq!(
            textos(d),
            [("(a \\) Tj (b)) Tj".into(), true, 2.0), ("[(c) -20 <64>]TJ".into(), true, 2.0), ("(d)'".into(), false, 1.0)]
        );
    }

    #[test]
    fn salta_las_imagenes_incluidas() {
        let d = b"BI /W 2 /H 2 /CS /G /BPC 8 ID \x01 EI \xff(Tj EI Q (fin) Tj";
        assert_eq!(textos(d), [("(fin) Tj".into(), false, 1.0)]);
    }

    #[test]
    fn no_falla_con_contenido_cortado() {
        for d in [&b"(sin cerrar"[..], b"[1 2", b"<< /A", b"<41", b"BI ID", b")", b"]>> Tj", b"(a\\"] {
            textos(d);
        }
    }

    #[test]
    fn cuenta_estados_sin_cerrar() {
        assert_eq!(recorrer(b"q q Q", Estado { matriz: IDENTIDAD, invisible: false }, |_, _| ()), 1);
    }
}
