//! PDF con el texto reconocido, para buscar y copiar.

mod archivo;
mod capa;
mod contenido;
mod original;

use crate::{ErrorExportar, Imagenes, guardar};
use ce_modelo::Documento;
use std::path::Path;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ModoPdf {
    /// El PDF original tal cual, con el texto reconocido añadido de forma
    /// invisible. Conserva todas sus páginas, también las que no se analizaron.
    #[default]
    Original,
    /// PDF/A-2u, para archivar. Lleva solo las páginas analizadas, convertidas en
    /// imagen y enderezadas, con el texto debajo.
    PdfA,
}

#[derive(Debug, Clone, Default)]
pub struct OpcionesPdf {
    pub modo: ModoPdf,
    /// Contraseña del PDF original, si la tiene.
    pub contrasena: Option<String>,
}

/// Crea un PDF con el texto reconocido y devuelve avisos para la persona.
///
/// `imagenes` solo se usa en [`ModoPdf::PdfA`].
pub fn exportar(
    doc: &Documento,
    original: &Path,
    destino: &Path,
    opciones: &OpcionesPdf,
    imagenes: &dyn Imagenes,
) -> Result<Vec<String>, ErrorExportar> {
    let (mut pdf, avisos) = match opciones.modo {
        ModoPdf::Original => original::crear(doc, original, opciones.contrasena.as_deref())?,
        ModoPdf::PdfA => archivo::crear(doc, imagenes)?,
    };
    let mut datos = Vec::new();
    let compacto = lopdf::SaveOptions { use_object_streams: true, use_xref_streams: true, ..Default::default() };
    pdf.save_with_options(&mut datos, compacto)?;
    guardar(destino, &datos)?;
    Ok(avisos)
}
