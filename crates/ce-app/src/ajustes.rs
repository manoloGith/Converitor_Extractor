//! Lo que se guarda entre una sesión y otra.

use ce_nucleo::{Config, Consumo, rutas};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Guardados {
    /// 0 normal, 1 ligero, 2 mínimo.
    pub consumo: i32,
    pub hilos: usize,
    pub forzar_ocr: bool,
    pub corregir: bool,
    pub resaltar: bool,
    pub carpeta: Option<PathBuf>,
    /// Ancho del panel de la derecha, en píxeles lógicos.
    pub ancho_panel: f32,
    pub panel_visible: bool,
}

impl Default for Guardados {
    fn default() -> Self {
        Self { consumo: 0, hilos: Config::en("").hilos, forzar_ocr: false, corregir: true, resaltar: false, carpeta: None, ancho_panel: 420.0, panel_visible: true }
    }
}

fn ruta() -> Option<PathBuf> {
    Some(rutas::datos()?.join("ajustes.json"))
}

impl Guardados {
    /// Lee los ajustes. Si faltan o están estropeados, usa los normales.
    pub fn cargar() -> Self {
        ruta().and_then(|r| std::fs::read_to_string(r).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn guardar(&self) -> std::io::Result<()> {
        let ruta = ruta().ok_or_else(|| std::io::Error::other("no se encuentra la carpeta de datos del usuario"))?;
        if let Some(c) = ruta.parent() {
            std::fs::create_dir_all(c)?;
        }
        std::fs::write(ruta, serde_json::to_string_pretty(self)?)
    }

    pub fn config(&self) -> Config {
        Config {
            consumo: match self.consumo {
                1 => Consumo::Ligero,
                2 => Consumo::Minimo,
                _ => Consumo::Normal,
            },
            hilos: self.hilos.clamp(1, 64),
            corregir: self.corregir,
            perfil: rutas::perfil().filter(|_| self.corregir),
            ..Config::en(rutas::runtime())
        }
    }
}
