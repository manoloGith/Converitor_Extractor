//! Modo continuo: el texto seguido, sin las páginas del original.

use super::numeracion::Marca;
use super::paquete::Sitio;
use super::parrafo::Region;
use super::xml::{Letra, Texto, vigesimas};
use super::{Creador, estilo};
use crate::aspecto::{PaginaVista, es_dibujo};
use ce_modelo::{Alineacion, Bloque, Linea, Rect, TipoBloque, tramos_parrafo};

const MARGEN: f32 = 57.0;

/// Texto sin cifras, para reconocer encabezados que solo cambian en el número.
fn sin_cifras(b: &Bloque) -> String {
    b.texto().chars().filter(|c| !c.is_ascii_digit()).collect::<String>().to_lowercase()
}

/// Un color `#rrggbb` que apenas se lee sobre el papel.
fn es_claro(color: &str) -> bool {
    let parte = |i: usize| color.get(i..i + 2).and_then(|c| u8::from_str_radix(c, 16).ok()).map_or(0.0, f32::from);
    0.3 * parte(1) + 0.59 * parte(3) + 0.11 * parte(5) > 190.0
}

impl Creador<'_> {
    pub fn continuo(&mut self, vistas: &[PaginaVista]) -> String {
        let (ancho, alto) = vistas.first().map_or((595.0, 842.0), |v| (v.pagina.ancho, v.pagina.alto));
        let margen = MARGEN.min(0.12 * ancho);
        let util = ancho - 2.0 * margen;

        // Encabezados y pies que se repiten; los demás son texto de su página.
        let marginales = || vistas.iter().flat_map(|v| v.pagina.bloques.iter().map(move |b| (v, b))).filter(|(_, b)| b.tipo.es_marginal());
        let comun = |b: &Bloque| {
            b.tipo == TipoBloque::NumeroPagina || {
                let clave = sin_cifras(b);
                marginales().filter(|(_, o)| sin_cifras(o) == clave).count() * 2 >= vistas.len().max(3)
            }
        };
        let mut referencias = String::new();
        for pie in [false, true] {
            let mut puestos: Vec<String> = Vec::new();
            let mut contenido = String::new();
            for (v, b) in marginales().filter(|(_, b)| comun(b)) {
                let clave = if b.tipo == TipoBloque::NumeroPagina { String::new() } else { sin_cifras(b) };
                if (b.caja.y > v.pagina.alto / 2.0) != pie || puestos.contains(&clave) {
                    continue;
                }
                contenido += &if clave.is_empty() {
                    "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r>\
                     <w:r><w:instrText xml:space=\"preserve\"> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>\
                     <w:r><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r></w:p>".to_string()
                } else {
                    self.parrafo_libre(v, &b.lineas, &estilo(b), b.alineacion, 0.0, true)
                };
                puestos.push(clave);
            }
            if !contenido.is_empty() {
                referencias += &self.paquete.marginal(contenido, pie);
            }
        }

        let mut s = String::new();
        // Si el último párrafo quedó a medias al acabar la página.
        let mut a_medias = false;
        for v in vistas {
            let mut primero = true;
            for (i, b) in v.pagina.bloques.iter().enumerate() {
                if b.tipo.es_marginal() && comun(b) {
                    continue;
                }
                let empieza_en_minuscula =
                    b.palabras().next().is_some_and(|p| p.texto.starts_with(char::is_lowercase)) && b.tipo == TipoBloque::Parrafo;
                let xml = self.bloque_libre(v, i, b, util);
                if primero && a_medias && empieza_en_minuscula && s.ends_with("</w:p>") && let Some(fin) = xml.find("</w:pPr>") {
                    s.truncate(s.len() - "</w:p>".len());
                    s += "<w:r><w:t xml:space=\"preserve\"> </w:t></w:r>";
                    s += &xml[fin + "</w:pPr>".len()..];
                } else {
                    s += &xml;
                }
                primero = false;
                if !b.tipo.es_marginal() && b.tipo != TipoBloque::NotaPie {
                    a_medias = b.tipo == TipoBloque::Parrafo && !b.texto().ends_with(['.', ':', ';', '!', '?', '»', '"', ')']);
                }
            }
        }
        if !s.ends_with("</w:p>") {
            s += "<w:p/>";
        }
        let orientacion = if ancho > alto { " w:orient=\"landscape\"" } else { "" };
        let m = vigesimas(margen);
        s + &format!(
            "<w:sectPr>{referencias}<w:pgSz w:w=\"{}\" w:h=\"{}\"{orientacion}/><w:pgMar w:top=\"{m}\" w:right=\"{m}\" w:bottom=\"{m}\" \
             w:left=\"{m}\" w:header=\"{}\" w:footer=\"{}\" w:gutter=\"0\"/></w:sectPr>",
            vigesimas(ancho), vigesimas(alto), m / 2, m / 2
        )
    }

    fn bloque_libre(&mut self, v: &PaginaVista, i: usize, b: &Bloque, util: f32) -> String {
        if let Some(t) = &b.tabla {
            let total: f32 = t.anchos.iter().sum();
            let escala = if total > util || total > 0.8 * v.pagina.ancho { util / total.max(1.0) } else { 1.0 };
            let region = Region { x: 0.0, ancho: util };
            return self.tabla(v, i, t, region, Some(escala)) + "<w:p><w:pPr><w:spacing w:after=\"60\"/></w:pPr></w:p>";
        }
        if es_dibujo(b) {
            let Some(recorte) = &v.recortes[i] else {
                // Sin imagen queda al menos su texto.
                return if b.lineas.is_empty() { String::new() } else { self.parrafo_libre(v, &b.lineas, "", b.alineacion, 6.0, true) };
            };
            let f = (util / b.caja.ancho).min(1.0);
            let caja = Rect { ancho: b.caja.ancho * f, alto: b.caja.alto * f, ..b.caja };
            let dibujo = self.paquete.imagen(recorte, &caja, &b.texto(), Sitio::EnLinea);
            return format!("<w:p><w:pPr><w:spacing w:before=\"120\" w:after=\"120\"/><w:jc w:val=\"center\"/></w:pPr>{dibujo}</w:p>");
        }
        if b.tipo == TipoBloque::Lista {
            return b.elementos_lista().iter().map(|e| self.elemento_libre(v, e)).collect();
        }
        self.parrafo_libre(v, &b.lineas, &estilo(b), b.alineacion, 0.55 * self.tamano, true)
    }

    fn elemento_libre(&mut self, v: &PaginaVista, lineas: &[Linea]) -> String {
        let marca = lineas[0].palabras.first().filter(|_| lineas[0].palabras.len() > 1).and_then(|p| Marca::leer(&p.texto));
        let Some(marca) = marca else { return self.parrafo_libre(v, lineas, "Lista", Alineacion::Izquierda, 3.0, true) };
        let lista = self.paquete.numeracion.lista(&marca);
        let mut propias = lineas.to_vec();
        propias[0].palabras.remove(0);
        let xml = self.parrafo_libre(v, &propias, "Lista", Alineacion::Izquierda, 3.0, true);
        let numero = format!("<w:pStyle w:val=\"Lista\"/><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"{lista}\"/></w:numPr>");
        xml.replacen("<w:pStyle w:val=\"Lista\"/>", &numero, 1)
    }

    /// Párrafo que Word reparte a su manera.
    ///
    /// `sobre_papel` indica que no lleva fondo: la letra muy clara se escribe en negro.
    pub fn parrafo_libre(&self, v: &PaginaVista, lineas: &[Linea], estilo: &str, alineacion: Alineacion, despues: f32, sobre_papel: bool) -> String {
        let mut s = String::from("<w:p><w:pPr>");
        if !estilo.is_empty() {
            s += &format!("<w:pStyle w:val=\"{estilo}\"/>");
        }
        let jc = match alineacion {
            Alineacion::Izquierda => "left",
            Alineacion::Centro => "center",
            Alineacion::Derecha => "right",
            Alineacion::Justificado => "both",
        };
        s += &format!("<w:spacing w:before=\"0\" w:after=\"{}\"/><w:jc w:val=\"{jc}\"/></w:pPr>", vigesimas(despues));
        let mut texto = Texto::default();
        for t in tramos_parrafo(lineas) {
            let mut letra = self.letra(v, t.palabra);
            if let Some(e) = letra.estilo.as_mut().filter(|e| sobre_papel && es_claro(&e.color)) {
                e.color = "#000000".into();
            }
            match t.separador {
                Some('\n') => texto.marca("<w:br/>"),
                Some(_) => texto.anadir(" ", &Letra { subrayada: false, ..letra.clone() }),
                None => {}
            }
            texto.anadir(t.texto, &letra);
        }
        s + &texto.terminar() + "</w:p>"
    }
}
