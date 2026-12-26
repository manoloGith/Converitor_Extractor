//! Qué palabras suelen ir juntas en español.
//!
//! Es lo que permite elegir entre dos palabras que existen: en «la caso de campo» no
//! encaja «caso», aunque esté bien escrita.

use crate::lexico;
use std::sync::OnceLock;

/// Parejas de palabras seguidas. Ver `datos/LICENCIA.md`.
///
/// No guarda las palabras, sino un resumen de 32 bits de cada pareja. Los 16 primeros
/// dicen en qué grupo está. Van primero los tamaños de los 65.536 grupos, después los
/// otros 16 bits de cada pareja, en orden dentro de su grupo, y al final sus valores.
static DATOS: &[u8] = include_bytes!("../datos/parejas.bin");
const GRUPOS: usize = 1 << 16;
/// Veces que aparece una pareja (de 215 millones) para que esté guardada, en log10.
const CORTE: f32 = MINIMO_LOG10 - 8.333;
const MINIMO_LOG10: f32 = 0.778;

/// Lo que ocupa el lugar de una palabra al empezar o acabar una frase, y el de una cifra.
pub const LIMITE: &str = "<s>";
pub const CIFRA: &str = "<n>";

fn resumen(a: &str, b: &str) -> u32 {
    let paso = |x: u64, c: u8| (x ^ u64::from(c)).wrapping_mul(0x0100_0000_01b3);
    let x = a.bytes().chain([b' ']).chain(b.bytes()).fold(0xcbf2_9ce4_8422_2325, paso);
    ((x ^ (x >> 32)).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32) as u32
}

/// Valor guardado de una pareja de palabras en minúsculas.
fn guardada(a: &str, b: &str) -> Option<f32> {
    static INICIOS: OnceLock<Vec<u32>> = OnceLock::new();
    let inicios = INICIOS.get_or_init(|| {
        let sumar = |total: &mut u32, &n: &u8| Some(std::mem::replace(total, *total + u32::from(n)));
        DATOS[..GRUPOS].iter().chain(&[0]).scan(0, sumar).collect()
    });
    let clave = resumen(a, b);
    let (grupo, resto) = ((clave >> 16) as usize, clave as u16);
    let total = inicios[GRUPOS] as usize;
    let (desde, hasta) = (inicios[grupo] as usize, inicios[grupo + 1] as usize);
    let restos = &DATOS[GRUPOS..GRUPOS + 2 * total];
    let i = (desde..hasta).find(|&i| u16::from_le_bytes([restos[2 * i], restos[2 * i + 1]]) == resto)?;
    Some(f32::from(DATOS[GRUPOS + 2 * total + i]) / 10.0 - 8.0)
}

/// Logaritmo natural de cuánto más aparecen juntas dos palabras que si fuera por azar.
pub fn afinidad(a: &str, b: &str) -> f32 {
    guardada(a, b).unwrap_or_else(|| {
        let uso = |p: &str| match p {
            LIMITE => -1.02,
            CIFRA => -1.47,
            _ => lexico::uso(p).unwrap_or(lexico::DESCONOCIDA),
        };
        // Si por azar ya debería haber aparecido y no está, es que no van juntas.
        ((CORTE - uso(a) - uso(b)) * std::f32::consts::LN_10 - 0.7).clamp(-5.0, 0.0)
    })
}

/// Cómo ve el contexto a una palabra vecina: en minúsculas y sin signos.
/// `None` si no dice nada, como un código.
fn ficha(palabra: &str) -> Option<String> {
    let (_, nucleo, _) = crate::separar_signos(palabra);
    if nucleo.starts_with(|c: char| c.is_ascii_digit()) {
        return Some(CIFRA.into());
    }
    crate::solo_letras(nucleo).then(|| nucleo.to_lowercase())
}

/// Lo que hay antes de `palabra`, si la anterior es `vecina`.
pub fn antes(vecina: Option<&str>, palabra: &str) -> Option<String> {
    let (abre, ..) = crate::separar_signos(palabra);
    match vecina {
        Some(v) if !abre.contains(['(', '«', '“']) && !v.ends_with(['.', ':', ';', '?', '!']) => ficha(v),
        _ => Some(LIMITE.into()),
    }
}

/// Lo que hay después de `palabra`, si la siguiente es `vecina`.
pub fn despues(palabra: &str, vecina: Option<&str>) -> Option<String> {
    let (_, _, cierra) = crate::separar_signos(palabra);
    match vecina {
        Some(v) if !cierra.contains(['.', ':', ';', '?', '!']) && !v.starts_with(['(', '«', '“']) => ficha(v),
        _ => Some(LIMITE.into()),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn sabe_que_palabras_van_juntas() {
        assert!(afinidad("por", "ejemplo") > 2.0);
        assert!(afinidad("la", "casa") > afinidad("la", "caso") + 2.0);
        assert!(afinidad("el", "caso") > afinidad("el", "casa") + 2.0);
        assert!(afinidad(CIFRA, "euros") > 1.0);
        assert_eq!(afinidad("gorbatusa", "kwxz"), 0.0, "de lo que no conoce no opina");
    }

    #[test]
    fn mira_solo_dentro_de_la_frase() {
        assert_eq!(antes(Some("casa,"), "blanca").as_deref(), Some("casa"));
        assert_eq!(antes(Some("casa."), "Blanca").as_deref(), Some(LIMITE));
        assert_eq!(antes(Some("casa"), "(blanca)").as_deref(), Some(LIMITE));
        assert_eq!(antes(Some("1.234,50"), "euros").as_deref(), Some(CIFRA));
        assert_eq!(antes(Some("B-12"), "euros"), None);
        assert_eq!(despues("casa:", Some("blanca")).as_deref(), Some(LIMITE));
        assert_eq!(despues("casa", None).as_deref(), Some(LIMITE));
    }
}
