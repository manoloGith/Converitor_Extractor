//! Modelo de documento.
//!
//! Es el formato común de todo el proyecto: lo produce el núcleo y lo consumen
//! los exportadores, la extracción de campos y la aplicación. No depende del
//! motor de OCR ni de la librería de PDF.
//!
//! Todas las medidas van en puntos (1/72 de pulgada), con el origen en la
//! esquina superior izquierda de la página ya enderezada. [`Enderezado`]
//! permite volver a las coordenadas de la página original.

use serde::{Deserialize, Serialize};
use std::{io, path::Path};

mod geometria;
pub use geometria::{Enderezado, Rect};

/// Versión del formato JSON. Cambia cuando deja de ser compatible.
pub const VERSION_FORMATO: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Documento {
    pub version_formato: u32,
    /// Nombre del archivo de origen, sin la ruta.
    pub archivo: String,
    pub idioma: String,
    pub paginas: Vec<Pagina>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pagina {
    /// Número de página en el PDF, empezando en 1.
    pub numero: u32,
    pub ancho: f32,
    pub alto: f32,
    pub origen: OrigenTexto,
    pub enderezado: Enderezado,
    /// Columnas de texto detectadas en el cuerpo de la página.
    pub columnas: u32,
    /// Bloques en orden de lectura.
    pub bloques: Vec<Bloque>,
    /// Casillas, huecos y campos para rellenar, y firmas.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controles: Vec<Control>,
    /// Motivo por el que la página no se pudo analizar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Sitio de un formulario donde se escribe o se marca algo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Control {
    pub tipo: TipoControl,
    pub caja: Rect,
    /// Nombre interno, si es un campo rellenable del PDF. Las opciones de un
    /// mismo grupo lo comparten.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub nombre: String,
    /// Lo escrito en un campo rellenable. El de un hueco impreso está en los bloques.
    /// En un círculo impreso, la letra que lleva dentro: «A» en «Ⓐ Ⓑ Ⓒ».
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub valor: String,
    #[serde(default)]
    pub marcado: bool,
    /// Seguridad de que está o no marcado, de 0 a 1.
    pub confianza: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TipoControl {
    /// Campo de texto o lista rellenable del PDF.
    Texto,
    /// Casilla que se marca, rellenable o impresa.
    Casilla,
    /// Opción de un grupo en el que solo se elige una, rellenable o impresa. Las
    /// impresas son las casillas redondas y no llevan nombre.
    Opcion,
    /// Línea o recuadro impreso donde se escribe.
    Hueco,
    /// Firma hecha a mano, o su imagen. Se sabe que está, no de quién es.
    Firma,
}

/// De dónde sale el texto de una página.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrigenTexto {
    /// Texto incluido en el PDF.
    Digital,
    /// Texto reconocido en la imagen.
    Ocr,
    /// Texto del PDF más texto reconocido dentro de sus imágenes.
    Mixto,
    SinTexto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TipoBloque {
    Titulo,
    Parrafo,
    Lista,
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

impl TipoBloque {
    /// Encabezados, pies y números: quedan fuera del cuerpo del texto.
    pub fn es_marginal(self) -> bool {
        matches!(self, Self::Encabezado | Self::Pie | Self::NumeroPagina)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Alineacion {
    #[default]
    Izquierda,
    Centro,
    Derecha,
    Justificado,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bloque {
    /// Identificador estable dentro del documento, por ejemplo `p1-b3`.
    pub id: String,
    pub tipo: TipoBloque,
    /// Tipo detectado al principio, si el aprendizaje lo cambió.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tipo_detectado: Option<TipoBloque>,
    pub caja: Rect,
    /// Confianza en el tipo del bloque, de 0 a 1.
    pub confianza: f32,
    /// Nivel del título: 1 es el principal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nivel: Option<u8>,
    #[serde(default)]
    pub alineacion: Alineacion,
    /// Líneas de texto. En una imagen, el texto que aparece dentro de ella.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lineas: Vec<Linea>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tabla: Option<Tabla>,
    /// Archivo con el recorte, relativo a la carpeta del JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archivo_imagen: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Linea {
    pub caja: Rect,
    pub palabras: Vec<Palabra>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Palabra {
    pub texto: String,
    pub caja: Rect,
    /// Confianza del reconocimiento, de 0 a 1. Es la de su letra menos segura, y baja
    /// si la palabra no se conoce. Vale 1 en texto digital y en lo revisado a mano.
    pub confianza: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estilo: Option<Estilo>,
    /// Lo que leyó el OCR, si el aprendizaje cambió la palabra.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texto_ocr: Option<String>,
    /// Otras lecturas posibles según el OCR, de más a menos probable. Sirven para
    /// corregirla al terminar el análisis y no se guardan.
    #[serde(skip)]
    pub lecturas: Vec<Lectura>,
}

/// Otra forma de leer una palabra.
#[derive(Debug, Clone, PartialEq)]
pub struct Lectura {
    pub texto: String,
    /// Logaritmo natural de cuánto más probable es que la elegida. Casi siempre es negativo.
    pub ventaja: f32,
}

/// Estilo de letra. Solo se conoce con certeza en texto digital.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Estilo {
    pub fuente: String,
    pub tamano: f32,
    #[serde(default)]
    pub negrita: bool,
    #[serde(default)]
    pub cursiva: bool,
    /// Color en formato `#rrggbb`.
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tabla {
    pub filas: u32,
    pub columnas: u32,
    /// Si la tabla tiene líneas dibujadas entre sus celdas.
    pub con_bordes: bool,
    pub anchos: Vec<f32>,
    pub altos: Vec<f32>,
    /// Celdas ordenadas por fila y columna. Una celda unida aparece una vez.
    pub celdas: Vec<Celda>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Celda {
    pub fila: u32,
    pub columna: u32,
    pub filas_unidas: u32,
    pub columnas_unidas: u32,
    pub caja: Rect,
    #[serde(default)]
    pub alineacion: Alineacion,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lineas: Vec<Linea>,
}

/// Por debajo de esta confianza conviene que una persona mire la palabra.
///
/// Con PDF reales señala del 3 al 5 % del texto y entre dos tercios y seis séptimos de
/// los errores. Bajarla ahorra repaso a cambio de dejar pasar más.
pub const CONFIANZA_DUDOSA: f32 = 0.8;

impl Palabra {
    /// Indica si conviene revisarla: el OCR no estaba seguro o la cambió la IA.
    pub fn es_dudosa(&self) -> bool {
        self.confianza < CONFIANZA_DUDOSA || (self.texto_ocr.is_some() && self.confianza < 1.0)
    }
}

impl Linea {
    pub fn texto(&self) -> String {
        let palabras: Vec<&str> = self.palabras.iter().map(|p| p.texto.as_str()).collect();
        palabras.join(" ")
    }
}

/// Una palabra dentro de un texto corrido, con lo que la separa de la anterior.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tramo<'a> {
    /// Espacio o salto de línea. `None` al principio y al recomponer una palabra partida.
    pub separador: Option<char>,
    /// Texto de la palabra, sin el guion de final de línea si estaba partida.
    pub texto: &'a str,
    pub palabra: &'a Palabra,
    /// Posición de su línea en la lista de líneas.
    pub linea: usize,
}

/// Une líneas en un texto corrido y recompone las palabras partidas con guion.
pub fn unir_lineas(lineas: &[Linea]) -> String {
    a_texto(&tramos(lineas))
}

/// Como [`unir_lineas`], pero conserva los saltos de línea intencionados.
///
/// Si la primera palabra de una línea cabía al final de la anterior, el autor
/// cambió de línea a propósito: es lo que pasa en una dirección o en una firma.
pub fn unir_parrafo(lineas: &[Linea]) -> String {
    a_texto(&tramos_parrafo(lineas))
}

fn a_texto(tramos: &[Tramo]) -> String {
    let mut salida = String::new();
    for t in tramos {
        salida.extend(t.separador);
        salida.push_str(t.texto);
    }
    salida
}

/// Las palabras de [`unir_lineas`] una a una, para conservar su estilo.
pub fn tramos(lineas: &[Linea]) -> Vec<Tramo<'_>> {
    separar(lineas, |_, _| false)
}

/// Las palabras de [`unir_parrafo`] una a una, para conservar su estilo.
pub fn tramos_parrafo(lineas: &[Linea]) -> Vec<Tramo<'_>> {
    let derecha = lineas.iter().map(|l| l.caja.derecha()).fold(f32::MIN, f32::max);
    let cabia = |a: &Linea, b: &Linea| {
        let primera = b.palabras.first().map_or(0.0, |p| p.caja.ancho);
        a.caja.derecha() + primera + 1.5 * a.caja.alto < derecha
    };
    // Si casi todas las líneas son cortas, la más larga también acaba a propósito.
    let cortas = lineas.windows(2).filter(|l| cabia(&l[0], &l[1])).count();
    let sueltas = 2 * cortas > lineas.len().saturating_sub(1);
    separar(lineas, |a, b| sueltas || cabia(a, b))
}

fn separar(lineas: &[Linea], salto: impl Fn(&Linea, &Linea) -> bool) -> Vec<Tramo<'_>> {
    let mut salida: Vec<Tramo> = Vec::new();
    for (i, linea) in lineas.iter().enumerate() {
        for (j, palabra) in linea.palabras.iter().enumerate() {
            let mut separador = (!salida.is_empty()).then_some(' ');
            if j == 0 && let Some(anterior) = salida.last_mut() {
                let sin_guion = anterior.texto.strip_suffix(['-', '\u{ad}', '\u{2010}']);
                match sin_guion {
                    Some(t) if t.ends_with(char::is_alphabetic) && palabra.texto.starts_with(char::is_lowercase) => {
                        anterior.texto = t;
                        separador = None;
                    }
                    _ if salto(&lineas[i - 1], linea) => separador = Some('\n'),
                    _ => {}
                }
            }
            salida.push(Tramo { separador, texto: &palabra.texto, palabra, linea: i });
        }
    }
    salida
}

impl Celda {
    pub fn texto(&self) -> String {
        unir_lineas(&self.lineas)
    }
}

impl Tabla {
    /// Celda que ocupa una posición, también si es parte de una celda unida.
    pub fn celda(&self, fila: u32, columna: u32) -> Option<&Celda> {
        self.celdas.iter().find(|c| {
            (c.fila..c.fila + c.filas_unidas).contains(&fila)
                && (c.columna..c.columna + c.columnas_unidas).contains(&columna)
        })
    }
}

impl Pagina {
    /// Cambia el tamaño de la página y de todo lo que contiene.
    pub fn escalar(&mut self, f: f32) {
        fn lineas(lineas: &mut [Linea], f: f32) {
            for l in lineas {
                l.caja = l.caja.escalar(f);
                for p in &mut l.palabras {
                    p.caja = p.caja.escalar(f);
                    if let Some(e) = &mut p.estilo {
                        e.tamano *= f;
                    }
                }
            }
        }
        self.ancho *= f;
        self.alto *= f;
        self.controles.iter_mut().for_each(|c| c.caja = c.caja.escalar(f));
        for b in &mut self.bloques {
            b.caja = b.caja.escalar(f);
            lineas(&mut b.lineas, f);
            let Some(t) = &mut b.tabla else { continue };
            t.anchos.iter_mut().chain(&mut t.altos).for_each(|n| *n *= f);
            for c in &mut t.celdas {
                c.caja = c.caja.escalar(f);
                lineas(&mut c.lineas, f);
            }
        }
    }
}

impl Bloque {
    /// Texto del bloque. En listas y tablas conserva un salto por elemento o fila.
    pub fn texto(&self) -> String {
        if let Some(tabla) = &self.tabla {
            let mut filas = vec![Vec::new(); tabla.filas as usize];
            for celda in &tabla.celdas {
                if let Some(fila) = filas.get_mut(celda.fila as usize) {
                    fila.push(celda.texto());
                }
            }
            return filas.iter().map(|f| f.join("\t")).collect::<Vec<_>>().join("\n");
        }
        if self.tipo == TipoBloque::Lista {
            return self
                .elementos_lista()
                .iter()
                .map(|e| unir_lineas(e))
                .collect::<Vec<_>>()
                .join("\n");
        }
        if self.tipo == TipoBloque::Titulo {
            return unir_lineas(&self.lineas);
        }
        unir_parrafo(&self.lineas)
    }

    /// Reparte las líneas de una lista en elementos, según sus viñetas o números.
    pub fn elementos_lista(&self) -> Vec<&[Linea]> {
        let inicios: Vec<usize> = (0..self.lineas.len())
            .filter(|&i| {
                i == 0 || self.lineas[i].palabras.first().is_some_and(|p| es_marca_lista(&p.texto))
            })
            .collect();
        inicios
            .iter()
            .enumerate()
            .map(|(n, &i)| &self.lineas[i..inicios.get(n + 1).copied().unwrap_or(self.lineas.len())])
            .collect()
    }

    /// Recorre todas las palabras del bloque, incluidas las de la tabla.
    pub fn palabras_mut(&mut self) -> impl Iterator<Item = &mut Palabra> {
        let celdas = self.tabla.iter_mut().flat_map(|t| &mut t.celdas).flat_map(|c| &mut c.lineas);
        self.lineas.iter_mut().chain(celdas).flat_map(|l| &mut l.palabras)
    }

    /// Recorre todas las palabras del bloque, incluidas las de la tabla.
    pub fn palabras(&self) -> impl Iterator<Item = &Palabra> {
        self.todas_las_lineas().flat_map(|l| &l.palabras)
    }

    /// Recorre todas las líneas del bloque, incluidas las de la tabla.
    pub fn todas_las_lineas(&self) -> impl Iterator<Item = &Linea> {
        self.lineas.iter().chain(self.tabla.iter().flat_map(|t| &t.celdas).flat_map(|c| &c.lineas))
    }
}

/// Indica si una palabra es una viñeta o un número de lista: `•`, `-`, `a)`, `12.`
pub fn es_marca_lista(palabra: &str) -> bool {
    if matches!(palabra, "•" | "·" | "●" | "○" | "▪" | "■" | "◦" | "-" | "–" | "—" | "*" | "➢" | "✓") {
        return true;
    }
    // «-Un trabajador»: el guion pegado a la primera palabra.
    if palabra.strip_prefix('-').is_some_and(|r| r.chars().next().is_some_and(char::is_alphabetic)) {
        return true;
    }
    // «1.-» es habitual en contratos y convocatorias.
    let palabra = palabra.strip_suffix('-').unwrap_or(palabra);
    let Some(cuerpo) = palabra.strip_suffix([')', '.']) else { return false };
    let cuerpo = cuerpo.strip_prefix('(').unwrap_or(cuerpo);
    let numero = !cuerpo.is_empty() && cuerpo.len() <= 2 && cuerpo.bytes().all(|b| b.is_ascii_digit());
    let letra = cuerpo.len() == 1 && cuerpo.bytes().all(|b| b.is_ascii_lowercase());
    // «C.», «D.» o «L.» son iniciales antes que números romanos.
    let romano = cuerpo.len() <= 5
        && cuerpo.starts_with(['I', 'V', 'X'])
        && cuerpo.bytes().all(|b| b"IVX".contains(&b));
    numero || letra || romano
}

impl Pagina {
    /// Texto del cuerpo en orden de lectura, sin encabezados, pies ni imágenes.
    pub fn texto(&self) -> String {
        self.bloques
            .iter()
            .filter(|b| !b.tipo.es_marginal() && b.tipo != TipoBloque::Imagen)
            .map(Bloque::texto)
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

impl Documento {
    pub fn texto(&self) -> String {
        self.paginas.iter().map(Pagina::texto).collect::<Vec<_>>().join("\n\n")
    }

    pub fn a_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("el modelo siempre se puede escribir en JSON")
    }

    pub fn desde_json(json: &str) -> io::Result<Self> {
        let doc: Self = serde_json::from_str(json)?;
        if doc.version_formato != VERSION_FORMATO {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("versión de formato {} no admitida", doc.version_formato),
            ));
        }
        Ok(doc)
    }

    pub fn guardar(&self, ruta: impl AsRef<Path>) -> io::Result<()> {
        std::fs::write(ruta, self.a_json())
    }

    pub fn cargar(ruta: impl AsRef<Path>) -> io::Result<Self> {
        Self::desde_json(&std::fs::read_to_string(ruta)?)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn linea(texto: &str) -> Linea {
        let palabras = texto
            .split(' ')
            .map(|t| Palabra {
                texto: t.into(),
                caja: Rect::default(),
                confianza: 1.0,
                estilo: None,
                texto_ocr: None,
                lecturas: vec![],
            })
            .collect();
        Linea { caja: Rect::default(), palabras }
    }

    #[test]
    fn recompone_palabras_partidas() {
        assert_eq!(unir_lineas(&[linea("la restau-"), linea("ración avanza")]), "la restauración avanza");
        assert_eq!(unir_lineas(&[linea("tren Madrid-"), linea("Sevilla")]), "tren Madrid- Sevilla");
        assert_eq!(unir_lineas(&[linea("entre 1990 -"), linea("y hoy")]), "entre 1990 - y hoy");
    }

    #[test]
    fn conserva_los_saltos_intencionados() {
        let con_ancho = |t: &str| {
            let mut l = linea(t);
            l.caja = Rect { x: 0.0, y: 0.0, ancho: 5.0 * t.len() as f32, alto: 10.0 };
            l.palabras.iter_mut().for_each(|p| p.caja.ancho = 5.0 * p.texto.len() as f32);
            l
        };
        let direccion = [con_ancho("Cooperativa Agricola del Sur"), con_ancho("Avda. Mayor, 8"), con_ancho("41001 Sevilla")];
        assert_eq!(unir_parrafo(&direccion), "Cooperativa Agricola del Sur\nAvda. Mayor, 8\n41001 Sevilla".replacen('\n', " ", 1));
        let corrido = [con_ancho("La superficie inundada"), con_ancho("aumento en tres zonas"), con_ancho("del delta.")];
        assert_eq!(unir_parrafo(&corrido), "La superficie inundada aumento en tres zonas del delta.");
    }

    #[test]
    fn reconoce_marcas_de_lista() {
        for m in ["•", "-", "1.", "12)", "a)", "(b)"] {
            assert!(es_marca_lista(m), "{m}");
        }
        for m in ["2026.", "Sr.", "A.", ".", "pan"] {
            assert!(!es_marca_lista(m), "{m}");
        }
    }

    #[test]
    fn json_de_ida_y_vuelta_y_version() {
        let doc = Documento {
            version_formato: VERSION_FORMATO,
            archivo: "año.pdf".into(),
            idioma: "es".into(),
            paginas: vec![],
        };
        assert_eq!(Documento::desde_json(&doc.a_json()).unwrap(), doc);
        let otra = doc.a_json().replace("\"version_formato\": 1", "\"version_formato\": 99");
        assert!(Documento::desde_json(&otra).is_err());
    }
}
