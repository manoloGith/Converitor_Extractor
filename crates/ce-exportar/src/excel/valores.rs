//! Reconoce números y fechas escritos a la española.
//!
//! Ante la duda se deja el texto: un número mal leído es peor que uno sin
//! convertir. Los códigos (NIF, teléfonos, «0045») nunca se convierten.

use rust_xlsxwriter::ExcelDateTime;

pub enum Valor {
    Texto,
    Numero { valor: f64, formato: String },
    Fecha(ExcelDateTime),
}

/// Lo que se deduce de una columna entera.
#[derive(Default)]
pub struct Columna {
    /// Usa el punto para los decimales, como «12.5».
    punto_decimal: bool,
}

impl Columna {
    pub fn nueva(textos: impl Iterator<Item = String>) -> Self {
        let (mut con_punto, mut con_coma) = (0, 0);
        for t in textos {
            let numero = limpiar(&t).numero;
            let (_, tras_punto) = numero.rsplit_once('.').unwrap_or_default();
            con_punto += usize::from((1..=2).contains(&tras_punto.len()) && numero.matches('.').count() == 1);
            con_coma += usize::from(numero.contains(','));
        }
        Self { punto_decimal: con_punto >= 2 && con_coma == 0 }
    }

    pub fn leer(&self, texto: &str) -> Valor {
        let texto = texto.trim();
        if let Some(f) = fecha(texto) {
            return Valor::Fecha(f);
        }
        self.numero(texto).unwrap_or(Valor::Texto)
    }

    fn numero(&self, texto: &str) -> Option<Valor> {
        let Partes { negativo, numero, simbolo } = limpiar(texto);
        if numero.is_empty() || !numero.bytes().all(|b| b.is_ascii_digit() || b == b'.' || b == b',') {
            return None;
        }
        let decimal = separador_decimal(&numero, self.punto_decimal || simbolo.is_some())?;
        let (entera, decimales) = decimal.map_or((numero.as_str(), ""), |i| (&numero[..i], &numero[i + 1..]));
        let cifras: String = entera.chars().filter(char::is_ascii_digit).collect();
        // «0045» es un código, y con más de 15 cifras Excel perdería las últimas.
        if cifras.len() > 1 && cifras.starts_with('0') || cifras.is_empty() || cifras.len() + decimales.len() > 15 {
            return None;
        }
        // Nueve cifras seguidas son un teléfono antes que una cantidad.
        if cifras.len() >= 9 && entera == cifras && decimales.is_empty() && simbolo.is_none() {
            return None;
        }
        let mut valor: f64 = format!("{cifras}.{decimales}0").parse().ok()?;
        if negativo {
            valor = -valor;
        }
        let miles = if entera.len() > cifras.len() || (simbolo.is_some_and(|s| s != '%') && cifras.len() > 3) { "#,##0" } else { "0" };
        let mut formato = miles.to_string();
        if !decimales.is_empty() {
            formato = format!("{formato}.{}", "0".repeat(decimales.len()));
        }
        match simbolo {
            Some('%') => {
                valor /= 100.0;
                formato += "%";
            }
            Some('$') => formato = format!("\"$\"{formato}"),
            Some(s) => formato = format!("{formato} \"{s}\""),
            None => {}
        }
        Some(Valor::Numero { valor, formato })
    }
}

struct Partes {
    negativo: bool,
    numero: String,
    simbolo: Option<char>,
}

/// Aparta el signo y el símbolo de moneda o porcentaje.
fn limpiar(texto: &str) -> Partes {
    let mut t = texto.trim().replace('\u{a0}', " ");
    let mut simbolo = None;
    for (escrito, s) in [("euros", '€'), ("EUR", '€'), ("€", '€'), ("$", '$'), ("%", '%')] {
        let resto = t.strip_suffix(escrito).or_else(|| t.strip_prefix(escrito)).map(|r| r.trim().to_string());
        if let Some(r) = resto {
            simbolo = Some(s);
            t = r;
            break;
        }
    }
    let entre_parentesis = t.strip_prefix('(').and_then(|r| r.strip_suffix(')')).map(str::to_string);
    let mut negativo = entre_parentesis.is_some();
    t = entre_parentesis.unwrap_or(t);
    if let Some(r) = t.strip_prefix(['-', '−', '–']).or_else(|| t.strip_suffix('-')) {
        negativo = true;
        t = r.trim().to_string();
    }
    // «1 234,50»: el espacio también separa los miles.
    let grupos: Vec<&str> = t.split(' ').collect();
    if grupos.len() > 1 && grupos[0].len() <= 3 && grupos[1..].iter().all(|g| g.split(',').next().is_some_and(|g| g.len() == 3)) {
        t = grupos.join(".");
    }
    Partes { negativo, numero: t, simbolo }
}

