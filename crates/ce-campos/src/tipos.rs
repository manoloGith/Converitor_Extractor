//! Tipos de campo: encuentra el dato dentro de un texto, lo comprueba y lo normaliza.

use crate::texto::{clave, se_parecen};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TipoCampo {
    /// Cualquier texto, tal como aparece.
    #[default]
    Texto,
    Numero,
    Importe,
    Fecha,
    /// NIF, NIE o CIF español.
    Nif,
    Iban,
    Telefono,
    Correo,
    /// Casilla de un formulario: `Sí` o `No`.
    Casilla,
    /// Sitio para firmar: `Sí` si hay una firma, `No` si no. No dice de quién es.
    Firma,
    /// Filas y columnas de una tabla.
    Tabla,
}

/// Dato encontrado en un texto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interpretado {
    /// Forma normalizada: `2026-03-14`, `1054.76`, `B12345674`.
    pub valor: String,
    /// Motivo para revisarlo, si lo hay.
    pub aviso: Option<&'static str>,
}

const VARIOS: &str = "hay más de un dato de este tipo en el recuadro";
pub(crate) const CORREGIDO: &str = "se han cambiado letras por cifras parecidas";
const AMBIGUO: &str = "no está claro si la coma separa miles o decimales";
const CONTROL: &str = "la letra o el dígito de control no coincide";
pub(crate) const DIA_MES: &str = "el día y el mes parecen cambiados de orden";

impl TipoCampo {
    pub const TODOS: [TipoCampo; 11] = [
        Self::Texto, Self::Numero, Self::Importe, Self::Fecha, Self::Nif, Self::Iban, Self::Telefono, Self::Correo,
        Self::Casilla, Self::Firma, Self::Tabla,
    ];

    /// Nombre para mostrar.
    pub fn nombre(self) -> &'static str {
        match self {
            Self::Texto => "Texto",
            Self::Numero => "Número",
            Self::Importe => "Importe",
            Self::Fecha => "Fecha",
            Self::Nif => "NIF, NIE o CIF",
            Self::Iban => "IBAN",
            Self::Telefono => "Teléfono",
            Self::Correo => "Correo electrónico",
            Self::Casilla => "Casilla",
            Self::Firma => "Firma",
            Self::Tabla => "Tabla",
        }
    }

    /// Palabras que puede ocupar un dato como mucho.
    pub(crate) fn palabras(self) -> usize {
        match self {
            Self::Importe | Self::Numero | Self::Nif => 4,
            Self::Fecha | Self::Telefono => 6,
            Self::Iban => 9,
            Self::Correo => 3,
            Self::Casilla | Self::Firma => 1,
            Self::Texto | Self::Tabla => usize::MAX,
        }
    }

    /// Busca el dato en un texto que puede traer algo más alrededor.
    pub fn interpretar(self, texto: &str) -> Option<Interpretado> {
        if matches!(self, Self::Texto | Self::Tabla) {
            let valor = texto.trim();
            return (!valor.is_empty()).then(|| Interpretado { valor: valor.into(), aviso: None });
        }
        if self == Self::Firma {
            // Lo que se lee sobre una firma son garabatos.
            return None;
        }
        if self == Self::Casilla {
            return marca(texto).map(|si| Interpretado { valor: if si { "Sí" } else { "No" }.into(), aviso: None });
        }
        // Una fecha o un IBAN pueden seguir en la línea siguiente; una cifra no.
        let en_varias = matches!(self, Self::Fecha | Self::Iban | Self::Correo);
        let trozos: Vec<&str> = if en_varias { vec![texto] } else { texto.lines().collect() };
        let mut hallados: Vec<(bool, Interpretado)> = Vec::new();
        for trozo in trozos {
            let palabras: Vec<&str> = trozo.split_whitespace().collect();
            let mut i = 0;
            while i < palabras.len() {
                let maximo = self.palabras().min(palabras.len() - i);
                let hallado = (1..=maximo).rev().find_map(|n| {
                    let junto = palabras[i..i + n].join(" ");
                    self.exacto(&junto).map(|r| (n, es_dinero(&junto), r))
                });
                match hallado {
                    Some((n, dinero, r)) => {
                        hallados.push((dinero, r));
                        i += n;
                    }
                    None => i += 1,
                }
            }
        }
        // «A 30 días: 1.054,76 €»: el importe es el que lleva moneda o decimales.
        if self == Self::Importe && hallados.iter().any(|(d, _)| *d) {
            hallados.retain(|(d, _)| *d);
        }
        if hallados.iter().any(|(_, r)| r.aviso.is_none()) {
            hallados.retain(|(_, r)| r.aviso.is_none());
        }
        let distintos = hallados.windows(2).any(|w| w[0].1.valor != w[1].1.valor);
        let (_, mut primero) = hallados.into_iter().next()?;
        if distintos {
            primero.aviso = Some(VARIOS);
        }
        Some(primero)
    }

    /// Interpreta un texto que debe ser justo el dato, sin nada más.
    pub(crate) fn exacto(self, texto: &str) -> Option<Interpretado> {
        let texto = texto.trim_end_matches(['.', ',', ';', ':']).trim_start_matches([':', ';', ',', '.', '=']).trim();
        match self {
            Self::Texto | Self::Tabla | Self::Casilla | Self::Firma => None,
            Self::Numero | Self::Importe => numero(texto, self == Self::Importe),
            Self::Fecha => fecha(texto),
            Self::Nif => nif(texto),
            Self::Iban => iban(texto),
            Self::Telefono => telefono(texto),
            Self::Correo => correo(texto),
        }
    }
}

