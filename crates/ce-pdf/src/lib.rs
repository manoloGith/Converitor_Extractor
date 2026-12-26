//! Lectura de PDF con Pdfium.
//!
//! También abre imágenes y PostScript: [`ce_entrada`] los pasa antes a PDF, en memoria.
//!
//! Pdfium se carga desde un archivo (`pdfium.dll` en Windows), así que no hay
//! que instalar nada ni tenerlo para compilar.

pub use ce_entrada as entrada;

use ce_entrada::ErrorEntrada;
use ce_modelo::{Control, Estilo, Palabra, Rect, TipoControl};
use image::RgbImage;
use pdfium_render::prelude::*;
use std::io::Cursor;
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum ErrorPdf {
    #[error("no se pudo cargar Pdfium desde {0}: {1}")]
    Biblioteca(String, String),
    #[error("el PDF está protegido: hace falta la contraseña correcta")]
    Contrasena,
    #[error("no se pudo leer el PDF: {0}")]
    Lectura(String),
    #[error("el archivo está dañado o no es un PDF, una imagen ni un PostScript")]
    Danado,
    #[error("{0}")]
    Entrada(ErrorEntrada),
    #[error("la página {0} no existe")]
    PaginaInexistente(u32),
}

fn lectura(e: PdfiumError) -> ErrorPdf {
    ErrorPdf::Lectura(match e {
        PdfiumError::IoError(e) if e.kind() == std::io::ErrorKind::NotFound => "el archivo no existe".into(),
        PdfiumError::IoError(e) => e.to_string(),
        e => e.to_string(),
    })
}

impl From<ErrorEntrada> for ErrorPdf {
    fn from(e: ErrorEntrada) -> Self {
        match e {
            ErrorEntrada::Archivo(e) => lectura(PdfiumError::IoError(e)),
            e => Self::Entrada(e),
        }
    }
}

/// Acceso a Pdfium. Basta con crear uno por programa.
pub struct LectorPdf {
    pdfium: Pdfium,
}

pub struct ArchivoPdf<'a> {
    doc: PdfDocument<'a>,
}

/// Contenido de una página, en puntos y con el origen arriba a la izquierda.
pub struct PaginaPdf {
    pub ancho: f32,
    pub alto: f32,
    pub imagen: RgbImage,
    /// Píxeles por punto de `imagen`.
    pub escala: f32,
    /// Palabras del texto incluido en el PDF, si lo hay.
    pub palabras: Vec<Palabra>,
    /// Zonas ocupadas por fotos o escaneados.
    pub imagenes: Vec<Rect>,
    /// Campos rellenables. Lo escrito en ellos está también en `palabras`.
    pub controles: Vec<Control>,
}

impl LectorPdf {
    /// Carga Pdfium de `carpeta`, o el del sistema si allí no está.
    ///
    /// Pdfium solo se puede cargar una vez por proceso; las llamadas siguientes
    /// reutilizan la primera.
    pub fn nuevo(carpeta: impl AsRef<Path>) -> Result<Self, ErrorPdf> {
        let ruta = Pdfium::pdfium_platform_library_name_at_path(&carpeta);
        match Pdfium::bind_to_library(&ruta).or_else(|e| match e {
            PdfiumError::PdfiumLibraryBindingsAlreadyInitialized => Err(e),
            _ => Pdfium::bind_to_system_library().map_err(|_| e),
        }) {
            Ok(enlace) => Ok(Self { pdfium: Pdfium::new(enlace) }),
            Err(PdfiumError::PdfiumLibraryBindingsAlreadyInitialized) => {
                Ok(Self { pdfium: Pdfium::default() })
            }
            Err(e) => Err(ErrorPdf::Biblioteca(ruta.display().to_string(), e.to_string())),
        }
    }

    /// Abre un PDF, una imagen o un PostScript.
    pub fn abrir(&self, ruta: impl AsRef<Path>, contrasena: Option<&str>) -> Result<ArchivoPdf<'_>, ErrorPdf> {
        let doc = match ce_entrada::abrir(ruta.as_ref())? {
            Some(pdf) => self.pdfium.load_pdf_from_reader(Cursor::new(pdf), None),
            None => self.pdfium.load_pdf_from_file(ruta.as_ref(), contrasena),
        };
        let doc = doc.map_err(|e| match e {
            PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => ErrorPdf::Contrasena,
            PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::FormatError) => ErrorPdf::Danado,
            e => lectura(e),
        })?;
        Ok(ArchivoPdf { doc })
    }
}

