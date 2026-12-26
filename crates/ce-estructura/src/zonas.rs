use ce_modelo::Rect;
use ce_ocr::{ErrorOcr, error_carga, error_modelo, exigir, sesion};
use image::RgbImage;
use oar_ocr::predictors::{LayoutDetectionConfig, LayoutDetectionPredictor};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TipoZona {
    TituloPrincipal,
    Titulo,
    Texto,
    Tabla,
    Imagen,
    Leyenda,
    Encabezado,
    Pie,
    NumeroPagina,
    NotaPie,
    Formula,
    Sello,
}

/// Zona de la página con un solo tipo de contenido.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Zona {
    pub tipo: TipoZona,
    pub caja: Rect,
    pub confianza: f32,
}

/// Detector de zonas. Las cajas que devuelve van en píxeles.
pub trait DetectorZonas: Send + Sync {
    fn detectar(&self, imagen: &RgbImage) -> Result<Vec<Zona>, ErrorOcr>;
}

/// No detecta nada: la estructura sale solo de la geometría del texto.
pub struct SinDetector;

impl DetectorZonas for SinDetector {
    fn detectar(&self, _: &RgbImage) -> Result<Vec<Zona>, ErrorOcr> {
        Ok(Vec::new())
    }
}

/// Detector con los modelos PP-DocLayout.
pub struct DetectorDocLayout {
    modelo: LayoutDetectionPredictor,
}

impl DetectorDocLayout {
    /// PP-DocLayoutV4: el más fiable (131 MB).
    pub fn preciso(carpeta: &Path, hilos: usize) -> Result<Self, ErrorOcr> {
        Self::cargar(carpeta, "pp-doclayoutv4", LayoutDetectionConfig::with_pp_doclayoutv4_defaults(), hilos)
    }

    /// PP-DocLayout-S: 5 MB, para equipos modestos.
    pub fn ligero(carpeta: &Path, hilos: usize) -> Result<Self, ErrorOcr> {
        let config = LayoutDetectionConfig { score_threshold: 0.4, ..LayoutDetectionConfig::with_pp_structurev3_defaults() };
        Self::cargar(carpeta, "pp-doclayout-s", config, hilos)
    }

    fn cargar(carpeta: &Path, nombre: &str, config: LayoutDetectionConfig, hilos: usize) -> Result<Self, ErrorOcr> {
        let modelo = LayoutDetectionPredictor::builder()
            .model_name(nombre)
            .with_config(config)
            .with_ort_config(sesion(hilos))
            .build(exigir(carpeta.join(format!("{nombre}.onnx")))?)
            .map_err(error_carga)?;
        Ok(Self { modelo })
    }
}

impl DetectorZonas for DetectorDocLayout {
    fn detectar(&self, imagen: &RgbImage) -> Result<Vec<Zona>, ErrorOcr> {
        let r = self.modelo.predict(std::slice::from_ref(imagen)).map_err(error_modelo)?;
        Ok(r.elements
            .into_iter()
            .flatten()
            .filter_map(|e| {
                let (x0, y0, x1, y1) = e.bbox.aabb();
                Some(Zona {
                    tipo: tipo_de(&e.element_type)?,
                    caja: Rect::desde_bordes(x0, y0, x1, y1),
                    confianza: e.score,
                })
            })
            .collect())
    }
}

fn tipo_de(etiqueta: &str) -> Option<TipoZona> {
    Some(match etiqueta {
        "doc_title" => TipoZona::TituloPrincipal,
        "paragraph_title" => TipoZona::Titulo,
        "table" => TipoZona::Tabla,
        "image" | "chart" | "header_image" | "footer_image" => TipoZona::Imagen,
        "figure_title" | "table_title" | "chart_title" | "figure_table_chart_title" => TipoZona::Leyenda,
        "header" => TipoZona::Encabezado,
        "footer" => TipoZona::Pie,
        "number" => TipoZona::NumeroPagina,
        "footnote" | "vision_footnote" => TipoZona::NotaPie,
        "formula" | "display_formula" => TipoZona::Formula,
        "seal" => TipoZona::Sello,
        // Forma parte de la línea de texto que la contiene.
        "inline_formula" => return None,
        _ => TipoZona::Texto,
    })
}