/// Interpreta lo leído en una casilla: una equis es sí; un cuadro vacío, no.
fn marca(texto: &str) -> Option<bool> {
    let limpio: String = texto.chars().filter(|c| !c.is_whitespace() && !"[]()|".contains(*c)).collect();
    match limpio.to_lowercase().as_str() {
        "x" | "v" | "✓" | "✔" | "✗" | "✘" | "☒" | "☑" | "■" | "sí" | "si" | "×" => Some(true),
        "☐" | "□" | "no" => Some(false),
        _ => None,
    }
}

fn dato(valor: String, aviso: Option<&'static str>) -> Option<Interpretado> {
    Some(Interpretado { valor, aviso })
}

const MONEDAS: [&str; 12] = ["€", "$", "eur", "euros", "euro", "usd", "mxn", "cop", "s/.", "s/", "bs", "pesos"];

fn es_dinero(texto: &str) -> bool {
    let bajo = texto.to_lowercase();
    let decimales = texto.trim_end_matches(|c: char| !c.is_ascii_digit()).rsplit_once([',', '.']);
    MONEDAS.iter().any(|m| bajo.contains(m)) || decimales.is_some_and(|(_, d)| d.len() == 2)
}

/// Cifra que el OCR confunde con una letra.
pub(crate) fn a_cifra(c: char) -> Option<char> {
    Some(match c {
        '0'..='9' => c,
        'O' | 'o' | 'D' | 'Q' => '0',
        'l' | 'I' | 'i' | '|' => '1',
        'Z' | 'z' => '2',
        'S' | 's' => '5',
        'G' => '6',
        'B' => '8',
        _ => return None,
    })
}

fn numero(texto: &str, importe: bool) -> Option<Interpretado> {
    let mut t = texto.to_string();
    let mut negativo = false;
    if let Some(dentro) = t.strip_prefix('(').and_then(|r| r.strip_suffix(')')) {
        (negativo, t) = (true, dentro.to_string());
    }
    // Quita la moneda y el signo, que pueden ir en cualquier orden.
    loop {
        let antes = t.len();
        t = t.trim().to_string();
        for m in MONEDAS {
            let bajo = t.to_lowercase();
            // Con letras de otros idiomas la minúscula puede ocupar distinto.
            if bajo.len() != t.len() {
                return None;
            }
            if bajo.starts_with(m) {
                t = t[m.len()..].to_string();
            } else if bajo.ends_with(m) {
                t.truncate(t.len() - m.len());
            }
        }
        if let Some(r) = t.strip_prefix(['-', '−', '–']).or_else(|| t.strip_suffix(['-', '−'])) {
            (negativo, t) = (true, r.to_string());
        }
        t = t.trim_start_matches('+').trim_end_matches(['%', '.', ',']).to_string();
        if t.len() == antes {
            break;
        }
    }
    let cifras = t.chars().filter(char::is_ascii_digit).count();
    let otras = t.chars().filter(|c| c.is_alphabetic()).count();
    if cifras == 0 || cifras < otras {
        return None;
    }
    let mut limpio = String::new();
    for c in t.chars() {
        limpio.push(match c {
            '.' | ',' | ' ' | '\'' => c,
            '’' => '\'',
            _ => a_cifra(c)?,
        });
    }
    let (valor, ambiguo) = separadores(&limpio, importe)?;
    let aviso = if otras > 0 { Some(CORREGIDO) } else { ambiguo.then_some(AMBIGUO) };
    dato(if negativo { format!("-{valor}") } else { valor }, aviso)
}