impl ArchivoPdf<'_> {
    pub fn numero_paginas(&self) -> u32 {
        self.doc.pages().len() as u32
    }

    /// Ancho y alto de una página en puntos.
    pub fn tamano(&self, numero: u32) -> Result<(f32, f32), ErrorPdf> {
        let pagina = self.pagina(numero)?;
        Ok((pagina.width().value, pagina.height().value))
    }

    fn pagina(&self, numero: u32) -> Result<PdfPage<'_>, ErrorPdf> {
        if numero == 0 || numero > self.numero_paginas() {
            return Err(ErrorPdf::PaginaInexistente(numero));
        }
        self.doc.pages().get((numero - 1) as _).map_err(lectura)
    }

    /// Dibuja una página a `escala` píxeles por punto, sin leer su texto.
    pub fn dibujar(&self, numero: u32, escala: f32) -> Result<RgbImage, ErrorPdf> {
        dibujar(&self.pagina(numero)?, escala)
    }

    /// Lee una página, empezando en 1, y la dibuja a `ppp` puntos por pulgada.
    ///
    /// En páginas enormes, como planos, baja la resolución para que el lado
    /// mayor no pase de `lado_maximo` píxeles.
    pub fn leer_pagina(&self, numero: u32, ppp: f32, lado_maximo: u32) -> Result<PaginaPdf, ErrorPdf> {
        let pagina = self.pagina(numero)?;
        let (ancho, alto) = (pagina.width().value, pagina.height().value);
        let escala = (ppp / 72.0).min(lado_maximo as f32 / ancho.max(alto));
        let imagen = dibujar(&pagina, escala)?;

        let a_pagina = Transformacion::de(&pagina, ancho, alto).map_err(lectura)?;
        let limites = Rect { x: 0.0, y: 0.0, ancho, alto };
        let mut imagenes = Vec::new();
        for objeto in pagina.objects().iter() {
            zonas_de_imagen(&objeto, &a_pagina, &limites, &mut imagenes);
        }
        let mut palabras = leer_palabras(&pagina, &a_pagina, &limites).map_err(lectura)?;
        let controles = leer_controles(&pagina, &a_pagina, &limites);
        palabras.extend(controles.iter().filter(|c| c.tipo == TipoControl::Texto).flat_map(palabras_del_campo));
        Ok(PaginaPdf { ancho, alto, imagen, escala, palabras, imagenes, controles })
    }
}

fn dibujar(pagina: &PdfPage, escala: f32) -> Result<RgbImage, ErrorPdf> {
    let lado = |puntos: f32| (puntos * escala).round().max(1.0) as Pixels;
    let config = PdfRenderConfig::new().set_fixed_size(lado(pagina.width().value), lado(pagina.height().value));
    Ok(pagina.render_with_config(&config).and_then(|b| b.as_image()).map_err(lectura)?.into_rgb8())
}

/// Paso de las coordenadas internas del PDF a la página visible, con su giro y recorte.
struct Transformacion([f32; 6]);

impl Transformacion {
    fn de(pagina: &PdfPage, ancho: f32, alto: f32) -> Result<Self, PdfiumError> {
        // Pdfium devuelve píxeles enteros: con una imagen ficticia grande el error es despreciable.
        let aumento = 20_000.0 / ancho.max(alto);
        let config = PdfRenderConfig::new().set_fixed_size((ancho * aumento) as Pixels, (alto * aumento) as Pixels);
        let punto = |x: f32, y: f32| -> Result<(f32, f32), PdfiumError> {
            let (px, py) = pagina.points_to_pixels(PdfPoints::new(x), PdfPoints::new(y), &config)?;
            Ok((px as f32 / aumento, py as f32 / aumento))
        };
        const D: f32 = 500.0;
        let (o, ex, ey) = (punto(0.0, 0.0)?, punto(D, 0.0)?, punto(0.0, D)?);
        Ok(Self([(ex.0 - o.0) / D, (ex.1 - o.1) / D, (ey.0 - o.0) / D, (ey.1 - o.1) / D, o.0, o.1]))
    }

    fn rect(&self, r: &PdfRect) -> Rect {
        let [a, b, c, d, e, f] = self.0;
        let p = |x: f32, y: f32| (a * x + c * y + e, b * x + d * y + f);
        let (x0, y0) = p(r.left().value, r.bottom().value);
        let (x1, y1) = p(r.right().value, r.top().value);
        Rect::desde_bordes(x0, y0, x1, y1)
    }
}

