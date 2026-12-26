//! Exportación a Word, Excel y PDF.

use crate::Resultado;
use ce_exportar::{ErrorExportar, ImagenesPdf, excel, pdf, word};
use ce_modelo::Documento;
use ce_pdf::LectorPdf;
use clap::{Args, ValueEnum};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Formato {
    /// Word lo más parecido posible al original
    Word,
    /// Word con el texto seguido, para reescribirlo
    WordContinuo,
    /// Una hoja de Excel por tabla
    Excel,
    /// El mismo PDF con el texto reconocido, para buscar y copiar
    Pdf,
    /// PDF/A para archivar
    Pdfa,
}

impl Formato {
    fn terminacion(self) -> &'static str {
        match self {
            Self::Word => ".docx",
            Self::WordContinuo => "-continuo.docx",
            Self::Excel => ".xlsx",
            Self::Pdf => "-con-texto.pdf",
            Self::Pdfa => "-pdfa.pdf",
        }
    }
}

#[derive(Args)]
pub struct Exportar {
    /// El `documento.json` que creó `analizar`
    json: PathBuf,
    /// El PDF, la imagen o el PostScript del que salió
    pdf: PathBuf,
    /// Formatos, separados por comas
    #[arg(short, long, value_enum, value_delimiter = ',', default_value = "word")]
    formato: Vec<Formato>,
    /// Carpeta de salida [por defecto: la del JSON]
    #[arg(short, long)]
    salida: Option<PathBuf>,
    #[arg(long)]
    contrasena: Option<String>,
    /// Marca en amarillo, en Word y Excel, lo que el OCR leyó con dudas
    #[arg(long)]
    resaltar_dudas: bool,
}

pub fn exportar(runtime: &Path, e: Exportar) -> Resultado {
    let doc = Documento::cargar(&e.json)?;
    let carpeta = e.salida.unwrap_or_else(|| e.json.parent().unwrap_or(Path::new("")).to_path_buf());
    if !carpeta.as_os_str().is_empty() {
        std::fs::create_dir_all(&carpeta)?;
    }
    let base = carpeta.join(e.pdf.file_stem().ok_or("el documento no tiene nombre")?);
    escribir(runtime, &doc, &e.pdf, e.contrasena, &e.formato, &base, e.resaltar_dudas)
}

pub fn variantes(runtime: &Path, json: &Path, original: &Path, salida: &Path) -> Resultado {
    std::fs::create_dir_all(salida)?;
    let lector = LectorPdf::nuevo(runtime)?;
    let imagenes = ImagenesPdf::abrir(&lector, original, None)?;
    Ok(word::variantes(&Documento::cargar(json)?, salida, &imagenes)?)
}

/// Crea un archivo por formato: `base` más la terminación de cada uno.
pub fn escribir(
    runtime: &Path,
    doc: &Documento,
    original: &Path,
    contrasena: Option<String>,
    formatos: &[Formato],
    base: &Path,
    resaltar_dudosas: bool,
) -> Resultado {
    let lector = LectorPdf::nuevo(runtime)?;
    let imagenes = ImagenesPdf::abrir(&lector, original, contrasena.as_deref())?;
    for &formato in formatos {
        let mut nombre = base.as_os_str().to_os_string();
        nombre.push(formato.terminacion());
        let destino = PathBuf::from(nombre);
        let avisos = match formato {
            Formato::Word | Formato::WordContinuo => {
                let modo = if formato == Formato::Word { word::ModoWord::Parecido } else { word::ModoWord::Continuo };
                word::exportar(doc, &destino, &word::OpcionesWord { modo, resaltar_dudosas }, &imagenes)?
            }
            Formato::Excel => match excel::exportar(doc, &destino, &excel::OpcionesExcel { resaltar_dudosas }) {
                Ok(_) => Vec::new(),
                Err(ErrorExportar::SinTablas) => {
                    println!("El documento no tiene tablas: no se crea el Excel.");
                    continue;
                }
                Err(e) => return Err(e.into()),
            },
            Formato::Pdf | Formato::Pdfa => {
                let modo = if formato == Formato::Pdf { pdf::ModoPdf::Original } else { pdf::ModoPdf::PdfA };
                let opciones = pdf::OpcionesPdf { modo, contrasena: contrasena.clone() };
                pdf::exportar(doc, original, &destino, &opciones, &imagenes)?
            }
        };
        println!("Creado {}", destino.display());
        avisos.iter().for_each(|a| println!("  Aviso: {a}"));
    }
    Ok(())
}