/// Distingue miles de decimales: «1.054,76», «1,054.76», «1 054,76» o «1054.76».
fn separadores(t: &str, importe: bool) -> Option<(String, bool)> {
    // El OCR deja a veces un espacio tras el separador: «1.054, 76».
    let t = t.replace(", ", ",").replace(". ", ".").replace(" ,", ",").replace(" .", ".");
    let ultimo = t.rfind(['.', ',']);
    // «4.291.14»: el OCR ha leído la coma como un punto. Dos cifras no pueden ser miles.
    let dos_al_final = ultimo.is_some_and(|i| t.len() - i == 3);
    let mut ambiguo = false;
    let decimal = ultimo.filter(|&i| {
        let (antes, signo, despues) = (&t[..i], &t[i..=i], &t[i + 1..]);
        if antes.contains(signo) && !dos_al_final {
            return false;
        }
        if antes.contains(['.', ',', '\'']) || despues.len() != 3 || antes.is_empty() || antes == "0" || antes.len() > 3 {
            return true;
        }
        // Un solo separador y tres cifras: «1.250» son miles; «1,250» depende del país.
        if signo == "," {
            ambiguo = true;
            return !importe;
        }
        false
    });
    let (entera, decimales) = decimal.map_or((t.as_str(), ""), |i| (&t[..i], &t[i + 1..]));
    if !decimales.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut grupos = entera.split(['.', ',', ' ', '\'']);
    let primero = grupos.next()?;
    let resto: Vec<&str> = grupos.collect();
    if resto.iter().any(|g| g.len() != 3) || (!resto.is_empty() && !(1..=3).contains(&primero.len())) {
        return None;
    }
    let junto = format!("{primero}{}", resto.concat());
    let sin_ceros = junto.trim_start_matches('0');
    let entera = if sin_ceros.is_empty() { "0" } else { sin_ceros };
    Some((if decimales.is_empty() { entera.into() } else { format!("{entera}.{decimales}") }, ambiguo))
}

const MESES: [&str; 12] = [
    "enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre",
    "diciembre",
];

pub(crate) fn mes(palabra: &str) -> Option<u32> {
    let c = clave(palabra);
    if c == "setiembre" || c == "set" || c == "sept" {
        return Some(9);
    }
    if let Some(i) = MESES.iter().position(|m| c == *m || c == m[..3]) {
        return Some(i as u32 + 1);
    }
    // «julio» y «junio» se distinguen en una letra: solo vale si no hay duda.
    let mut parecidos = (1..).zip(MESES).filter(|(_, m)| se_parecen(&c, m));
    parecidos.next().filter(|_| parecidos.next().is_none()).map(|(n, _)| n)
}

