//! Exporta un [`Documento`](ce_modelo::Documento) a PDF con texto, Word y Excel.
//!
//! Escribe los archivos directamente: no hace falta tener Office.
//!
//! ```no_run
//! use ce_exportar::{ImagenesPdf, excel, pdf, word};
//! # use ce_modelo::Documento;
//! # use std::path::Path;
//! # fn ejemplo(doc: &Documento, lector: &ce_pdf::LectorPdf) -> Result<(), Box<dyn std::error::Error>> {
//! let original = Path::new("factura.pdf");
//! let imagenes = ImagenesPdf::abrir(lector, original, None)?;
//! pdf::exportar(doc, original, Path::new("con-texto.pdf"), &Default::default(), &imagenes)?;
//! word::exportar(doc, Path::new("factura.docx"), &Default::default(), &imagenes)?;
//! excel::exportar(doc, Path::new("factura.xlsx"), &Default::default())?;
//! # Ok(())
//! # }
//! ```

use std::path::{Path, PathBuf};
use std::{fs, io};

mod aspecto;
pub mod excel;
mod imagenes;
mod metricas;
pub mod pdf;
pub mod word;

pub use imagenes::{ErrorImagen, Imagenes, ImagenesPdf, SinImagenes};

/// Por debajo de esta confianza, una palabra se resalta si se pide.
pub(crate) const CONFIANZA_DUDOSA: f32 = 0.8;

#[derive(Debug, thiserror::Error)]
pub enum ErrorExportar {
    #[error("no se pudo guardar {}: {error}. Si está abierto en otro programa, ciérralo", ruta.display())]
    Guardar { ruta: PathBuf, error: io::Error },
    #[error("no se pudo leer {}: {error}", ruta.display())]
    Leer { ruta: PathBuf, error: io::Error },
    #[error("el PDF está protegido: hace falta la contraseña correcta")]
    Contrasena,
    #[error("no se pudo modificar el PDF: {0}")]
    Pdf(#[from] lopdf::Error),
    #[error("no se pudo obtener la imagen de la página {0}: {1}")]
    Imagen(u32, ErrorImagen),
    #[error("no se pudo abrir el documento original: {0}")]
    Original(#[from] ce_pdf::ErrorPdf),
    #[error("el documento no tiene tablas")]
    SinTablas,
    #[error("no se pudo crear el Excel: {0}")]
    Excel(#[from] rust_xlsxwriter::XlsxError),
    #[error("no se pudo crear el Word: {0}")]
    Word(#[from] zip::result::ZipError),
    #[error("no se pudo crear el archivo: {0}")]
    Escritura(#[from] io::Error),
}

/// Guarda el archivo entero o nada: un fallo a medias no estropea el que hubiera.
fn guardar(destino: &Path, datos: &[u8]) -> Result<(), ErrorExportar> {
    let error = |error| ErrorExportar::Guardar { ruta: destino.to_path_buf(), error };
    let mut nombre = destino.file_name().unwrap_or_default().to_os_string();
    nombre.push(".parte");
    let temporal = destino.with_file_name(nombre);
    fs::write(&temporal, datos).map_err(error)?;
    fs::rename(&temporal, destino).map_err(|e| {
        let _ = fs::remove_file(&temporal);
        error(e)
    })
}
