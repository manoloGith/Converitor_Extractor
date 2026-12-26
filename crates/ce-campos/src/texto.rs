//! Palabras de una página y búsqueda de textos en ella.

use ce_modelo::{Linea, Pagina, Rect, TipoControl};

/// Palabra con lo necesario para buscarla y agruparla.
#[derive(Debug, Clone)]
pub(crate) struct Ficha {
    pub texto: String,
    /// Texto sin tildes, mayúsculas ni signos, para comparar.
    pub clave: String,
    pub caja: Rect,
    pub confianza: f32,
    /// Bloque o celda de la que sale: dos fichas de grupos distintos no forman frase.
    pub grupo: usize,
    pub en_celda: bool,
    /// Está impresa en el mismo sitio en la muestra: no forma parte de un dato.
    pub fija: bool,
}

/// Todas las palabras de la página. «Fecha:14/03/2026» sale como dos.
pub(crate) fn fichas(pagina: &Pagina) -> Vec<Ficha> {
    let mut salida = Vec::new();
    let mut grupo = 0;
    for bloque in &pagina.bloques {
        fichas_de(&bloque.lineas, grupo, false, &mut salida);
        grupo += 1;
        for celda in bloque.tabla.iter().flat_map(|t| &t.celdas) {
            fichas_de(&celda.lineas, grupo, true, &mut salida);
            grupo += 1;
        }
    }
    quitar_casillas(pagina, &mut salida);
    salida
}

/// El OCR lee las casillas como una letra o un cuadro, a veces pegado a la palabra
/// siguiente: «XNacimiento». Eso no es texto.
fn quitar_casillas(pagina: &Pagina, fichas: &mut Vec<Ficha>) {
    let casillas = pagina.controles.iter().filter(|c| matches!(c.tipo, TipoControl::Casilla | TipoControl::Opcion));
    for (c, redonda) in casillas.map(|c| (c.caja, c.tipo == TipoControl::Opcion)) {
        let Some(i) = fichas.iter().position(|f| mismo_renglon(&f.caja, &c) && f.caja.solape_x(&c) >= 0.5 * c.ancho) else {
            continue;
        };
        let f = fichas.remove(i);
        let letras: Vec<char> = f.texto.chars().collect();
        let margen = 0.8 * c.ancho;
        let corte = if letras.len() == 1 {
            continue;
        } else if let Some(n) = letras.iter().position(|c| matches!(c, '□' | '☐' | '☒')) {
            n
        } else if c.x - f.caja.x < margen {
            0
        } else if f.caja.derecha() - c.derecha() < margen {
            letras.len()
        } else {
            // «provincial.Personal»: se corta hacia donde cae la casilla, mejor ante una mayúscula.
            let letra = (f.caja.ancho - c.ancho) / letras.len() as f32;
            let n = ((c.x - f.caja.x) / letra).round() as usize;
            let empieza = |&j: &usize| letras[j].is_uppercase() && !letras[j - 1].is_uppercase();
            let cerca = (n.saturating_sub(3).max(1)..(n + 4).min(letras.len())).filter(empieza);
            cerca.min_by_key(|j| j.abs_diff(n)).unwrap_or(n.min(letras.len()))
        };
        let antes: String = letras[..corte].iter().collect();
        let despues: String = letras[corte..].iter().collect();
        let resto = despues.trim_start_matches(['□', '☐', '☒', '✓', '×']);
        // La equis de la marca, pegada a su texto: «XCambio».
        let sigue = |r: &&str| r.starts_with(char::is_uppercase) || r.chars().count() >= 3;
        let resto = if resto.len() == despues.len() { resto.strip_prefix(['X', 'x']).filter(sigue).unwrap_or(resto) } else { resto };
        // Un círculo se lee como una «O»: «OMañana», pero no «Otros».
        let circulo = |r: &&str| redonda && r.starts_with(char::is_uppercase);
        let resto = resto.strip_prefix(['O', 'o', '0', '○', '©']).filter(circulo).unwrap_or(resto);
        let trozos = [(antes.as_str(), f.caja.x, c.x - 1.0), (resto, c.derecha() + 1.0, f.caja.derecha().max(c.derecha() + 2.0))];
        for (n, (texto, x0, x1)) in trozos.into_iter().filter(|t| !t.0.is_empty()).enumerate() {
            let caja = Rect { x: x0, ancho: (x1 - x0).max(1.0), ..f.caja };
            fichas.insert(i + n, Ficha { clave: clave(texto), texto: texto.into(), caja, ..f.clone() });
        }
    }
}

pub(crate) fn fichas_de(lineas: &[Linea], grupo: usize, en_celda: bool, salida: &mut Vec<Ficha>) {
    for p in lineas.iter().flat_map(|l| &l.palabras) {
        // Las líneas de puntos o guiones son el hueco, no un dato.
        if p.texto.chars().count() >= 3 && p.texto.chars().all(|c| matches!(c, '_' | '.' | '…')) {
            continue;
        }
        let total = p.texto.chars().count().max(1) as f32;
        let mut hechas = 0.0;
        for parte in partir(&p.texto) {
            let n = parte.chars().count() as f32;
            let caja = Rect { x: p.caja.x + p.caja.ancho * hechas / total, ancho: p.caja.ancho * n / total, ..p.caja };
            hechas += n;
            let sin_puntos = parte.trim_end_matches(['_', '…']);
            let parte = if parte.contains("_____") || parte.contains('…') { sin_puntos } else { parte };
            if parte.is_empty() {
                continue;
            }
            salida.push(Ficha { texto: parte.into(), clave: clave(parte), caja, confianza: p.confianza, grupo, en_celda, fija: false });
        }
    }
}