fn fecha(texto: &str) -> Option<Interpretado> {
    let partes: Vec<&str> =
        texto.split([' ', '/', '-', '.', ',']).filter(|p| !matches!(p.to_lowercase().as_str(), "" | "de" | "del")).collect();
    let mut corregido = false;
    let mut cifra = |t: &str, largos: std::ops::RangeInclusive<usize>| -> Option<u32> {
        if !largos.contains(&t.len()) || !t.chars().any(|c| c.is_ascii_digit()) {
            return None;
        }
        let limpia: String = t.chars().map(a_cifra).collect::<Option<_>>()?;
        corregido |= limpia != t;
        limpia.parse().ok()
    };
    let (dia, mes, ano, cambiado) = match partes[..] {
        // «2.026»: el año escrito con punto de miles.
        [d, m, a, b] if a.len() == 1 && b.len() == 3 => (cifra(d, 1..=2)?, mes(m)?, cifra(a, 1..=1)? * 1000 + cifra(b, 3..=3)?, false),
        [a, m, d] if a.len() == 4 && mes(a).is_none() => (cifra(d, 1..=2)?, cifra(m, 1..=2)?, cifra(a, 4..=4)?, false),
        [d, m, a] => {
            let largo = if a.len() == 2 { 2..=2 } else { 4..=4 };
            let ano = cifra(a, largo)?;
            let ano = if ano < 50 { 2000 + ano } else if ano < 100 { 1900 + ano } else { ano };
            if let Some(m) = mes(m) {
                (cifra(d, 1..=2)?, m, ano, false)
            } else if let Some(m) = mes(d) {
                (cifra(partes[1], 1..=2)?, m, ano, false)
            } else {
                let (d, m) = (cifra(d, 1..=2)?, cifra(m, 1..=2)?);
                if m > 12 && d <= 12 { (m, d, ano, true) } else { (d, m, ano, false) }
            }
        }
        _ => return None,
    };
    let bisiesto = ano % 4 == 0 && (ano % 100 != 0 || ano % 400 == 0);
    let dias = match mes {
        2 if bisiesto => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    if !(1..=dias).contains(&dia) || !(1000..=2999).contains(&ano) {
        return None;
    }
    let aviso = if cambiado { Some(DIA_MES) } else { corregido.then_some(CORREGIDO) };
    dato(format!("{ano:04}-{mes:02}-{dia:02}"), aviso)
}

/// Quita los separadores habituales de un número de documento.
fn compactar(texto: &str) -> Option<String> {
    texto
        .chars()
        .filter(|c| !matches!(c, ' ' | '.' | '-' | '–' | '/'))
        .map(|c| c.is_ascii_alphanumeric().then(|| c.to_ascii_uppercase()))
        .collect()
}

const LETRAS_DNI: &[u8; 23] = b"TRWAGMYFPDXBNJZSQVHLCKE";
const LETRAS_CIF: &[u8; 10] = b"JABCDEFGHI";

fn control_nif(t: &str) -> bool {
    let b = t.as_bytes();
    let cifras = |t: &str| t.bytes().all(|c| c.is_ascii_digit());
    if b[0].is_ascii_digit() || b"XYZ".contains(&b[0]) {
        let numero = match b[0] {
            b'X' => format!("0{}", &t[1..8]),
            b'Y' => format!("1{}", &t[1..8]),
            b'Z' => format!("2{}", &t[1..8]),
            _ => t[..8].to_string(),
        };
        return cifras(&numero) && numero.parse::<usize>().is_ok_and(|n| LETRAS_DNI[n % 23] == b[8]);
    }
    if !cifras(&t[1..8]) {
        return false;
    }
    if b"KLM".contains(&b[0]) {
        return t[1..8].parse::<usize>().is_ok_and(|n| LETRAS_DNI[n % 23] == b[8]) || control_cif(b);
    }
    control_cif(b)
}

fn control_cif(b: &[u8]) -> bool {
    let suma: u32 = b[1..8]
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let n = u32::from(c - b'0') * if i % 2 == 0 { 2 } else { 1 };
            n / 10 + n % 10
        })
        .sum();
    let control = ((10 - suma % 10) % 10) as usize;
    match b[0] {
        b'A' | b'B' | b'E' | b'H' => b[8] == b'0' + control as u8,
        b'K' | b'L' | b'M' | b'P' | b'Q' | b'R' | b'S' | b'W' | b'N' => b[8] == LETRAS_CIF[control],
        _ => b[8] == b'0' + control as u8 || b[8] == LETRAS_CIF[control],
    }
}

fn nif(texto: &str) -> Option<Interpretado> {
    let mut t = compactar(texto)?;
    if t.len() == 11 && t.starts_with("ES") {
        t.drain(..2);
    }
    if t.len() != 9 || t.bytes().filter(u8::is_ascii_digit).count() < 6 {
        return None;
    }
    let (primera, ultima) = (t.as_bytes()[0], t.as_bytes()[8]);
    let forma = |b: u8| b"XYZABCDEFGHJKLMNPQRSUVW".contains(&b);
    let medio_ok = t[1..8].bytes().all(|b| b.is_ascii_digit());
    let bien = medio_ok && ((primera.is_ascii_digit() && ultima.is_ascii_alphabetic()) || forma(primera));
    if bien && control_nif(&t) {
        return dato(t, None);
    }
    // Prueba con las confusiones del OCR y se queda con una lectura si es la única que cuadra.
    let medio: Option<String> = t[1..8].chars().map(a_cifra).collect();
    if let Some(medio) = medio {
        let opciones = |c: char| {
            let mut v = vec![c];
            v.extend(a_cifra(c).filter(|&n| n != c));
            v.extend(match c {
                '8' => Some('B'),
                '5' => Some('S'),
                '2' => Some('Z'),
                '6' => Some('G'),
                '0' => Some('D'),
                _ => None,
            });
            v
        };
        let mut validos: Vec<String> = Vec::new();
        for a in opciones(primera as char) {
            for z in opciones(ultima as char) {
                let c = format!("{a}{medio}{z}");
                if (a.is_ascii_digit() || forma(a as u8)) && control_nif(&c) {
                    validos.push(c);
                }
            }
        }
        if let [unico] = &validos[..] {
            return dato(unico.clone(), Some(CORREGIDO));
        }
    }
    if bien { dato(t, Some(CONTROL)) } else { None }
}

