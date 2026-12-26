//! Estructura del documento: zonas, tablas, columnas y orden de lectura.
//!
//! Solo la detección de zonas ([`DetectorZonas`]) usa un modelo. Las tablas, las
//! columnas y el orden de lectura se calculan con geometría, que gasta muy poca
//! CPU y da el mismo resultado siempre.

pub mod imagen;
mod controles;
mod documento;
pub mod firmas;
mod lineas;
mod montaje;
mod orden;
mod redondas;
mod tablas;
mod titulos;
mod zonas;

pub use controles::completar_controles;
pub use documento::{numerar, revisar_documento};
pub use lineas::{agrupar_en_lineas, alineacion};
pub use montaje::{EntradaPagina, PaginaMontada, bloque_en_zona, montar};
pub use orden::ordenar;
pub use tablas::{tabla_sin_bordes, tablas_con_bordes};
pub use titulos::{nombres_de_rasgos, rasgos_de_titulo, revisar_titulos};
pub use zonas::{DetectorDocLayout, DetectorZonas, SinDetector, TipoZona, Zona};