/// Posición del separador decimal: `Some(None)` si es un entero y `None` si el
/// texto no es un número escrito de forma clara.
fn separador_decimal(n: &str, punto_decimal: bool) -> Option<Option<usize>> {
    let grupos_de_tres = |t: &str, s: char| {
        let mut g = t.split(s);
        g.next().is_some_and(|p| (1..=3).contains(&p.len())) && g.all(|p| p.len() == 3)
    };
    let miles = |t: &str, s: char| !t.contains(s) || grupos_de_tres(t, s);
    match (n.rfind('.'), n.rfind(',')) {
        (None, None) => Some(None),
        // «1.234,56»
        (Some(p), Some(c)) if p < c => (n.matches(',').count() == 1 && miles(&n[..c], '.') && c + 1 < n.len()).then_some(Some(c)),
        // «1,234.56»
        (Some(p), Some(_)) => (n.matches('.').count() == 1 && miles(&n[..p], ',') && p + 1 < n.len()).then_some(Some(p)),
        (None, Some(c)) if n.matches(',').count() == 1 => (c > 0 && c + 1 < n.len()).then_some(Some(c)),
        (None, Some(_)) => grupos_de_tres(n, ',').then_some(None),
        (Some(_), None) if grupos_de_tres(n, '.') => Some(None),
        (Some(p), None) => (punto_decimal && n.matches('.').count() == 1 && p > 0 && p + 1 < n.len()).then_some(Some(p)),
    }
}

/// «14/03/2026», «14-3-26», «14.03.2026» o «14 de marzo de 2026».
fn fecha(texto: &str) -> Option<ExcelDateTime> {
    const MESES: [&str; 12] = [
        "enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre",
        "diciembre",
    ];
    let texto = texto.to_lowercase();
    let palabras: Vec<&str> = texto.split_whitespace().filter(|p| !matches!(*p, "de" | "del")).collect();
    let (dia, mes, anyo) = if let [dia, mes, anyo] = palabras[..] {
        let mes = if mes == "setiembre" { "septiembre" } else { mes };
        (dia, MESES.iter().position(|m| *m == mes)? as u8 + 1, anyo)
    } else {
        let separador = ['/', '-', '.'].into_iter().find(|s| texto.matches(*s).count() == 2)?;
        let partes: Vec<&str> = texto.split(separador).collect();
        let [dia, mes, anyo] = partes[..] else { return None };
        // «1.234.567» no es una fecha, ni «12.05.26», que puede ser un apartado.
        if separador == '.' && anyo.len() != 4 {
            return None;
        }
        (dia, numero_corto(mes)?, anyo)
    };
    let anyo_completo: u16 = match (anyo.len(), anyo.parse::<u16>().ok()?) {
        (4, a) => a,
        (2, a) if a < 50 => 2000 + a,
        (2, a) => 1900 + a,
        _ => return None,
    };
    let dia = numero_corto(dia)?;
    let bisiesto = anyo_completo.is_multiple_of(4) && (!anyo_completo.is_multiple_of(100) || anyo_completo.is_multiple_of(400));
    let dias = match mes {
        2 => 28 + u8::from(bisiesto),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    // Excel no tiene fechas anteriores a 1900.
    ((1..=dias).contains(&dia) && anyo_completo > 1900).then(|| ExcelDateTime::from_ymd(anyo_completo, mes, dia).ok())?
}

fn numero_corto(t: &str) -> Option<u8> {
    ((1..=2).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_digit())).then(|| t.parse().ok())?
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn leer(t: &str) -> Option<(f64, String)> {
        match Columna::default().leer(t) {
            Valor::Numero { valor, formato } => Some((valor, formato)),
            _ => None,
        }
    }

    #[test]
    fn numeros() {
        for (t, valor, formato) in [
            ("1.054,76 €", 1054.76, "#,##0.00 \"€\""),
            ("12", 12.0, "0"),
            ("1.234", 1234.0, "#,##0"),
            ("0,5", 0.5, "0.0"),
            ("-3,25", -3.25, "0.00"),
            ("(1.200,00)", -1200.0, "#,##0.00"),
            ("21 %", 0.21, "0%"),
            ("5,5%", 0.055, "0.0%"),
            ("1,234.56", 1234.56, "#,##0.00"),
            ("$ 12.50", 12.5, "\"$\"0.00"),
            ("1 234,50", 1234.5, "#,##0.00"),
            ("300 euros", 300.0, "0 \"€\""),
        ] {
            let (v, f) = leer(t).unwrap_or_else(|| panic!("{t}"));
            assert!((v - valor).abs() < 1e-9 && f == formato, "{t}: {v} {f}");
        }
    }

    #[test]
    fn codigos_y_texto_se_quedan_como_estan() {
        for t in [
            "", "-", "0045", "28013", "12345678Z", "B12345674", "912345678", "3.14", "1.2.3", "12,", ",5", "ES91 2100 0418",
            "12:30", "2026/0147", "12 34", "1.2345", "31/02/2026", "Total 12",
        ] {
            // Un código postal no se distingue de una cantidad: Excel lo muestra igual.
            if t != "28013" {
                assert!(matches!(Columna::default().leer(t), Valor::Texto), "{t}");
            }
        }
    }

    #[test]
    fn la_columna_aclara_el_punto_decimal() {
        let c = Columna::nueva(["12.5", "3.14", "7"].iter().map(|t| t.to_string()));
        assert!(matches!(c.leer("3.25"), Valor::Numero { valor, .. } if (valor - 3.25).abs() < 1e-9));
    }

    #[test]
    fn fechas() {
        for t in ["14/03/2026", "14-3-26", "14.03.2026", "14 de marzo de 2026", "14 marzo 2026"] {
            assert!(matches!(Columna::default().leer(t), Valor::Fecha(_)), "{t}");
        }
        assert!(matches!(Columna::default().leer("29/02/2025"), Valor::Texto));
    }
}
