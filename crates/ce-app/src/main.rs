//! Aplicación de escritorio de Converitor.

#![cfg_attr(windows, windows_subsystem = "windows")]

mod ajustes;
mod app;
mod campos;
mod exportar;
mod lienzo;
mod tabla;
mod tareas;
mod visor;
mod vista;

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    let ventana = Ventana::new()?;
    app::preparar(&ventana);
    if let Some(ruta) = std::env::args_os().nth(1) {
        app::abrir_ruta(ruta.into());
    }
    ventana.run()?;
    app::terminar();
    Ok(())
}
