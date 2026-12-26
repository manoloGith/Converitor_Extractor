//! Comprueba los datos que se pueden comprobar: NIF, IBAN y fechas.
//!
//! La letra del DNI y las cifras de control del IBAN dicen si la lectura es buena. Si no
//! lo es y otra lectura posible del OCR sí cuadra, se cambia por ella. Si no cuadra
//! ninguna, solo se avisa: una cifra nunca se cambia por parecido.

use crate::texto::clave;
use crate::tipos::{CORREGIDO, DIA_MES, TipoCampo, a_cifra, mes};
use ce_modelo::{Documento, OrigenTexto, Palabra};

/// Otra lectura tiene que ser al menos así de probable (en logaritmo) para usarla.
const VENTAJA_MINIMA: f32 = -5.0;
/// Y esto más probable que la siguiente que también cuadre.
const DIFERENCIA: f32 = 2.0;
/// Confianza de un dato que no cuadra: hay que revisarlo.
const NO_CUADRA: f32 = 0.5;

/// Comprueba los datos de las páginas leídas por el OCR.
pub fn comprobar(doc: &mut Documento) {
    for bloque in doc.paginas.iter_mut().filter(|p| p.origen != OrigenTexto::Digital).flat_map(|p| &mut p.bloques) {
        let celdas = bloque.tabla.iter_mut().flat_map(|t| &mut t.celdas).flat_map(|c| &mut c.lineas);
        for linea in bloque.lineas.iter_mut().chain(celdas) {
            comprobar_linea(&mut linea.palabras);
        }
    }
}

/// Comprueba los datos de un renglón: corrige los que puede y baja la confianza del resto.
pub fn comprobar_linea(palabras: &mut [Palabra]) {
    let mut i = 0;
    while i < palabras.len() {
        let resto = &palabras[i..];
        let hallado = [TipoCampo::Iban, TipoCampo::Nif, TipoCampo::Fecha].into_iter().find_map(|tipo| {
            let maximo = if tipo == TipoCampo::Iban { 9 } else { 5 }.min(resto.len());
            (1..=maximo).rev().find(|&n| tiene_forma(tipo, &resto[..n])).map(|n| (tipo, n))
        });
        let Some((tipo, n)) = hallado else {
            i += 1;
            continue;
        };
        let nombrado = palabras[..i].iter().any(|p| ["nif", "cif", "dni", "nie"].contains(&clave(&p.texto).replace('.', "").as_str()));
        let grupo = &mut palabras[i..i + n];
        // Lo digital y lo revisado a mano está bien.
        if grupo.iter().all(|p| p.estilo.is_none() && p.confianza < 1.0) {
            revisar(tipo, grupo, nombrado);
        }
        i += n;
    }
}

/// Quita los signos que rodean a un dato: `(12345678Z),` → `12345678Z`.
fn limpio(texto: &str) -> &str {
    texto.trim_matches(|c: char| !c.is_alphanumeric())
}

fn juntar(palabras: &[Palabra]) -> String {
    palabras.iter().map(|p| p.texto.as_str()).collect::<Vec<_>>().join(" ")
}

/// Indica si unas palabras parecen un dato de este tipo, aunque no cuadre.
fn tiene_forma(tipo: TipoCampo, palabras: &[Palabra]) -> bool {
    let junto = juntar(palabras);
    let texto = limpio(&junto);
    let letras: Vec<char> = texto.chars().filter(|c| c.is_alphanumeric()).collect();
    let cifras = |l: &[char]| l.iter().all(|&c| a_cifra(c).is_some()) && l.iter().filter(|c| c.is_ascii_digit()).count() * 3 >= l.len() * 2;
    match tipo {
        TipoCampo::Iban => letras.len() == 24 && texto.starts_with("ES") && cifras(&letras[2..]),
        TipoCampo::Nif => {
            // En varias palabras, solo si lo que se separa es la letra: «12.345.678 Z».
            let suelta = |p: Option<&Palabra>| p.is_some_and(|p| limpio(&p.texto).chars().count() == 1);
            let extremo = |c: char| c.is_ascii_uppercase() || a_cifra(c).is_some();
            letras.len() == 9
                && texto.chars().all(|c| c.is_ascii_alphanumeric() || " .-".contains(c))
                && cifras(&letras[1..8])
                && extremo(letras[0])
                && extremo(letras[8])
                && (letras[0].is_ascii_uppercase() || letras[8].is_ascii_uppercase())
                && (palabras.len() == 1 || (palabras.len() <= 3 && (suelta(palabras.first()) || suelta(palabras.last()))))
        }
        TipoCampo::Fecha => match palabras {
            [_] => {
                let partes: Vec<&str> = texto.split(['/', '-']).collect();
                let largos: Vec<usize> = partes.iter().map(|p| p.len()).collect();
                let con_barras = texto.matches('/').count() == 2 && matches!(largos[..], [1..=2, 1..=2, 2 | 4]);
                let con_guiones = texto.matches('-').count() == 2 && matches!(largos[..], [1..=2, 1..=2, 4] | [4, 2, 2]);
                (con_barras || con_guiones) && cifras(&letras)
            }
            [dia, _, nombre, _, ano] => {
                let de = |p: &Palabra| matches!(p.texto.to_lowercase().as_str(), "de" | "del");
                let numero = |p: &Palabra, n: std::ops::RangeInclusive<usize>| {
                    let t = limpio(&p.texto);
                    n.contains(&t.len()) && cifras(&t.chars().collect::<Vec<_>>())
                };
                de(&palabras[1]) && de(&palabras[3]) && numero(dia, 1..=2) && numero(ano, 4..=4) && mes(limpio(&nombre.texto)).is_some()
            }
            _ => false,
        },
        _ => false,
    }
}

