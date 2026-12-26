//! Word (`.docx`) con títulos, listas y tablas de verdad.

mod continuo;
mod coser;
mod modelo;
mod numeracion;
mod pagina;
mod paquete;
mod parrafo;
mod plan;
mod tabla;
pub(crate) mod xml;

use crate::aspecto::{self, Color, PaginaVista};
use crate::{ErrorExportar, Imagenes, guardar};
use ce_modelo::{Bloque, Documento, Rect, TipoBloque};
use paquete::Paquete;
use plan::Plan;
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ModoWord {
    /// Lo más parecido posible al original: mismas páginas y posiciones, mismos
    /// cambios de línea, letra, colores y dibujos. Se puede editar.
    #[default]
    Parecido,
    /// Texto seguido, sin respetar las páginas. Cómodo para reescribirlo.
    Continuo,
}

#[derive(Debug, Clone, Default)]
pub struct OpcionesWord {
    pub modo: ModoWord,
    /// Marca en amarillo las palabras que el OCR leyó con dudas.
    pub resaltar_dudosas: bool,
}

/// Lado mayor de una página de Word: 22 pulgadas.
const LADO_MAXIMO: f32 = 1584.0;

/// Aspecto de cada página, y el número de las que se reducen para que quepan en Word.
fn medir(doc: &Documento, imagenes: &dyn Imagenes) -> Result<(Vec<PaginaVista>, Vec<u32>), ErrorExportar> {
    let mut reducido = doc.clone();
    let mut reducidas = Vec::new();
    for p in &mut reducido.paginas {
        let mayor = p.ancho.max(p.alto);
        if mayor > LADO_MAXIMO {
            reducidas.push(p.numero);
            p.escalar(LADO_MAXIMO / mayor);
        }
    }
    // Las imágenes se piden con la página original.
    let mut originales = doc.paginas.iter();
    let vistas = aspecto::medir(&reducido, |p| match imagenes.pagina(originales.next().unwrap_or(p)) {
        Err(_) if p.error.is_some() => Ok(None),
        otro => otro.map_err(|e| ErrorExportar::Imagen(p.numero, e)),
    })?;
    Ok((vistas, reducidas))
}

/// Escribe cada página de todas las formas posibles, para entrenar el modelo que
/// elige: un `.docx` por forma y `rasgos.csv` con lo que el modelo ve de cada una.
#[doc(hidden)]
pub fn variantes(doc: &Documento, carpeta: &Path, imagenes: &dyn Imagenes) -> Result<(), ErrorExportar> {
    let opciones = OpcionesWord::default();
    let (vistas, _) = medir(doc, imagenes)?;
    let (fuente, tamano) = letra_normal(&vistas);
    let mut csv = format!("pagina,forma,{}\n", plan::RASGOS.join(","));
    for v in &vistas {
        let hay_marginales = v.pagina.bloques.iter().any(|b| b.tipo.es_marginal());
        for (n, (plan, medidas)) in Creador::nuevo(&opciones, tamano).formas(v, hay_marginales).into_iter().enumerate() {
            let mut creador = Creador::nuevo(&opciones, tamano);
            creador.plan = plan;
            let cuerpo = coser::coser(&creador.pagina(v, hay_marginales, true));
            let rasgos = plan::rasgos(v, &creador.plan, &medidas).map(|r| r.to_string());
            csv += &format!("{},{n},{}\n", v.pagina.numero, rasgos.join(","));
            let datos = creador.paquete.cerrar(&cuerpo, &paquete::estilos(&fuente, tamano), "")?;
            guardar(&carpeta.join(format!("{}-{n}.docx", v.pagina.numero)), &datos)?;
        }
    }
    guardar(&carpeta.join("rasgos.csv"), csv.as_bytes())
}

