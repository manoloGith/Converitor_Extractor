//! Busca datos comunes sin plantilla, para proponerlos como campos.

use crate::TipoCampo;
use crate::plantilla::sugerir;
use crate::texto::{Ficha, clave, fichas, renglones, se_parecen};
use ce_modelo::{Documento, Rect};

/// Dato encontrado, con el recuadro que lo contiene.
#[derive(Debug, Clone, PartialEq)]
pub struct Hallazgo {
    pub nombre: String,
    pub tipo: TipoCampo,
    pub texto: String,
    pub valor: String,
    pub pagina: u32,
    pub caja: Rect,
}

impl Hallazgo {
    /// Lo convierte en un campo listo para una plantilla.
    pub fn a_campo(&self) -> crate::Campo {
        crate::Campo::nuevo(&self.nombre, self.tipo, self.pagina, self.caja.ampliar(1.0))
    }
}

/// Encuentra fechas, NIF, IBAN, teléfonos, correos, totales y números de factura o expediente. Los que no se pueden validar no se incluyen.
pub fn buscar_habituales(doc: &Documento) -> Vec<Hallazgo> {
    use TipoCampo::*;
    let mut salida = Vec::new();
    for p in &doc.paginas {
        let fichas = fichas(p);
        for fila in renglones(&fichas) {
            let mut i = 0;
            while i < fila.len() {
                let hallado = [Correo, Iban, Nif, Fecha, Telefono, Importe].into_iter().find_map(|tipo| {
                    (1..=tipo.palabras().min(fila.len() - i)).rev().find_map(|n| {
                        let v = &fila[i..i + n];
                        if v.windows(2).any(|w| w[1].caja.x - w[0].caja.derecha() > w[0].caja.alto) {
                            return None;
                        }
                        let texto = v.iter().map(|f| f.texto.as_str()).collect::<Vec<_>>().join(" ");
                        let r = tipo.exacto(&texto).filter(|r| r.aviso.is_none())?;
                        let decimales = r.valor.rsplit_once('.').is_some_and(|(_, d)| d.len() == 2);
                        (tipo != Importe || decimales).then_some((n, tipo, texto, r.valor))
                    })
                });
                let hallado = hallado.or_else(|| numero_de_documento(&fila, i));
                let Some((n, tipo, texto, valor)) = hallado else {
                    i += 1;
                    continue;
                };
                if let Some(caja) = Rect::envolver(fila[i..i + n].iter().map(|f| &f.caja)) {
                    let campo = sugerir(doc, p.numero, caja.ampliar(1.0));
                    // En una tabla hay muchos importes: solo interesan los que resumen el documento.
                    let resumen = |c: &str| ["total", "base", "iva", "cuota", "saldo", "neto", "liquido", "pagar"].iter().any(|r| c.contains(r));
                    if tipo == Importe && !resumen(&clave(&campo.nombre)) {
                        i += n;
                        continue;
                    }
                    let nombre = if campo.etiqueta.is_some() { campo.nombre } else { tipo.nombre().into() };
                    salida.push(Hallazgo { nombre, tipo, texto, valor, pagina: p.numero, caja });
                }
                i += n;
            }
        }
    }
    salida
}

/// «Factura Nº 2026/0147»: lo que sigue a «Nº» si lleva cifras.
fn numero_de_documento(fila: &[&Ficha], i: usize) -> Option<(usize, TipoCampo, String, String)> {
    let texto = fila[i].texto.trim_end_matches(['.', ',', ';']);
    let cifras = texto.chars().filter(char::is_ascii_digit).count();
    if cifras < 2 || cifras * 2 < clave(texto).chars().count() {
        return None;
    }
    let numero = |c: &str| ["no", "num", "numero", "n"].contains(&c);
    let documento = |c: &str| ["factura", "expediente", "albaran", "pedido", "poliza", "contrato", "folio", "recibo"].iter().any(|d| se_parecen(c, d));
    let antes: Vec<&str> = fila[i.saturating_sub(4)..i].iter().rev().map(|f| f.clave.as_str()).filter(|c| !c.is_empty()).collect();
    let vale = match &antes[..] {
        [a, ..] if documento(a) => true,
        [a, resto @ ..] if numero(a) => resto.iter().take(2).any(|c| documento(c)),
        _ => false,
    };
    vale.then(|| (1, TipoCampo::Texto, texto.to_string(), texto.to_string()))
}