/// Lectura de un dato que cuadra, y si para ello se han cambiado letras por cifras.
fn cuadra(tipo: TipoCampo, texto: &str) -> Option<(String, bool)> {
    let texto = limpio(texto);
    // Una minúscula al principio de un NIF es una cifra: «l2345678Z».
    let primera = texto.chars().next().filter(|c| tipo == TipoCampo::Nif && c.is_ascii_lowercase());
    let (r, minuscula) = match primera {
        Some(c) => (tipo.exacto(&format!("{}{}", a_cifra(c)?, &texto[1..]))?, true),
        None => (tipo.exacto(texto)?, false),
    };
    match r.aviso {
        None | Some(DIA_MES) => Some((r.valor, minuscula)),
        Some(CORREGIDO) => Some((r.valor, true)),
        Some(_) => None,
    }
}

fn revisar(tipo: TipoCampo, palabras: &mut [Palabra], nombrado: bool) {
    let leido = cuadra(tipo, &juntar(palabras));
    if let Some((_, false)) = leido {
        // Que cuadre por casualidad es raro, así que la lectura es más segura de lo que parecía.
        let azar = match tipo {
            TipoCampo::Iban => 97.0,
            TipoCampo::Nif => 10.0,
            _ => 1.0,
        };
        for p in palabras {
            p.confianza /= p.confianza + (1.0 - p.confianza) / azar;
        }
        return;
    }
    if let Some((i, nueva)) = otra_que_cuadre(tipo, palabras) {
        cambiar(&mut palabras[i], nueva);
    } else if let Some((valor, true)) = leido.filter(|_| tipo != TipoCampo::Fecha) {
        reponer(palabras, &valor);
    } else {
        // Un código de letra y cifras puede no ser un CIF.
        let seguro_que_es = tipo != TipoCampo::Nif || nombrado || limpio(&palabras[0].texto).starts_with(|c: char| c.is_ascii_digit());
        if seguro_que_es {
            palabras.iter_mut().for_each(|p| p.confianza = p.confianza.min(NO_CUADRA));
        }
    }
}

/// La lectura alternativa del OCR con la que cuadra el dato, si está claro cuál es.
fn otra_que_cuadre(tipo: TipoCampo, palabras: &[Palabra]) -> Option<(usize, String)> {
    let mut validas: Vec<(f32, usize, &str)> = Vec::new();
    for (i, p) in palabras.iter().enumerate() {
        for l in p.lecturas.iter().filter(|l| l.ventaja > VENTAJA_MINIMA) {
            let textos: Vec<&str> =
                palabras.iter().enumerate().map(|(j, q)| if i == j { l.texto.as_str() } else { q.texto.as_str() }).collect();
            if matches!(cuadra(tipo, &textos.join(" ")), Some((_, false))) {
                validas.push((l.ventaja, i, &l.texto));
            }
        }
    }
    validas.sort_by(|a, b| b.0.total_cmp(&a.0));
    // Dos lecturas del mismo dato, como con y sin punto final, no se hacen la competencia.
    let (mejor, i, texto) = *validas.first()?;
    let rival = validas.iter().find(|v| (v.1, limpio(v.2)) != (i, limpio(texto)));
    rival.is_none_or(|r| mejor - r.0 > DIFERENCIA).then(|| (i, texto.to_string()))
}

