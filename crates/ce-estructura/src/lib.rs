//! Estructura del documento: zonas, tablas, columnas y orden de lectura.
//!
//! Solo la detección de zonas ([`DetectorZonas`]) usa un modelo. Las tablas, las
//! columnas y el orden de lectura se calculan con geometría, que gasta muy poca
//! CPU y da el mismo resultado siempre.

pub mod imagen;
mod controles;
mod documento;
pub mod firmas;
mod formularios;
mod lineas;
mod modelos;
mod olvidos;
mod montaje;
mod orden;
mod redondas;
mod rejilla;
mod tablas;
mod titulos;
mod zonas;

pub use controles::completar_controles;
pub use documento::{numerar, revisar_documento};
pub use lineas::{agrupar_en_lineas, alineacion};
pub use olvidos::{cenir, esta_leido, fila_mas_clara, franja_de_letras, renglones_sin_leer};
pub use montaje::{Ejemplos, EntradaPagina, PaginaMontada, bloque_en_zona, ejemplos, montar, texto_en_zona};
pub use orden::ordenar;
pub use rejilla::{con_rejilla, palabras_partidas, rejilla_vacia};
pub use tablas::{repartir, tabla_sin_bordes, tablas_con_bordes};
pub use titulos::{nombres_de_rasgos, rasgos_de_titulo, revisar_titulos};
pub use zonas::{DetectorDocLayout, DetectorZonas, SinDetector, TipoZona, Zona};