/// Crea un documento de Word y devuelve avisos para la persona.
///
/// Las imágenes de las páginas dan los recortes y el aspecto: tipo de letra,
/// negrita, colores y líneas.
pub fn exportar(
    doc: &Documento,
    destino: &Path,
    opciones: &OpcionesWord,
    imagenes: &dyn Imagenes,
) -> Result<Vec<String>, ErrorExportar> {
    let mut avisos: Vec<String> = Vec::new();
    for p in doc.paginas.iter().filter(|p| p.error.is_some()) {
        avisos.push(format!("La página {} no se pudo analizar y va vacía.", p.numero));
    }
    let (vistas, reducidas) = medir(doc, imagenes)?;
    avisos.extend(reducidas.iter().map(|n| format!("La página {n} es más grande de lo que admite Word y va reducida.")));
    let (fuente, tamano) = letra_normal(&vistas);
    let mut creador = Creador::nuevo(opciones, tamano);
    let cuerpo = match opciones.modo {
        ModoWord::Parecido => coser::coser(&creador.paginas(&vistas)),
        ModoWord::Continuo => creador.continuo(&vistas),
    };
    let titulo = doc.archivo.rsplit_once('.').map_or(doc.archivo.as_str(), |(n, _)| n);
    let datos = creador.paquete.cerrar(&cuerpo, &paquete::estilos(&fuente, tamano), titulo)?;
    guardar(destino, &datos)?;
    Ok(avisos)
}

struct Creador<'a> {
    opciones: &'a OpcionesWord,
    paquete: Paquete,
    /// Dibujos en posición fija que esperan un párrafo al que unirse.
    anclados: String,
    /// Líneas horizontales que aún no son el borde de ningún párrafo.
    reglas: Vec<(Rect, Color)>,
    /// Tamaño de letra normal del documento.
    tamano: f32,
    /// Cómo se monta la página que se está escribiendo.
    plan: Plan,
    medidas: Medidas,
}

impl<'a> Creador<'a> {
    fn nuevo(opciones: &'a OpcionesWord, tamano: f32) -> Self {
        Self {
            opciones,
            paquete: Paquete::default(),
            anclados: String::new(),
            reglas: Vec::new(),
            tamano,
            plan: Plan::seguido(0),
            medidas: Medidas::default(),
        }
    }
}

/// Lo que se calcula al escribir una página, para compararla con el original.
#[derive(Default)]
struct Medidas {
    /// Distancia de cada párrafo a su altura en el original.
    desvios: Vec<f32>,
    /// Suma de los huecos entre párrafos.
    huecos: f32,
    /// Tablas invisibles que ponen unos bloques al lado de otros.
    tablas: usize,
    /// Altura a la que acaba el texto, como parte de la de la página.
    fin: f32,
}

/// La letra más usada en los párrafos.
fn letra_normal(vistas: &[PaginaVista]) -> (String, f32) {
    let mut usos: HashMap<(&str, i32), usize> = HashMap::new();
    let bloques = || vistas.iter().flat_map(|v| &v.pagina.bloques);
    for b in bloques().filter(|b| b.tipo != TipoBloque::Titulo) {
        for e in b.palabras().filter_map(|p| p.estilo.as_ref().map(|e| (p, e))) {
            *usos.entry((e.1.fuente.as_str(), (e.1.tamano * 2.0) as i32)).or_default() += e.0.texto.len();
        }
    }
    usos.into_iter().max_by_key(|&((f, t), n)| (n, t, f)).map_or(("Arial".into(), 11.0), |((f, t), _)| (f.into(), t as f32 / 2.0))
}

/// Estilo de Word de un bloque.
fn estilo(b: &Bloque) -> String {
    match b.tipo {
        TipoBloque::Titulo => format!("Titulo{}", b.nivel.unwrap_or(1).clamp(1, 6)),
        TipoBloque::Lista => "Lista".into(),
        TipoBloque::Leyenda => "Leyenda".into(),
        TipoBloque::NotaPie => "NotaPie".into(),
        TipoBloque::Encabezado => "Encabezado".into(),
        TipoBloque::Pie | TipoBloque::NumeroPagina => "Pie".into(),
        _ => String::new(),
    }
}