fn cambiar(p: &mut Palabra, nueva: String) {
    if p.texto != nueva {
        let leida = std::mem::replace(&mut p.texto, nueva);
        p.texto_ocr.get_or_insert(leida);
    }
}

/// Escribe un valor sin separadores en unas palabras, conservando los que tenían.
fn reponer(palabras: &mut [Palabra], valor: &str) {
    let mut letras = valor.chars().rev();
    for p in palabras.iter_mut().rev() {
        let al_reves: Vec<char> =
            p.texto.chars().rev().map(|c| if c.is_alphanumeric() { letras.next().unwrap_or(c) } else { c }).collect();
        cambiar(p, al_reves.into_iter().rev().collect());
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use ce_modelo::{Lectura, Rect};

    /// Palabras separadas por espacios, y otras lecturas como (palabra, texto, ventaja).
    fn linea(texto: &str, otras: &[(usize, &str, f32)]) -> Vec<Palabra> {
        let lecturas = |i| {
            let suyas = otras.iter().filter(move |o| o.0 == i);
            suyas.map(|o| Lectura { texto: o.1.into(), ventaja: o.2 }).collect()
        };
        let palabra = |(i, t): (usize, &str)| Palabra {
            texto: t.into(),
            caja: Rect::default(),
            confianza: 0.85,
            estilo: None,
            texto_ocr: None,
            lecturas: lecturas(i),
        };
        texto.split(' ').enumerate().map(palabra).collect()
    }

    /// El texto que queda y las palabras que hay que revisar.
    fn resultado(texto: &str, otras: &[(usize, &str, f32)]) -> (String, Vec<String>) {
        let mut palabras = linea(texto, otras);
        comprobar_linea(&mut palabras);
        let dudosas = palabras.iter().filter(|p| p.es_dudosa()).map(|p| p.texto.clone()).collect();
        (juntar(&palabras), dudosas)
    }

    #[test]
    fn lo_que_cuadra_se_da_por_bueno() {
        for bien in ["DNI: 12345678Z.", "DNI 12.345.678 - Z", "CIF B12345674", "ES91 2100 0418 4502 0005 1332", "el 29/02/2024"] {
            assert_eq!(resultado(bien, &[]), (bien.into(), vec![]), "{bien}");
        }
        let mut p = linea("12345678Z", &[]);
        comprobar_linea(&mut p);
        assert!(p[0].confianza > 0.95 && p[0].confianza < 1.0);
    }

    #[test]
    fn usa_la_lectura_que_cuadra() {
        let r = resultado("DNI 12845678Z,", &[(1, "12645678Z,", -0.5), (1, "12345678Z,", -1.0), (1, "12345678Z.", -3.0)]);
        assert_eq!(r, ("DNI 12345678Z,".into(), vec!["12345678Z,".into()]));
        let r = resultado("ES91 2100 0419 4502 0005 1332", &[(2, "0418", -2.0)]);
        assert_eq!(r, ("ES91 2100 0418 4502 0005 1332".into(), vec!["0418".into()]));
        let r = resultado("el 81/03/2020", &[(1, "31/03/2020", -2.0)]);
        assert_eq!(r, ("el 31/03/2020".into(), vec!["31/03/2020".into()]));
        let r = resultado("a 37 de marzo de 2020", &[(1, "31", -2.0)]);
        assert_eq!(r, ("a 31 de marzo de 2020".into(), vec!["31".into()]));
        // Casi imposible según el OCR: no basta con que cuadre.
        assert_eq!(resultado("DNI 12845678Z", &[(1, "12345678Z", -9.0)]).0, "DNI 12845678Z");
    }

    #[test]
    fn cambia_letras_por_cifras_si_cuadra() {
        assert_eq!(resultado("NIF l2.345.678-Z", &[]).0, "NIF 12.345.678-Z");
        assert_eq!(resultado("ES91 21OO 0418 4502 0005 1332", &[]).0, "ES91 2100 0418 4502 0005 1332");
    }

    #[test]
    fn avisa_de_lo_que_no_cuadra_y_no_lo_cambia() {
        for (mal, dudosas) in [
            ("DNI 12345679Z", 1),
            ("ES91 2100 0418 4502 0005 1333", 6),
            ("el 31/02/2026", 1),
            ("CIF B12345678", 1),
            // Sin nada que diga que es un CIF, es un código cualquiera.
            ("ref. B12345678", 0),
            ("apartado 12-3-1", 0),
            ("1.054,76 y 2020/2021", 0),
        ] {
            let r = resultado(mal, &[]);
            assert_eq!((r.0.as_str(), r.1.len()), (mal, dudosas), "{mal}");
        }
    }
}