fn zonas_de_imagen(objeto: &PdfPageObject, t: &Transformacion, limites: &Rect, salida: &mut Vec<Rect>) {
    match objeto {
        PdfPageObject::Image(_) => {
            if let Ok(b) = objeto.bounds() {
                let r = t.rect(&b.to_rect());
                if r.interseccion(limites) > 0.0 {
                    salida.push(Rect::desde_bordes(
                        r.x.max(0.0),
                        r.y.max(0.0),
                        r.derecha().min(limites.ancho),
                        r.abajo().min(limites.alto),
                    ));
                }
            }
        }
        PdfPageObject::XObjectForm(formulario) => {
            for hijo in formulario.iter() {
                zonas_de_imagen(&hijo, t, limites, salida);
            }
        }
        _ => {}
    }
}

/// Campos rellenables de la página, sin botones ni firmas.
fn leer_controles(pagina: &PdfPage, t: &Transformacion, limites: &Rect) -> Vec<Control> {
    let mut salida = Vec::new();
    for anotacion in pagina.annotations().iter() {
        let (Some(campo), Ok(caja)) = (anotacion.as_form_field(), anotacion.bounds()) else { continue };
        let caja = t.rect(&caja);
        if anotacion.is_hidden() || caja.ancho < 2.0 || caja.alto < 2.0 || !limites.contiene(caja.centro()) {
            continue;
        }
        // El estado de una casilla marcada puede llamarse «Yes», «Sí», «On» o «1»: solo «Off» es fijo.
        let marcado = |segun_pdfium: bool| campo.appearance_stream().map_or(segun_pdfium, |a| a.trim_start_matches('/') != "Off");
        let (tipo, valor, marcado) = match campo {
            PdfFormField::Text(c) if !c.is_password() => (TipoControl::Texto, c.value(), false),
            PdfFormField::ComboBox(c) => (TipoControl::Texto, c.value(), false),
            PdfFormField::ListBox(c) => (TipoControl::Texto, c.value(), false),
            PdfFormField::Checkbox(c) => (TipoControl::Casilla, None, marcado(c.is_checked().unwrap_or(false))),
            PdfFormField::RadioButton(c) => (TipoControl::Opcion, None, marcado(c.is_checked().unwrap_or(false))),
            _ => continue,
        };
        salida.push(Control {
            tipo,
            caja,
            nombre: campo.name().unwrap_or_default(),
            valor: valor.unwrap_or_default().replace("\r\n", "\n").replace('\r', "\n").trim().to_string(),
            marcado,
            confianza: 1.0,
        });
    }
    salida
}

/// Lo escrito en un campo no forma parte del texto de la página: se coloca
/// repartido por su recuadro, con posiciones aproximadas.
fn palabras_del_campo(campo: &Control) -> Vec<Palabra> {
    let renglones: Vec<&str> = campo.valor.lines().collect();
    if renglones.is_empty() {
        return Vec::new();
    }
    let c = campo.caja;
    let alto = (c.alto / renglones.len() as f32).min(12.0);
    let arriba = if renglones.len() == 1 { c.y + (c.alto - alto) / 2.0 } else { c.y };
    let mut salida = Vec::new();
    for (i, renglon) in renglones.iter().enumerate() {
        let letra = (0.45 * alto).min((c.ancho - 2.0).max(1.0) / renglon.chars().count().max(1) as f32);
        let mut x = c.x + 1.0;
        for texto in renglon.split(' ') {
            let ancho = letra * texto.chars().count() as f32;
            if !texto.trim().is_empty() {
                salida.push(Palabra {
                    texto: texto.trim().into(),
                    caja: Rect { x, y: arriba + alto * i as f32, ancho, alto },
                    confianza: 1.0,
                    estilo: Some(Estilo {
                        fuente: "Helvetica".into(),
                        tamano: (alto * 8.0).round() / 10.0,
                        negrita: false,
                        cursiva: false,
                        color: "#000000".into(),
                    }),
                    texto_ocr: None,
                    lecturas: vec![],
                });
            }
            x += ancho + letra;
        }
    }
    salida
}

