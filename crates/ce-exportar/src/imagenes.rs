use ce_estructura::imagen::enderezar;
use ce_modelo::{Pagina, Rect};
use ce_pdf::{ArchivoPdf, ErrorPdf, LectorPdf};
use image::{RgbImage, imageops};
use std::path::Path;

pub type ErrorImagen = Box<dyn std::error::Error + Send + Sync>;

/// De dónde salen las imágenes de las páginas.
pub trait Imagenes {
    /// Imagen de la página ya enderezada, a cualquier resolución.
    ///
    /// Con `None` se exporta sin imágenes.
    fn pagina(&self, pagina: &Pagina) -> Result<Option<RgbImage>, ErrorImagen>;
}

/// Exporta solo el texto.
pub struct SinImagenes;

impl Imagenes for SinImagenes {
    fn pagina(&self, _: &Pagina) -> Result<Option<RgbImage>, ErrorImagen> {
        Ok(None)
    }
}

/// Recorta una zona, dada en puntos, de la imagen de su página.
pub(crate) fn recortar(imagen: &RgbImage, pagina: &Pagina, zona: &Rect) -> Option<RgbImage> {
    let (w, h) = (imagen.width() as f32, imagen.height() as f32);
    let (fx, fy) = (w / pagina.ancho, h / pagina.alto);
    let (x0, y0) = ((zona.x * fx).clamp(0.0, w) as u32, (zona.y * fy).clamp(0.0, h) as u32);
    let (x1, y1) = ((zona.derecha() * fx).clamp(0.0, w) as u32, (zona.abajo() * fy).clamp(0.0, h) as u32);
    (x1 > x0 && y1 > y0).then(|| imageops::crop_imm(imagen, x0, y0, x1 - x0, y1 - y0).to_image())
}

/// Dibuja las páginas del PDF original.
pub struct ImagenesPdf<'a> {
    pdf: ArchivoPdf<'a>,
    ppp: f32,
}

impl<'a> ImagenesPdf<'a> {
    pub fn abrir(lector: &'a LectorPdf, ruta: impl AsRef<Path>, contrasena: Option<&str>) -> Result<Self, ErrorPdf> {
        Ok(Self { pdf: lector.abrir(ruta, contrasena)?, ppp: 200.0 })
    }

    /// Cambia la resolución, que es de 200 puntos por pulgada.
    pub fn con_resolucion(self, ppp: f32) -> Self {
        Self { ppp, ..self }
    }
}

impl Imagenes for ImagenesPdf<'_> {
    fn pagina(&self, pagina: &Pagina) -> Result<Option<RgbImage>, ErrorImagen> {
        let imagen = self.pdf.leer_pagina(pagina.numero, self.ppp, 4000)?.imagen;
        Ok(Some(enderezar(imagen, pagina.enderezado)))
    }
}
