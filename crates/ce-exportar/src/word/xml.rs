//! Piezas de WordprocessingML.

use ce_modelo::Estilo;

/// Texto apto para XML: sin los caracteres de control que no admite.
pub fn escapar(texto: &str) -> String {
    let mut s = String::with_capacity(texto.len());
    for c in texto.chars() {
        match c {
            '&' => s.push_str("&amp;"),
            '<' => s.push_str("&lt;"),
            '>' => s.push_str("&gt;"),
            '"' => s.push_str("&quot;"),
            '\t' | '\n' => s.push(' '),
            '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {}
            c => s.push(c),
        }
    }
    s
}

/// Puntos a vigésimas de punto, la unidad de Word.
pub fn vigesimas(puntos: f32) -> i32 {
    (puntos * 20.0).round() as i32
}

/// Puntos a la unidad de los dibujos.
pub fn emu(puntos: f32) -> i64 {
    (f64::from(puntos) * 12700.0).round() as i64
}

/// Aspecto de un trozo de texto.
#[derive(Clone, PartialEq, Default)]
pub struct Letra {
    pub estilo: Option<Estilo>,
    pub subrayada: bool,
    pub dudosa: bool,
    /// Espacio añadido entre letras, en puntos.
    pub separacion: f32,
    /// Porcentaje de anchura de las letras. Cero si es la normal.
    pub escala: u16,
}

impl Letra {
    pub fn propiedades(&self) -> String {
        let mut s = String::from("<w:rPr>");
        if let Some(e) = &self.estilo {
            let fuente = escapar(&e.fuente);
            s += &format!("<w:rFonts w:ascii=\"{fuente}\" w:hAnsi=\"{fuente}\" w:cs=\"{fuente}\"/>");
            // Se escribe también el «no» porque un título ya es negrita por su estilo.
            s += if e.negrita { "<w:b/>" } else { "<w:b w:val=\"0\"/>" };
            if e.cursiva {
                s += "<w:i/>";
            }
            s += &format!("<w:color w:val=\"{}\"/>", escapar(e.color.trim_start_matches('#')));
        }
        if self.separacion.abs() >= 0.025 {
            s += &format!("<w:spacing w:val=\"{}\"/>", vigesimas(self.separacion));
        }
        if self.escala != 0 {
            s += &format!("<w:w w:val=\"{}\"/>", self.escala);
        }
        if let Some(e) = &self.estilo {
            let medios = ((e.tamano * 2.0).round() as i32).max(2);
            s += &format!("<w:sz w:val=\"{medios}\"/><w:szCs w:val=\"{medios}\"/>");
        }
        if self.dudosa {
            s += "<w:highlight w:val=\"yellow\"/>";
        }
        if self.subrayada {
            s += "<w:u w:val=\"single\"/>";
        }
        s + "</w:rPr>"
    }
}

/// Fragmentos de texto que se van juntando mientras no cambie la letra.
#[derive(Default)]
pub struct Texto {
    xml: String,
    letra: Letra,
    pendiente: String,
}

impl Texto {
    pub fn anadir(&mut self, texto: &str, letra: &Letra) {
        if *letra != self.letra {
            self.cerrar();
            self.letra = letra.clone();
        }
        self.pendiente += texto;
    }

    /// Añade una marca, como un salto de línea o un tabulador.
    pub fn marca(&mut self, marca: &str) {
        self.cerrar();
        self.xml += &format!("<w:r>{}{marca}</w:r>", self.letra.propiedades());
    }

    fn cerrar(&mut self) {
        if !self.pendiente.is_empty() {
            let texto = escapar(&std::mem::take(&mut self.pendiente));
            self.xml += &format!("<w:r>{}<w:t xml:space=\"preserve\">{texto}</w:t></w:r>", self.letra.propiedades());
        }
    }

    pub fn terminar(mut self) -> String {
        self.cerrar();
        self.xml
    }
}

/// Párrafo vacío de una altura exacta. Word obliga a poner uno entre dos tablas.
pub fn hueco(alto: f32, contenido: &str) -> String {
    let alto = vigesimas(alto).max(1);
    format!(
        "<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"{alto}\" w:lineRule=\"exact\"/>\
         <w:rPr><w:sz w:val=\"2\"/></w:rPr></w:pPr>{contenido}</w:p>"
    )
}
