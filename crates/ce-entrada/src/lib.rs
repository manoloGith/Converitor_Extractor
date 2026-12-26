//! Convierte imágenes y PostScript en PDF, para tratarlos igual que cualquier otro PDF.
//!
//! Todo se hace en memoria y sin programas externos. El tipo de archivo se
//! reconoce por su contenido, no por su nombre.
//!
//! ```no_run
//! # fn ejemplo() -> Result<(), Box<dyn std::error::Error>> {
//! // `None`: ya era un PDF, o no se reconoce y conviene abrirlo tal cual.
//! if let Some(pdf) = ce_entrada::a_pdf(&std::fs::read("escaneado.tif")?)? {
//!     std::fs::write("escaneado.pdf", pdf)?;
//! }
//! # Ok(()) }
//! ```

mod imagen;
mod pdf;
mod postscript;
mod tif;

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

pub const EXTENSIONES_IMAGEN: &[&str] = &["jpg", "jpeg", "jfif", "png", "tif", "tiff", "bmp", "gif", "webp"];
pub const EXTENSIONES_POSTSCRIPT: &[&str] = &["ps", "eps"];

/// Tope de memoria al descomprimir una imagen, por si el archivo es malicioso.
const MAXIMO: usize = 1 << 30;

#[derive(Debug, thiserror::Error)]
pub enum ErrorEntrada {
    #[error("no se pudo leer la imagen: {0}")]
    Imagen(String),
    #[error("las fotos HEIC y AVIF no se pueden abrir; guárdalas antes como JPG")]
    Heic,
    #[error("el archivo PostScript tiene un error: {0}")]
    PostScript(String),
    #[error("el archivo PostScript tarda demasiado en convertirse")]
    Tiempo,
    #[error("el archivo PostScript no tiene ninguna página")]
    SinPaginas,
    #[error("{0}")]
    Archivo(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Clase {
    Imagen(image::ImageFormat),
    Tiff,
    Heic,
    PostScript,
}

/// Todas las extensiones que se pueden abrir, empezando por `pdf`.
pub fn extensiones() -> impl Iterator<Item = &'static str> {
    ["pdf"].into_iter().chain(EXTENSIONES_IMAGEN.iter().copied()).chain(EXTENSIONES_POSTSCRIPT.iter().copied())
}

/// Si el nombre es de un PDF, una imagen o un PostScript.
pub fn admitido(ruta: &Path) -> bool {
    ruta.extension().is_some_and(|e| extensiones().any(|x| e.eq_ignore_ascii_case(x)))
}

fn clase(datos: &[u8]) -> Option<Clase> {
    use image::ImageFormat::{Bmp, Gif, Jpeg, Png, WebP};
    let caja = datos.get(4..12).unwrap_or_default();
    Some(match datos {
        [0xff, 0xd8, 0xff, ..] => Clase::Imagen(Jpeg),
        [0x89, b'P', b'N', b'G', ..] => Clase::Imagen(Png),
        [b'G', b'I', b'F', b'8', ..] => Clase::Imagen(Gif),
        [b'B', b'M', ..] => Clase::Imagen(Bmp),
        [b'R', b'I', b'F', b'F', ..] if datos.get(8..12) == Some(b"WEBP") => Clase::Imagen(WebP),
        [b'I', b'I', 42 | 43, 0, ..] | [b'M', b'M', 0, 42 | 43, ..] => Clase::Tiff,
        _ if [b"ftyphei", b"ftyphev", b"ftypmif", b"ftypavi"].iter().any(|m| caja.starts_with(*m)) => Clase::Heic,
        _ if postscript::es(datos) => Clase::PostScript,
        _ => return None,
    })
}

/// Convierte en PDF una imagen o un PostScript. Devuelve `None` si no es ninguna de las dos cosas.
pub fn a_pdf(datos: &[u8]) -> Result<Option<Vec<u8>>, ErrorEntrada> {
    Ok(Some(match clase(datos) {
        None => return Ok(None),
        Some(Clase::Imagen(formato)) => pdf::crear(vec![imagen::leer(datos, formato)?]),
        Some(Clase::Tiff) => pdf::crear(tif::leer(datos)?),
        Some(Clase::Heic) => return Err(ErrorEntrada::Heic),
        Some(Clase::PostScript) => postscript::convertir(datos)?,
    }))
}

struct Guardado {
    ruta: PathBuf,
    fecha: Option<SystemTime>,
    tamano: u64,
    pdf: Arc<[u8]>,
}

/// Como [`a_pdf`], con un archivo.
///
/// Recuerda el último convertido, porque el programa abre muchas veces seguidas
/// el mismo: para verlo, para leer una zona y para exportarlo.
pub fn abrir(ruta: &Path) -> Result<Option<Arc<[u8]>>, ErrorEntrada> {
    static ULTIMO: Mutex<Option<Guardado>> = Mutex::new(None);

    let mut archivo = File::open(ruta)?;
    let mut inicio = Vec::new();
    archivo.by_ref().take(postscript::CABECERA as u64).read_to_end(&mut inicio)?;
    // Un PDF puede ser enorme: no se lee entero para nada.
    if clase(&inicio).is_none() {
        return Ok(None);
    }
    let datos = archivo.metadata()?;
    let (fecha, tamano) = (datos.modified().ok(), datos.len());
    // Si dos hilos piden el mismo archivo, el segundo espera y aprovecha el trabajo del primero.
    let mut ultimo = ULTIMO.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(g) = &*ultimo
        && g.ruta == ruta
        && g.fecha == fecha
        && g.tamano == tamano
    {
        return Ok(Some(g.pdf.clone()));
    }
    // Antes de convertir otro se suelta el anterior, para no tener los dos en memoria.
    *ultimo = None;
    archivo.read_to_end(&mut inicio)?;
    let Some(pdf) = a_pdf(&inicio)? else { return Ok(None) };
    let pdf: Arc<[u8]> = pdf.into();
    *ultimo = Some(Guardado { ruta: ruta.to_path_buf(), fecha, tamano, pdf: pdf.clone() });
    Ok(Some(pdf))
}

#[cfg(test)]
mod pruebas;
