//! Hilo que dibuja páginas y miniaturas para verlas en pantalla.
//!
//! Va aparte del reconocimiento: se puede pasar de página mientras el OCR trabaja.

use ce_modelo::{Enderezado, Rect};
use ce_nucleo::estructura::imagen::enderezar;
use ce_nucleo::pdf::{ArchivoPdf, ErrorPdf, LectorPdf};
use image::RgbImage;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

/// Lado mayor de lo que se dibuja, en píxeles. Más allá se amplía la imagen.
const LADO_MAXIMO: f32 = 6000.0;
const ANCHO_MINIATURA: f32 = 150.0;
/// Píxeles por punto de los recortes: unos 200 puntos por pulgada.
const ESCALA_RECORTE: f32 = 2.8;

pub enum Peticion {
    Abrir { apertura: u64, ruta: PathBuf, contrasena: Option<String> },
    Miniatura { numero: u32, giro: Enderezado },
    /// `escala` son los píxeles de pantalla por punto.
    Pagina { numero: u32, giro: Enderezado, escala: f32 },
    /// Trozo de una página, con una palabra señalada, para el repaso.
    Recorte { numero: u32, giro: Enderezado, zona: Rect, palabra: Rect },
}

pub enum Vista {
    Abierto { apertura: u64, tamanos: Vec<(f32, f32)> },
    NoAbierto { apertura: u64, error: ErrorPdf },
    Miniatura { apertura: u64, numero: u32, imagen: RgbImage },
    Pagina { apertura: u64, numero: u32, imagen: RgbImage },
    Recorte { apertura: u64, imagen: RgbImage },
    Error { apertura: u64, error: String },
}

pub fn arrancar(avisar: impl Fn(Vista) + Send + 'static) -> Sender<Peticion> {
    let (emisor, receptor) = channel();
    std::thread::Builder::new()
        .name("visor".into())
        .spawn(move || trabajar(receptor, avisar))
        .expect("el sistema permite crear hilos");
    emisor
}

fn trabajar(receptor: Receiver<Peticion>, avisar: impl Fn(Vista)) {
    let mut lector: Option<LectorPdf> = None;
    let mut siguiente = receptor.recv().ok();
    // Cada vuelta es un documento; al abrir otro se cierra el anterior.
    while let Some(p) = siguiente.take() {
        let Peticion::Abrir { apertura, ruta, contrasena } = p else {
            siguiente = receptor.recv().ok();
            continue;
        };
        if lector.is_none() {
            match LectorPdf::nuevo(ce_nucleo::rutas::runtime()) {
                Ok(l) => lector = Some(l),
                Err(error) => {
                    avisar(Vista::NoAbierto { apertura, error });
                    siguiente = receptor.recv().ok();
                    continue;
                }
            }
        }
        let abierto = lector.as_ref().expect("se acaba de crear").abrir(&ruta, contrasena.as_deref()).and_then(|pdf| {
            let tamanos = (1..=pdf.numero_paginas()).map(|n| pdf.tamano(n).unwrap_or((595.0, 842.0))).collect();
            Ok((pdf, tamanos))
        });
        siguiente = match abierto {
            Ok((pdf, tamanos)) => {
                avisar(Vista::Abierto { apertura, tamanos });
                atender(&pdf, apertura, &receptor, &avisar)
            }
            Err(error) => {
                avisar(Vista::NoAbierto { apertura, error });
                receptor.recv().ok()
            }
        };
    }
}