/// Separa la etiqueta pegada a su dato, sin romper horas ni direcciones web.
fn partir(texto: &str) -> Vec<&str> {
    if let Some(i) = texto.find(':') {
        let (a, b) = texto.split_at(i + 1);
        if a.chars().filter(|c| c.is_alphabetic()).count() >= 2 && !b.is_empty() && !b.starts_with('/') {
            return vec![a, b];
        }
    }
    // «Nº2026/0147»
    for prefijo in ["Nº", "N°", "nº", "n°"] {
        if texto.strip_prefix(prefijo).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit())) {
            return vec![prefijo, &texto[prefijo.len()..]];
        }
    }
    vec![texto]
}

/// Minúsculas, sin tildes y solo con letras y cifras.
pub(crate) fn clave(texto: &str) -> String {
    texto
        .chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric() || *c == '°')
        .map(|c| match c {
            'á' | 'à' => 'a',
            'é' | 'è' => 'e',
            'í' | 'ì' | 'ï' => 'i',
            'ó' | 'ò' => 'o',
            'ú' | 'ù' | 'ü' => 'u',
            // El OCR confunde el signo de grado con la «o» volada.
            'º' | '°' => 'o',
            'ª' => 'a',
            _ => c,
        })
        .collect()
}

/// Compara dos claves y perdona un fallo de OCR en las palabras largas.
pub(crate) fn se_parecen(a: &str, b: &str) -> bool {
    a == b || (a.chars().count().min(b.chars().count()) >= 5 && a_un_cambio(a, b))
}

fn a_un_cambio(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let inicio = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let resto = a.len().min(b.len()) - inicio;
    let fin = a.iter().rev().zip(b.iter().rev()).take(resto).take_while(|(x, y)| x == y).count();
    a.len().max(b.len()) - inicio - fin <= 1
}

/// Agrupa las fichas en renglones de arriba abajo, y cada uno de izquierda a derecha.
pub(crate) fn renglones<'a>(fichas: impl IntoIterator<Item = &'a Ficha>) -> Vec<Vec<&'a Ficha>> {
    let mut orden: Vec<&Ficha> = fichas.into_iter().collect();
    orden.sort_by(|a, b| a.caja.centro().1.total_cmp(&b.caja.centro().1));
    let mut filas: Vec<Vec<&Ficha>> = Vec::new();
    for f in orden {
        match filas.last_mut() {
            Some(fila) if mismo_renglon(&fila[fila.len() - 1].caja, &f.caja) => fila.push(f),
            _ => filas.push(vec![f]),
        }
    }
    for fila in &mut filas {
        fila.sort_by(|a, b| a.caja.x.total_cmp(&b.caja.x));
    }
    filas
}

pub(crate) fn mismo_renglon(a: &Rect, b: &Rect) -> bool {
    a.solape_y(b) > 0.5 * a.alto.min(b.alto)
}

pub(crate) fn unir(renglones: &[Vec<&Ficha>]) -> String {
    let filas: Vec<String> =
        renglones.iter().map(|r| r.iter().map(|f| f.texto.as_str()).collect::<Vec<_>>().join(" ")).collect();
    filas.join("\n")
}

/// Sitios donde aparece una frase, dada por sus claves.
pub(crate) fn buscar_frase(renglones: &[Vec<&Ficha>], frase: &[String]) -> Vec<Rect> {
    let mut salida = Vec::new();
    if frase.is_empty() {
        return salida;
    }
    for r in renglones {
        let r: Vec<&&Ficha> = r.iter().filter(|f| !f.clave.is_empty()).collect();
        for v in r.windows(frase.len()) {
            let seguidas = v.windows(2).all(|p| p[1].caja.x - p[0].caja.derecha() < 2.0 * p[0].caja.alto);
            if seguidas && v.iter().zip(frase).all(|(f, c)| se_parecen(&f.clave, c)) {
                salida.extend(Rect::envolver(v.iter().map(|f| &f.caja)));
            }
        }
    }
    salida
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn claves_parecidas() {
        assert_eq!(clave("Emisión:"), "emision");
        assert!(se_parecen("emision", "emlsion") && se_parecen("emision", "emisio") && se_parecen("emision", "eemision"));
        assert!(!se_parecen("emision", "omislon") && !se_parecen("iva", "iba"));
    }

    #[test]
    fn separa_la_etiqueta_pegada() {
        assert_eq!(partir("NIF:B12345674"), ["NIF:", "B12345674"]);
        assert_eq!(partir("Nº2026/0147"), ["Nº", "2026/0147"]);
        for entera in ["16:15", "https://a.es", "Total:"] {
            assert_eq!(partir(entera), [entera]);
        }
    }
}
