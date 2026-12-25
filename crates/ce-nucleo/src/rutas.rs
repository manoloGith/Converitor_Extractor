//! Dónde están los archivos del programa y los del usuario.

use std::path::{Path, PathBuf};

fn junto_al_programa(nombre: &str) -> Option<PathBuf> {
    let carpeta = std::env::current_exe().ok()?.parent()?.join(nombre);
    carpeta.is_dir().then_some(carpeta)
}

/// Carpeta con las bibliotecas y los modelos: «runtime», junto al programa o en la carpeta actual.
pub fn runtime() -> PathBuf {
    junto_al_programa("runtime").unwrap_or_else(|| "runtime".into())
}

/// Carpeta para lo aprendido, las plantillas y los ajustes.
///
/// Si junto al programa hay una carpeta «datos», es una copia portable y todo se
/// guarda en ella. Si no, se usan los datos del usuario del sistema.
pub fn datos() -> Option<PathBuf> {
    junto_al_programa("datos").or_else(|| {
        let base = if cfg!(windows) {
            std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
        } else {
            std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/share")))
        };
        base.map(|b| b.join("Converitor"))
    })
}

/// Archivo con lo aprendido de las correcciones.
pub fn perfil() -> Option<PathBuf> {
    datos().map(|d| d.join("aprendizaje.json"))
}