fn control_iban(t: &str) -> bool {
    let girado = t[4..].bytes().chain(t[..4].bytes());
    girado.fold(0u32, |r, b| {
        let n = if b.is_ascii_digit() { u32::from(b - b'0') } else { u32::from(b - b'A') + 10 };
        (r * if n > 9 { 100 } else { 10 } + n) % 97
    }) == 1
}

fn iban(texto: &str) -> Option<Interpretado> {
    let mut t = compactar(texto)?;
    if t.starts_with("IBAN") {
        t.drain(..4);
    }
    let b = t.as_bytes();
    if !(15..=34).contains(&b.len()) || !b[..2].iter().all(u8::is_ascii_uppercase) {
        return None;
    }
    let espanol = b[..2] == *b"ES";
    if espanol && b.len() != 24 {
        return None;
    }
    let control_cifras = b[2..4].iter().all(u8::is_ascii_digit);
    if control_cifras && control_iban(&t) && (!espanol || b[4..].iter().all(u8::is_ascii_digit)) {
        return dato(t, None);
    }
    if !espanol {
        return None;
    }
    let cifras: String = t[2..].chars().map(a_cifra).collect::<Option<_>>()?;
    let arreglado = format!("ES{cifras}");
    if control_iban(&arreglado) { dato(arreglado, Some(CORREGIDO)) } else { dato(t, Some(CONTROL)) }
}

fn telefono(texto: &str) -> Option<Interpretado> {
    let texto = texto.trim_start_matches("Tel").trim_start_matches(['.', ':', ' ']);
    if !texto.chars().all(|c| c.is_ascii_digit() || " +-.()/".contains(c)) || !texto.ends_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    // «05/11/1998» y «1.054.760» también tienen solo cifras y signos.
    if fecha(texto).is_some() {
        return None;
    }
    let cifras: String = texto.chars().filter(char::is_ascii_digit).collect();
    let mas = texto.starts_with(['+', '(']) && texto.contains('+');
    let nacional = cifras.len() == 9 && cifras.starts_with(['6', '7', '8', '9']);
    if nacional {
        return dato(cifras, None);
    }
    if mas && (10..=15).contains(&cifras.len()) {
        return dato(format!("+{cifras}"), None);
    }
    // Teléfonos de otros países, sin prefijo.
    (7..=12).contains(&cifras.len()).then_some(Interpretado {
        valor: cifras,
        aviso: Some("no tiene la forma de un teléfono español"),
    })
}

