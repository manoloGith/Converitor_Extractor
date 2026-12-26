//! Extracción de datos por zonas.
//!
//! Se marcan recuadros sobre un documento ya analizado y se guardan como
//! [`Plantilla`]. Al aplicarla a otro documento igual, cada recuadro se recoloca
//! aunque la página esté desplazada, torcida o a otra escala, o aunque el dato
//! haya bajado porque la tabla de encima tiene más filas.
//!
//! ```no_run
//! use ce_campos::{Plantilla, guardar, sugerir};
//! use ce_modelo::{Documento, Rect};
//!
//! let muestra = Documento::cargar("muestra/documento.json")?;
//! let total = sugerir(&muestra, 1, Rect { x: 480.0, y: 420.0, ancho: 70.0, alto: 16.0 });
//! let plantilla = Plantilla::crear("Facturas", &muestra, vec![total]);
//! plantilla.guardar("facturas.json")?;
//!
//! let otra = Documento::cargar("otra/documento.json")?;
//! let registro = plantilla.extraer(&otra);
//! guardar(&[registro], "datos.csv")?;
//! # Ok::<(), std::io::Error>(())
//! ```
//!
//! En los formularios no hace falta marcar nada: [`detectar_formulario`] encuentra
//! los campos rellenables, las casillas, los huecos y las celdas. Son campos como
//! los marcados a mano, así que una plantilla puede mezclar unos y otros.
//!
//! Solo depende del modelo de documento. Todas las medidas van en puntos, en la
//! página ya enderezada, como las de [`ce_modelo::Bloque::caja`].

mod alinear;
mod comprobar;
mod encaje;
mod extraer;
mod formulario;
mod guardar;
mod habituales;
mod plantilla;
mod texto;
mod tipos;

pub use alinear::Ancla;
pub use comprobar::{comprobar, comprobar_linea};
pub use encaje::Encaje;
pub use extraer::{Estado, Registro, Valor, leer};
pub use formulario::{Formulario, detectar_formulario, extraer_automatico, extraer_formulario};
pub use guardar::{a_csv, a_json, guardar};
#[cfg(feature = "excel")]
pub use guardar::a_xlsx;
pub use habituales::{Hallazgo, buscar_habituales};
pub use plantilla::{Campo, Etiqueta, PaginaModelo, Plantilla, VERSION_PLANTILLA, elegir, sugerir};
pub use tipos::{Interpretado, TipoCampo};

#[cfg(test)]
mod pruebas;
