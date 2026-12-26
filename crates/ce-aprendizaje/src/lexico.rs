//! Vocabulario general de español con la frecuencia de uso de cada palabra.

use std::collections::HashMap;
use std::sync::OnceLock;

/// Una palabra por línea y su frecuencia: `-100 · log10(f)`. Ver `datos/LICENCIA.md`.
static DATOS: &str = include_str!("../datos/vocabulario.txt");

/// Frecuencia, en log10, que se da a lo que no está en el vocabulario.
pub const DESCONOCIDA: f32 = -8.0;

/// Frecuencia de uso en log10 de una palabra en minúsculas: `de` ≈ -1, `acetato` = -6.
pub fn frecuencia(palabra: &str) -> Option<f32> {
    static LEXICO: OnceLock<HashMap<&str, u16>> = OnceLock::new();
    let lexico = LEXICO.get_or_init(|| {
        DATOS.lines().filter_map(|l| l.split_once(' ')).filter_map(|(p, n)| Some((p, n.parse().ok()?))).collect()
    });
    lexico.get(palabra).map(|&n| f32::from(n) / -100.0)
}

/// Frecuencia que se da a las palabras del diccionario que no están en el vocabulario.
const RARA: f32 = -7.2;

/// `true` si la palabra, en minúsculas, está en el diccionario: 660.000 formas, con
/// conjugaciones y plurales. A diferencia del vocabulario, no tiene faltas de ortografía.
pub fn en_diccionario(palabra: &str) -> bool {
    static DICCIONARIO: OnceLock<fst::Set<&[u8]>> = OnceLock::new();
    let leer = || fst::Set::new(&include_bytes!("../datos/diccionario.fst")[..]).expect("diccionario válido");
    DICCIONARIO.get_or_init(leer).contains(palabra)
}

/// `true` si la palabra existe al ponerle una tilde.
pub fn solo_falta_tilde(palabra: &str) -> bool {
    palabra.char_indices().any(|(i, c)| {
        let tilde = match c {
            'a' => 'á',
            'e' => 'é',
            'i' => 'í',
            'o' => 'ó',
            'u' => 'ú',
            _ => return false,
        };
        en_diccionario(&format!("{}{tilde}{}", &palabra[..i], &palabra[i + 1..]))
    })
}

/// Como [`frecuencia`], pero conoce también las palabras raras del diccionario.
pub fn uso(palabra: &str) -> Option<f32> {
    frecuencia(palabra).or_else(|| en_diccionario(palabra).then_some(RARA))
}

/// `false` si las palabras más comunes del texto son de otro idioma: entonces
/// corregirlo como si fuera español lo estropearía.
pub fn parece_espanol<'a>(palabras: impl Iterator<Item = &'a str>) -> bool {
    const ESPANOL: &[&str] = &["y", "el", "los", "las", "del", "en", "una", "con", "por"];
    // Catalán, gallego, portugués, francés, inglés e italiano.
    const OTROS: &[&str] = &[
        "i", "els", "amb", "dels", "és", "als", "unha", "do", "dos", "da", "das", "os", "não", "uma", "em", "com", "et",
        "le", "les", "du", "des", "est", "dans", "the", "of", "and", "to", "di", "il", "della", "per",
    ];
    let (mut propias, mut ajenas) = (0, 0);
    for p in palabras.map(|p| p.trim_matches(|c: char| !c.is_alphabetic())) {
        propias += usize::from(ESPANOL.contains(&p));
        ajenas += usize::from(OTROS.contains(&p));
    }
    // En un texto español casi no aparecen; con la mitad ya es bilingüe.
    ajenas * 2 <= propias
}

/// `true` si casi ninguna palabra existe: el texto digital de un PDF con las
/// letras mal codificadas, como `gsqs#mrwtigxsve`.
pub fn sin_sentido<'a>(palabras: impl Iterator<Item = &'a str>) -> bool {
    let (mut total, mut conocidas) = (0, 0);
    for p in palabras {
        let p = p.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
        if p.chars().filter(|c| c.is_alphabetic()).count() >= 3 {
            total += 1;
            conocidas += usize::from(frecuencia(&p).is_some());
        }
    }
    total >= 10 && conocidas * 5 < total
}

/// Palabras cortas que de verdad se usan solas. Las demás de una a tres letras
/// del vocabulario son sobre todo siglas y trozos.
const CORTAS: &[&str] = &[
    "a", "al", "con", "de", "del", "e", "el", "en", "es", "ese", "fue", "ha", "la", "las", "le", "les", "lo", "los",
    "más", "mi", "ni", "no", "o", "por", "que", "se", "ser", "si", "sin", "son", "su", "sus", "tal", "un", "una", "uno",
    "y", "ya",
];

/// Dónde podría faltar un espacio: `deDesarrollo` → 2, `ESTADOINTERINA` → 6.
///
/// Da la posición, en letras, y lo corrientes que son las dos partes (log10).
/// Es solo una sospecha: hay que confirmarla viendo si en la imagen hay un hueco.
pub fn cortes(palabra: &str) -> Vec<(usize, f32)> {
    let letras: Vec<char> = palabra.to_lowercase().chars().collect();
    let texto = |r: &[char]| r.iter().collect::<String>();
    if letras.len() < 4 || !letras.iter().all(|c| c.is_alphabetic()) || frecuencia(&texto(&letras)).is_some() {
        return Vec::new();
    }
    let valor = |parte: &[char]| {
        let parte = texto(parte);
        let f = frecuencia(&parte)?;
        let vale = if parte.chars().count() <= 3 { CORTAS.contains(&parte.as_str()) } else { f > -6.2 };
        vale.then_some(f)
    };
    (1..letras.len()).filter_map(|i| Some((i, valor(&letras[..i])? + valor(&letras[i..])?))).collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn distingue_otros_idiomas() {
        let es = |t: &str| parece_espanol(t.split(' '));
        assert!(es("El informe de los servicios y las obras del municipio"));
        assert!(es("RESOLUCION"), "sin pistas, se supone español");
        assert!(!es("El termini per presentar els documents i les dades"));
        assert!(!es("Le conseil des ministres et du travail"));
    }

    #[test]
    fn reconoce_texto_mal_codificado() {
        assert!(sin_sentido("gsqs mrwtigxsve EGXE MRWTIGGM GWREMR xvefens hiwhi pew xvehe hi psw wivzmgmsw".split(' ')));
        assert!(!sin_sentido("Ley de acceso a los servicios públicos y registro de las actividades del centro BOE".split(' ')));
    }

    #[test]
    fn sospecha_donde_falta_un_espacio() {
        let posiciones = |p| cortes(p).into_iter().map(|(i, _)| i).collect::<Vec<_>>();
        assert_eq!(posiciones("deDesarrollo"), [2]);
        assert!(posiciones("ESTADOINTERINA").contains(&6));
        assert!(cortes("desarrollo").is_empty(), "existe");
        assert!(cortes("Sacatepéquez").is_empty(), "no se parte en palabras conocidas");
    }
}