fn correo(texto: &str) -> Option<Interpretado> {
    let junto: String = texto.split_whitespace().collect();
    let (usuario, dominio) = junto.split_once('@')?;
    let valido = |t: &str| {
        !t.is_empty() && !t.starts_with('.') && !t.ends_with('.') && t.chars().all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c))
    };
    let (_, final_) = dominio.rsplit_once('.')?;
    // Con espacios en medio solo se acepta si parten el correo, no si le siguen otras palabras.
    let partido = texto.split_whitespace().count() > 1;
    let palabras_sueltas = texto.split_whitespace().enumerate().any(|(i, p)| {
        let ultima = i + 1 == texto.split_whitespace().count();
        !p.contains(['@', '.']) && !(ultima && texto.split_whitespace().nth(i.saturating_sub(1)).is_some_and(|a| a.ends_with(['.', '@'])))
    });
    if !valido(usuario) || !valido(dominio) || final_.len() < 2 || !final_.bytes().all(|b| b.is_ascii_alphabetic()) || (partido && palabras_sueltas) {
        return None;
    }
    dato(junto.to_lowercase(), partido.then_some("el correo aparece partido"))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn valor(tipo: TipoCampo, texto: &str) -> (String, bool) {
        tipo.interpretar(texto).map_or((String::new(), false), |r| (r.valor, r.aviso.is_none()))
    }

    #[track_caller]
    fn comprobar(tipo: TipoCampo, casos: &[(&str, &str, bool)]) {
        for (texto, esperado, seguro) in casos {
            assert_eq!(valor(tipo, texto), (esperado.to_string(), *seguro), "{texto}");
        }
    }

    #[test]
    fn importes() {
        comprobar(TipoCampo::Importe, &[
            ("1.054,76 €", "1054.76", true),
            ("Total: 1.054,76 €", "1054.76", true),
            ("$ 1,054.76", "1054.76", true),
            ("12 500,00 EUR", "12500.00", true),
            ("1.054, 76€", "1054.76", true),
            ("-18,50", "-18.50", true),
            ("(18,50)", "-18.50", true),
            ("1.250.000", "1250000", true),
            ("1.250 €", "1250", true),
            ("0,50", "0.50", true),
            ("1,250", "1250", false),
            ("1.O54,7S €", "1054.75", false),
            ("a 30 días: 99,90 €", "99.90", true),
            ("18,50 € 222,00 €", "18.50", false),
            ("4.291.14 €", "4291.14", true),
            ("12.34.56", "", false),
            ("pendiente", "", false),
            ("Sol", "", false),
        ]);
        comprobar(TipoCampo::Numero, &[("12", "12", true), ("21 %", "21", true), ("1,250", "1.250", false)]);
    }

    #[test]
    fn fechas() {
        comprobar(TipoCampo::Fecha, &[
            ("Fecha de emisión: 14 de marzo de 2026", "2026-03-14", true),
            ("24 de julio de 2026", "2026-07-24", true),
            ("24 de jumio de 2026", "", false),
            ("05/11/1998", "1998-11-05", true),
            ("5-1-26", "2026-01-05", true),
            ("2026-03-14", "2026-03-14", true),
            ("14.03.2026.", "2026-03-14", true),
            ("14 mar 2026", "2026-03-14", true),
            ("14-MAR-2026", "2026-03-14", true),
            ("2 de septlembre\nde 2026", "2026-09-02", true),
            ("Marzo 14 de 2026", "2026-03-14", true),
            ("14 de marzo del 2.026", "2026-03-14", true),
            ("O5/11/1998", "1998-11-05", false),
            ("11/25/2020", "2020-11-25", false),
            ("31/02/2026", "", false),
            ("29/02/2024", "2024-02-29", true),
            ("1.054,76", "", false),
        ]);
    }

    #[test]
    fn documentos_y_cuentas() {
        comprobar(TipoCampo::Nif, &[
            ("NIF: B12345674", "B12345674", true),
            ("DNI 12.345.678-Z", "12345678Z", true),
            ("12345678 Z", "12345678Z", true),
            ("X1234567L", "X1234567L", true),
            ("ESB12345674", "B12345674", true),
            ("B12345675", "B12345675", false),
            ("1234S678Z", "12345678Z", false),
            ("123456782", "12345678Z", false),
            ("2026/0147", "", false),
        ]);
        comprobar(TipoCampo::Iban, &[
            ("IBAN ES91 2100 0418 4502 0005 1332", "ES9121000418450200051332", true),
            ("ES9121000418450200051332", "ES9121000418450200051332", true),
            ("ES91 21O0 0418 4502 0005 1332", "ES9121000418450200051332", false),
            ("ES91 2100 0418 4502 0005 1333", "ES9121000418450200051333", false),
        ]);
    }

    #[test]
    fn contacto() {
        comprobar(TipoCampo::Telefono, &[
            ("Teléfono: 600 000 000", "600000000", true),
            ("+34 910 00 00 00", "+34910000000", true),
            ("05/11/1998", "", false),
        ]);
        comprobar(TipoCampo::Correo, &[
            ("Correo: Ana.Perez@ejemplo.es", "ana.perez@ejemplo.es", true),
            ("ana@ejemplo. es", "ana@ejemplo.es", false),
            ("escriba a ana@ejemplo.es hoy", "ana@ejemplo.es", true),
        ]);
    }
}
