//! Listas con viñetas y números de verdad.

use super::xml::escapar;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Formato {
    Vineta(char),
    Decimal,
    Letra,
    Romano,
}

/// Marca de un elemento de lista: `•`, `3.`, `b)`, `IV.-`.
#[derive(Clone, PartialEq, Debug)]
pub struct Marca {
    formato: Formato,
    antes: &'static str,
    despues: String,
    valor: u32,
}

impl Marca {
    /// `None` si la palabra no es solo una marca, como en «-Uno».
    pub fn leer(palabra: &str) -> Option<Self> {
        let mut letras = palabra.chars();
        if let (Some(c), None) = (letras.next(), letras.next()) {
            let vineta = !c.is_alphanumeric() && ce_modelo::es_marca_lista(palabra);
            return vineta.then(|| Self { formato: Formato::Vineta(c), antes: "", despues: String::new(), valor: 0 });
        }
        if !ce_modelo::es_marca_lista(palabra) {
            return None;
        }
        let (antes, resto) = palabra.strip_prefix('(').map_or(("", palabra), |r| ("(", r));
        let fin = resto.find(|c: char| !c.is_ascii_alphanumeric())?;
        let (numero, despues) = resto.split_at(fin);
        let (formato, valor) = if let Ok(n) = numero.parse() {
            (Formato::Decimal, n)
        } else if let [letra @ b'a'..=b'z'] = numero.as_bytes() {
            (Formato::Letra, u32::from(letra - b'a') + 1)
        } else {
            (Formato::Romano, romano(numero)?)
        };
        // Word no sabe escribir un número distinto del que leyó el OCR, como «01.».
        let fiel = formato != Formato::Decimal || numero == valor.to_string();
        fiel.then(|| Self { formato, antes, despues: despues.into(), valor })
    }

    fn misma_clase(&self, o: &Self) -> bool {
        (self.formato, self.antes, &self.despues) == (o.formato, o.antes, &o.despues)
    }
}

/// Valor de un número romano bien escrito.
fn romano(texto: &str) -> Option<u32> {
    (1..40).find(|&n| a_romano(n) == texto)
}

fn a_romano(mut n: u32) -> String {
    let mut s = String::new();
    for (valor, letras) in [(10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")] {
        while n >= valor {
            s += letras;
            n -= valor;
        }
    }
    s
}

#[derive(Default)]
pub struct Numeracion {
    /// Cada lista con su primera marca y el último número usado.
    listas: Vec<(Marca, u32)>,
}

impl Numeracion {
    /// Identificador de la lista a la que pertenece una marca.
    ///
    /// Sigue la última lista igual si el número es el siguiente. Si no, empieza
    /// otra en ese número: así Word muestra siempre el del original.
    pub fn lista(&mut self, marca: &Marca) -> usize {
        let igual = self.listas.iter().rposition(|(m, _)| m.misma_clase(marca));
        if let Some(i) = igual
            && (matches!(marca.formato, Formato::Vineta(_)) || self.listas[i].1 + 1 == marca.valor)
        {
            self.listas[i].1 = marca.valor;
            return i + 1;
        }
        self.listas.push((marca.clone(), marca.valor));
        self.listas.len()
    }

    pub fn a_xml(&self, espacios: &str) -> String {
        let mut s = format!("<w:numbering {espacios}>");
        for (i, (m, _)) in self.listas.iter().enumerate() {
            let (formato, texto) = match m.formato {
                Formato::Vineta(c) => ("bullet", c.to_string()),
                Formato::Decimal => ("decimal", format!("{}%1{}", m.antes, m.despues)),
                Formato::Letra => ("lowerLetter", format!("{}%1{}", m.antes, m.despues)),
                Formato::Romano => ("upperRoman", format!("{}%1{}", m.antes, m.despues)),
            };
            s += &format!(
                "<w:abstractNum w:abstractNumId=\"{i}\"><w:multiLevelType w:val=\"singleLevel\"/><w:lvl w:ilvl=\"0\">\
                 <w:start w:val=\"{}\"/><w:numFmt w:val=\"{formato}\"/><w:lvlText w:val=\"{}\"/><w:lvlJc w:val=\"left\"/>\
                 <w:pPr><w:ind w:left=\"567\" w:hanging=\"283\"/></w:pPr></w:lvl></w:abstractNum>",
                m.valor, escapar(&texto)
            );
        }
        for i in 0..self.listas.len() {
            s += &format!("<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"{i}\"/></w:num>", i + 1);
        }
        s + "</w:numbering>"
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn lee_las_marcas() {
        let m = |t: &str| Marca::leer(t).map(|m| (m.formato, m.antes, m.despues, m.valor));
        assert_eq!(m("•"), Some((Formato::Vineta('•'), "", String::new(), 0)));
        assert_eq!(m("12."), Some((Formato::Decimal, "", ".".into(), 12)));
        assert_eq!(m("(b)"), Some((Formato::Letra, "(", ")".into(), 2)));
        assert_eq!(m("IV.-"), Some((Formato::Romano, "", ".-".into(), 4)));
        for t in ["-Uno", "01.", "IIV.", "pan", ""] {
            assert_eq!(m(t), None, "{t}");
        }
    }

    #[test]
    fn conserva_los_numeros_del_original() {
        let mut n = Numeracion::default();
        let listas: Vec<usize> =
            ["1.", "2.", "a)", "b)", "3.", "7.", "1."].iter().map(|t| n.lista(&Marca::leer(t).unwrap())).collect();
        assert_eq!(listas, [1, 1, 2, 2, 1, 3, 4]);
    }
}