fn leer_palabras(pagina: &PdfPage, t: &Transformacion, limites: &Rect) -> Result<Vec<Palabra>, PdfiumError> {
    let texto = pagina.text()?;
    let mut palabras: Vec<Palabra> = Vec::new();
    let mut actual: Option<Palabra> = None;
    for c in texto.chars().iter() {
        // Pdfium usa U+FFFE para el guion de final de línea.
        let ch = match c.unicode_char() {
            Some('\u{fffe}' | '\u{2}') => '-',
            Some(ch) => ch,
            None => '\u{fffd}',
        };
        if ch.is_whitespace() || ch == '\0' {
            palabras.extend(actual.take());
            continue;
        }
        let Ok(limite) = c.loose_bounds() else { continue };
        let caja = t.rect(&limite);
        if !limites.contiene(caja.centro()) {
            continue;
        }
        if let Some(p) = &mut actual {
            let misma_linea = p.caja.solape_y(&caja) > 0.5 * caja.alto.min(p.caja.alto);
            let hueco = caja.x - p.caja.derecha();
            if misma_linea && hueco < 0.3 * caja.alto && hueco > -caja.alto {
                p.caja = p.caja.union(&caja);
                p.texto.push(ch);
                continue;
            }
            palabras.extend(actual.take());
        }
        actual = Some(Palabra {
            texto: ch.to_string(),
            caja,
            confianza: 1.0,
            estilo: Some(estilo(&c)),
            texto_ocr: None,
            lecturas: vec![],
        });
    }
    palabras.extend(actual);
    Ok(palabras)
}

fn estilo(c: &PdfPageTextChar) -> Estilo {
    let nombre = c.font_name();
    // Las fuentes incrustadas llevan un prefijo del tipo «ABCDEF+».
    let fuente = nombre.split_once('+').map_or(nombre.as_str(), |(_, n)| n).to_string();
    let minusculas = fuente.to_lowercase();
    let peso = matches!(
        c.font_weight(),
        Some(PdfFontWeight::Weight600 | PdfFontWeight::Weight700Bold | PdfFontWeight::Weight800 | PdfFontWeight::Weight900)
    );
    let color = c.fill_color().map_or((0, 0, 0), |k| (k.red(), k.green(), k.blue()));
    Estilo {
        tamano: (c.scaled_font_size().value * 10.0).round() / 10.0,
        negrita: peso || c.font_is_bold_reenforced() || minusculas.contains("bold"),
        cursiva: c.font_is_italic() || minusculas.contains("italic") || minusculas.contains("oblique"),
        color: format!("#{:02x}{:02x}{:02x}", color.0, color.1, color.2),
        fuente,
    }
}

/// Indica si el texto incluido en la página se puede usar tal cual.
///
/// Lo descarta cuando la página es un escaneado (el texto sería un OCR previo
/// de calidad desconocida) o cuando sus letras no forman texto legible, algo
/// habitual en PDF con fuentes mal codificadas.
pub fn texto_fiable(pagina: &PaginaPdf) -> bool {
    let area = pagina.ancho * pagina.alto;
    if pagina.imagenes.iter().any(|i| i.area() > 0.8 * area) {
        return false;
    }
    texto_legible(pagina.palabras.iter().map(|p| p.texto.as_str()))
}

fn texto_legible<'a>(palabras: impl Iterator<Item = &'a str>) -> bool {
    let (mut total, mut raros, mut letras, mut vocales) = (0u32, 0u32, 0u32, 0u32);
    for c in palabras.flat_map(str::chars) {
        total += 1;
        let conocido = c.is_ascii_graphic()
            || ('\u{a1}'..='\u{17f}').contains(&c)
            || ('\u{370}'..='\u{3ff}').contains(&c)
            || ('\u{2010}'..='\u{27bf}').contains(&c)
            || ('\u{fb00}'..='\u{fb06}').contains(&c);
        raros += u32::from(!conocido);
        if c.is_alphabetic() {
            letras += 1;
            vocales += u32::from("aeiouáéíóúüAEIOUÁÉÍÓÚÜ".contains(c));
        }
    }
    if total == 0 || raros * 10 > total {
        return false;
    }
    // Con pocas letras (una tabla de cifras) la proporción de vocales no dice nada.
    letras < 80 || (0.2..0.7).contains(&(vocales as f32 / letras as f32))
}

#[cfg(test)]
mod pruebas {
    use super::texto_legible;

    #[test]
    fn distingue_texto_de_codificacion_rota() {
        let bueno = "La superficie inundada volvió a crecer según los primeros informes del año";
        assert!(texto_legible(bueno.split(' ').cycle().take(40)));
        assert!(!texto_legible(["\u{fffd}\u{e001}\u{e002}abc"].into_iter()));
        // Fuente sin tabla de caracteres: letras desplazadas.
        assert!(!texto_legible(["Od", "vxshuilflh", "lqxqgdgd", "yroylr", "d", "fuhfhu"].into_iter().cycle().take(40)));
        assert!(texto_legible(["1.054,76", "€", "18,50"].into_iter()));
        assert!(!texto_legible([].into_iter()));
    }
}