/// Atiende un documento hasta que llega la petición de abrir otro.
fn atender(pdf: &ArchivoPdf, apertura: u64, receptor: &Receiver<Peticion>, avisar: &impl Fn(Vista)) -> Option<Peticion> {
    let mut pagina: Option<(u32, Enderezado, f32)> = None;
    let mut miniaturas: Vec<(u32, Enderezado)> = Vec::new();
    let mut recorte: Option<(u32, Enderezado, Rect, Rect)> = None;
    // El repaso va palabra a palabra por la misma página: se dibuja una sola vez.
    let mut ampliada: Option<(u32, Enderezado, RgbImage)> = None;
    loop {
        // Se recoge todo lo pendiente: de la página solo interesa la última petición.
        let mut nueva = if pagina.is_none() && recorte.is_none() && miniaturas.is_empty() { Some(receptor.recv().ok()?) } else { receptor.try_recv().ok() };
        while let Some(p) = nueva {
            match p {
                Peticion::Pagina { numero, giro, escala } => pagina = Some((numero, giro, escala)),
                Peticion::Miniatura { numero, giro } => {
                    miniaturas.retain(|m| m.0 != numero);
                    miniaturas.push((numero, giro));
                }
                Peticion::Recorte { numero, giro, zona, palabra } => recorte = Some((numero, giro, zona, palabra)),
                abrir => return Some(abrir),
            }
            nueva = receptor.try_recv().ok();
        }
        let resultado = if let Some((numero, giro, zona, palabra)) = recorte.take() {
            if ampliada.as_ref().is_none_or(|(n, g, _)| (*n, *g) != (numero, giro)) {
                // Primero se suelta la anterior, para no tener las dos en memoria.
                drop(ampliada.take());
                ampliada = dibujar(pdf, numero, giro, ESCALA_RECORTE).ok().map(|i| (numero, giro, i));
            }
            let Some((_, _, hoja)) = &ampliada else { continue };
            Ok(Vista::Recorte { apertura, imagen: recortar(hoja, zona, palabra) })
        } else if let Some((numero, giro, escala)) = pagina.take() {
            dibujar(pdf, numero, giro, escala).map(|imagen| Vista::Pagina { apertura, numero, imagen })
        } else if let Some((numero, giro)) = miniaturas.pop() {
            // Primero las últimas pedidas, que son las que se están viendo.
            let ancho = pdf.tamano(numero).map_or(595.0, |t| t.0.max(1.0));
            dibujar(pdf, numero, giro, ANCHO_MINIATURA / ancho).map(|imagen| Vista::Miniatura { apertura, numero, imagen })
        } else {
            continue;
        };
        avisar(resultado.unwrap_or_else(|e| Vista::Error { apertura, error: e.to_string() }));
    }
}

fn dibujar(pdf: &ArchivoPdf, numero: u32, giro: Enderezado, escala: f32) -> Result<RgbImage, ErrorPdf> {
    let (ancho, alto) = pdf.tamano(numero)?;
    let escala = escala.min(LADO_MAXIMO / ancho.max(alto)).max(0.02);
    Ok(enderezar(pdf.dibujar(numero, escala)?, giro))
}

fn recortar(hoja: &RgbImage, zona: Rect, palabra: Rect) -> RgbImage {
    let (ancho, alto) = hoja.dimensions();
    let (zona, palabra) = (zona.escalar(ESCALA_RECORTE), palabra.escalar(ESCALA_RECORTE).ampliar(4.0));
    let (x, y) = ((zona.x.max(0.0) as u32).min(ancho - 1), (zona.y.max(0.0) as u32).min(alto - 1));
    let (w, h) = ((zona.ancho as u32).clamp(1, ancho - x), (zona.alto as u32).clamp(1, alto - y));
    let mut trozo = image::imageops::crop_imm(hoja, x, y, w, h).to_image();
    let (px, py) = (palabra.x - x as f32, palabra.y - y as f32);
    for (i, j, p) in trozo.enumerate_pixels_mut() {
        let (i, j) = (i as f32, j as f32);
        let fuera = Rect { x: px, y: py, ..palabra };
        if fuera.contiene((i, j)) && !fuera.ampliar(-3.0).contiene((i, j)) {
            *p = image::Rgb([224, 130, 0]);
        }
    }
    trozo
}
