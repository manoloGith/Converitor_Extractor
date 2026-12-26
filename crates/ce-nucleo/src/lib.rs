//! Núcleo: convierte un PDF, una imagen o un PostScript en un [`Documento`].
//!
//! ```no_run
//! use ce_nucleo::{Config, Nucleo, Opciones};
//!
//! let nucleo = Nucleo::nuevo(Config::en("runtime"))?;
//! let doc = nucleo.analizar("factura.pdf", &Opciones::default())?;
//! println!("{}", doc.texto());
//! # Ok::<(), ce_nucleo::ErrorNucleo>(())
//! ```
//!
//! Los modelos se cargan la primera vez que hacen falta: un PDF digital sin
//! imágenes no llega a cargar el OCR.

mod espacios;
pub mod rutas;
mod vinetas;
mod zonas;

use ce_aprendizaje::Perfil;
use ce_campos::{Plantilla, Registro};
use ce_estructura::firmas::buscar_firmas;
use ce_estructura::imagen::{buscar_casillas, buscar_segmentos, enderezar, estimar_inclinacion};
use ce_estructura::{DetectorDocLayout, DetectorZonas, EntradaPagina, SinDetector, Zona, completar_controles, montar, revisar_titulos};
use ce_modelo::{Control, Documento, Enderezado, OrigenTexto, Pagina, Palabra, Rect, TipoBloque, VERSION_FORMATO};
use ce_ocr::{ErrorOcr, MotorOcr, MotorPaddle};
use ce_pdf::{ErrorPdf, LectorPdf, PaginaPdf, texto_fiable};
use image::{RgbImage, imageops};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

pub use ce_aprendizaje::{Aprendido, ClaseZona};
pub use zonas::ZonaLeida;
pub use ce_campos as campos;
pub use ce_estructura as estructura;
pub use ce_modelo as modelo;
pub use ce_ocr as ocr;
pub use ce_pdf as pdf;

#[derive(Debug, thiserror::Error)]
pub enum ErrorNucleo {
    #[error(transparent)]
    Pdf(#[from] ErrorPdf),
    #[error(transparent)]
    Ocr(#[from] ErrorOcr),
    #[error("archivo: {0}")]
    Archivo(#[from] std::io::Error),
    #[error("imagen: {0}")]
    Imagen(#[from] image::ImageError),
    #[error("fallo interno al analizar la página")]
    Interno,
    #[error("análisis cancelado")]
    Cancelado,
}

/// Equilibrio entre acierto y consumo al detectar la estructura.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Consumo {
    /// Solo geometría, sin modelo de estructura.
    Minimo,
    /// Modelo de 5 MB. Para equipos con poca memoria.
    Ligero,
    /// Modelo de 131 MB. El más fiable.
    #[default]
    Normal,
}

#[derive(Debug, Clone)]
pub struct Config {
    /// Carpeta con Pdfium, ONNX Runtime y la subcarpeta `modelos`.
    pub carpeta: PathBuf,
    pub consumo: Consumo,
    /// Hilos de CPU que puede usar cada modelo.
    pub hilos: usize,
    /// Corrige el texto y los tipos de bloque con lo aprendido.
    pub corregir: bool,
    /// Archivo con lo aprendido del usuario, que se suma a lo que trae el
    /// programa. Sin él, lo que se aprenda se pierde al cerrar.
    pub perfil: Option<PathBuf>,
}

impl Config {
    /// Configuración normal, que usa como mucho la mitad de la CPU.
    pub fn en(carpeta: impl Into<PathBuf>) -> Self {
        let nucleos = std::thread::available_parallelism().map_or(2, |n| n.get());
        Self {
            carpeta: carpeta.into(),
            consumo: Consumo::Normal,
            hilos: (nucleos / 2).clamp(1, 4),
            corregir: true,
            perfil: None,
        }
    }
}

/// Opciones de un análisis concreto.
#[derive(Debug, Clone, Default)]
pub struct Opciones {
    /// Páginas que se analizan, empezando en 1. Vacío: todas.
    pub paginas: Vec<u32>,
    pub contrasena: Option<String>,
    /// Lee la imagen aunque el documento ya tenga texto.
    pub forzar_ocr: bool,
    /// Carpeta donde se guardan los recortes de las imágenes.
    pub carpeta_imagenes: Option<PathBuf>,
}

/// Resolución de trabajo, en puntos por pulgada.
const PPP: f32 = 200.0;
/// Límite para páginas enormes: evita gastar varios gigas en un plano.
const LADO_MAXIMO: u32 = 4000;

type Motor = Box<dyn MotorOcr>;
type Detector = Box<dyn DetectorZonas>;

pub struct Nucleo {
    config: Config,
    lector: LectorPdf,
    ocr: OnceLock<Motor>,
    detector: OnceLock<Detector>,
    perfil: Mutex<Perfil>,
}

/// Página dibujada y enderezada, lista para [`Nucleo::leer_zona`].
pub struct PaginaPreparada {
    pub imagen: RgbImage,
    /// Píxeles por punto de `imagen`.
    pub escala: f32,
    /// Texto incluido en el PDF. Vacío si hay que leer la imagen.
    palabras: Vec<Palabra>,
    /// Zonas que ve el modelo, en puntos. Se buscan la primera vez que hacen falta.
    zonas: OnceLock<Vec<Zona>>,
}

impl Nucleo {
    pub fn nuevo(config: Config) -> Result<Self, ErrorNucleo> {
        let perfil = config.perfil.as_ref().map(Perfil::cargar).transpose()?.unwrap_or_else(Perfil::con_base);
        Ok(Self {
            lector: LectorPdf::nuevo(&config.carpeta)?,
            ocr: OnceLock::new(),
            detector: OnceLock::new(),
            perfil: Mutex::new(perfil),
            config,
        })
    }

    /// Usa otro motor de OCR en lugar del incluido.
    pub fn con_motor(self, motor: impl MotorOcr + 'static) -> Self {
        Self { ocr: OnceLock::from(Box::new(motor) as Motor), ..self }
    }

    /// Usa otro detector de zonas en lugar del incluido.
    pub fn con_detector(self, detector: impl DetectorZonas + 'static) -> Self {
        Self { detector: OnceLock::from(Box::new(detector) as Detector), ..self }
    }

    fn modelos(&self) -> PathBuf {
        self.config.carpeta.join("modelos")
    }

    fn ocr(&self) -> Result<&dyn MotorOcr, ErrorOcr> {
        if self.ocr.get().is_none() {
            ce_ocr::iniciar(&self.config.carpeta)?;
            // Si otro hilo se ha adelantado, se usa el suyo.
            let _ = self.ocr.set(Box::new(MotorPaddle::nuevo(&self.modelos(), self.config.hilos, self.config.consumo == Consumo::Normal)?));
        }
        Ok(self.ocr.get().expect("se acaba de crear").as_ref())
    }

    fn detector(&self) -> Result<&dyn DetectorZonas, ErrorOcr> {
        if self.detector.get().is_none() {
            let (carpeta, hilos) = (self.modelos(), self.config.hilos);
            let nuevo: Detector = match self.config.consumo {
                Consumo::Minimo => Box::new(SinDetector),
                consumo => {
                    ce_ocr::iniciar(&self.config.carpeta)?;
                    Box::new(if consumo == Consumo::Ligero {
                        DetectorDocLayout::ligero(&carpeta, hilos)?
                    } else {
                        DetectorDocLayout::preciso(&carpeta, hilos)?
                    })
                }
            };
            let _ = self.detector.set(nuevo);
        }
        Ok(self.detector.get().expect("se acaba de crear").as_ref())
    }

    fn perfil(&self) -> MutexGuard<'_, Perfil> {
        self.perfil.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn analizar(&self, ruta: impl AsRef<Path>, opciones: &Opciones) -> Result<Documento, ErrorNucleo> {
        self.analizar_con_avance(ruta, opciones, |_, _| true)
    }

    /// Analiza un PDF, una imagen o un PostScript y llama a `avance(hechas, total)` tras cada página.
    ///
    /// Si `avance` devuelve `false`, se cancela. Una página defectuosa no
    /// detiene el resto: queda vacía y con el motivo en `error`.
    pub fn analizar_con_avance(
        &self,
        ruta: impl AsRef<Path>,
        opciones: &Opciones,
        mut avance: impl FnMut(usize, usize) -> bool,
    ) -> Result<Documento, ErrorNucleo> {
        let ruta = ruta.as_ref();
        let pdf = self.lector.abrir(ruta, opciones.contrasena.as_deref())?;
        let numeros = if opciones.paginas.is_empty() {
            (1..=pdf.numero_paginas()).collect()
        } else {
            opciones.paginas.clone()
        };
        if let Some(carpeta) = &opciones.carpeta_imagenes {
            std::fs::create_dir_all(carpeta)?;
        }
        let mut paginas = Vec::with_capacity(numeros.len());
        for (i, &numero) in numeros.iter().enumerate() {
            if !avance(i, numeros.len()) {
                return Err(ErrorNucleo::Cancelado);
            }
            let resultado = pdf
                .leer_pagina(numero, PPP, LADO_MAXIMO)
                .map_err(ErrorNucleo::from)
                .and_then(|p| {
                    // Un fallo del programa en una página rara no debe tirar un documento entero.
                    catch_unwind(AssertUnwindSafe(|| self.analizar_pagina(numero, p, opciones)))
                        .unwrap_or(Err(ErrorNucleo::Interno))
                });
            paginas.push(match resultado {
                Ok(p) => p,
                // Sin modelos o con un número de página incorrecto fallarían todas.
                Err(
                    e @ (ErrorNucleo::Ocr(ErrorOcr::FaltaArchivo(_) | ErrorOcr::Biblioteca(_) | ErrorOcr::Carga(_))
                    | ErrorNucleo::Pdf(ErrorPdf::PaginaInexistente(_))
                    | ErrorNucleo::Archivo(_)),
                ) => return Err(e),
                Err(e) => pagina_con_error(numero, &e),
            });
        }
        avance(numeros.len(), numeros.len());

        let mut doc = Documento {
            version_formato: VERSION_FORMATO,
            archivo: ruta.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            idioma: "es".into(),
            paginas,
        };
        ce_estructura::revisar_documento(&mut doc);
        self.usar_aprendizaje(&mut doc)?;
        Ok(doc)
    }

    fn usar_aprendizaje(&self, doc: &mut Documento) -> Result<(), ErrorNucleo> {
        if !self.config.corregir {
            return Ok(());
        }
        let mut perfil = self.perfil();
        if perfil.aplicar(doc) {
            ce_estructura::numerar(doc);
        }
        ce_campos::comprobar(doc);
        let Some(ruta) = &self.config.perfil else { return Ok(()) };
        // El texto digital está bien escrito: sirve de vocabulario para el OCR.
        let digitales = doc.paginas.iter().filter(|p| p.origen == OrigenTexto::Digital);
        let palabras: Vec<&str> =
            digitales.flat_map(|p| &p.bloques).flat_map(|b| b.palabras()).map(|p| p.texto.as_str()).collect();
        if !palabras.is_empty() {
            perfil.observar(palabras);
            perfil.guardar(ruta)?;
        }
        Ok(())
    }

    /// Aprende de las diferencias entre un resultado y su versión corregida.
    pub fn aprender(&self, original: &Documento, corregido: &Documento) -> Result<Aprendido, ErrorNucleo> {
        let mut perfil = self.perfil();
        let aprendido = perfil.aprender(original, corregido);
        if let Some(ruta) = &self.config.perfil {
            perfil.guardar(ruta)?;
        }
        Ok(aprendido)
    }

    /// Dibuja una página ya analizada para volver a leer partes de ella.
    ///
    /// `giro` es el [`Pagina::enderezado`] que salió del análisis. Conviene guardar
    /// el resultado mientras se lean zonas de la misma página.
    pub fn preparar_pagina(
        &self,
        ruta: impl AsRef<Path>,
        numero: u32,
        giro: Enderezado,
        opciones: &Opciones,
    ) -> Result<PaginaPreparada, ErrorNucleo> {
        let pagina = self.lector.abrir(ruta, opciones.contrasena.as_deref())?.leer_pagina(numero, PPP, LADO_MAXIMO)?;
        let digital = giro == Enderezado::default() && self.es_digital(&pagina, opciones);
        Ok(PaginaPreparada {
            palabras: if digital { pagina.palabras } else { Vec::new() },
            imagen: enderezar(pagina.imagen, giro),
            escala: pagina.escala,
            zonas: OnceLock::new(),
        })
    }

    /// Saca los datos de un documento ya analizado y vuelve a leer en la imagen los
    /// que falten o sean dudosos.
    ///
    /// Usa la plantilla que más se parece. Si no se parece ninguna, o no se da
    /// ninguna, detecta los campos del formulario. Devuelve una lista vacía si el
    /// documento tampoco es un formulario. Con `varios`, el PDF contiene varios
    /// documentos iguales seguidos.
    pub fn extraer_campos(&self, ruta: impl AsRef<Path>, doc: &Documento, plantillas: &[Plantilla], varios: bool, opciones: &Opciones) -> Vec<Registro> {
        let ruta = ruta.as_ref();
        // Se guarda la última página dibujada: los campos suelen ir seguidos.
        let mut ultima: Option<(u32, PaginaPreparada)> = None;
        let mut releer = |p: &Pagina, zona: Rect| {
            if ultima.as_ref().is_none_or(|(n, _)| *n != p.numero) {
                ultima = Some((p.numero, self.preparar_pagina(ruta, p.numero, p.enderezado, opciones).ok()?));
            }
            Some(self.leer_zona(&ultima.as_ref()?.1, zona, TipoBloque::Parrafo).ok()?.lineas)
        };
        match plantillas {
            // La única que hay se usa aunque el documento se parezca poco.
            [p] if varios => p.extraer_varios(doc, &mut releer),
            [p] => vec![p.extraer_con(doc, &mut releer)],
            _ => ce_campos::extraer_automatico(plantillas, doc, varios, &mut releer),
        }
    }

    fn es_digital(&self, pagina: &PaginaPdf, op: &Opciones) -> bool {
        !op.forzar_ocr
            && texto_fiable(pagina)
            && !ce_aprendizaje::sin_sentido(pagina.palabras.iter().map(|p| p.texto.as_str()))
    }

    fn analizar_pagina(&self, numero: u32, pagina: PaginaPdf, op: &Opciones) -> Result<Pagina, ErrorNucleo> {
        let digital = self.es_digital(&pagina, op);
        let escala = pagina.escala;
        let PaginaPdf { mut ancho, mut alto, mut imagen, mut palabras, mut imagenes, mut controles, .. } = pagina;
        let mut giro = Enderezado::default();
        let mut origen = OrigenTexto::Digital;
        if digital {
            let leidas = self.leer_imagenes(&imagen, escala, &palabras, &imagenes)?;
            if !leidas.is_empty() {
                origen = OrigenTexto::Mixto;
                palabras.extend(leidas);
            }
        } else {
            palabras.clear();
            if !en_blanco(&imagen) {
                (giro, imagen, palabras) = self.leer_pagina(imagen, escala)?;
            }
            if giro.cuartos % 2 == 1 {
                (ancho, alto) = (alto, ancho);
            }
            // Las imágenes de un escaneado son trozos de la propia página.
            imagenes.clear();
            origen = if palabras.is_empty() { OrigenTexto::SinTexto } else { OrigenTexto::Ocr };
        }

        let a_puntos = 1.0 / escala;
        let zonas = if palabras.is_empty() && en_blanco(&imagen) {
            Vec::new()
        } else {
            let detectadas = self.detector()?.detectar(&imagen)?;
            detectadas.into_iter().map(|z| Zona { caja: z.caja.escalar(a_puntos), ..z }).collect()
        };
        let segmentos: Vec<_> =
            buscar_segmentos(&imagen, escala * 72.0).into_iter().map(|s| s.escalar(a_puntos)).collect();
        // En una página digital, una firma solo puede venir en una imagen.
        let con_firmas = if digital { imagenes.clone() } else { vec![Rect { x: 0.0, y: 0.0, ancho, alto }] };
        let montada = montar(EntradaPagina { ancho, alto, palabras, zonas, segmentos: segmentos.clone(), imagenes });
        let mut bloques = montada.bloques;
        // En un PDF digital, la negrita y el tamaño exactos ya se han tenido en cuenta.
        if self.config.corregir && !digital {
            revisar_titulos(&mut bloques, &imagen, escala);
        }
        for c in &mut controles {
            c.caja = girar(&c.caja, giro, ancho, alto);
        }
        let casillas = buscar_casillas(&imagen, escala * 72.0).into_iter().map(|c| Control { caja: c.caja.escalar(a_puntos), ..c });
        completar_controles(&mut controles, casillas, &segmentos, &bloques, ancho);
        if !con_firmas.is_empty() && !bloques.is_empty() {
            let firmas = buscar_firmas(&imagen, escala, &bloques, &segmentos);
            controles.extend(firmas.into_iter().filter(|f| con_firmas.iter().any(|i| f.caja.dentro_de(i) > 0.7)));
        }
        let mut pagina = Pagina { numero, ancho, alto, origen, enderezado: giro, columnas: montada.columnas, bloques, controles, error: None };
        if self.config.corregir {
            let aprendidas = self.perfil().zonas_para(&pagina);
            zonas::repetir(&mut pagina, &aprendidas, &segmentos);
        }
        if let Some(carpeta) = &op.carpeta_imagenes {
            let recortables =
                pagina.bloques.iter_mut().filter(|b| matches!(b.tipo, TipoBloque::Imagen | TipoBloque::Sello));
            for (i, b) in recortables.enumerate() {
                let nombre = format!("pagina-{numero:04}-imagen-{}.png", i + 1);
                recortar(&imagen, &b.caja.escalar(escala)).save(carpeta.join(&nombre))?;
                b.archivo_imagen = Some(nombre);
            }
        }
        Ok(pagina)
    }

    /// Endereza y lee una página escaneada.
    fn leer_pagina(&self, imagen: RgbImage, escala: f32) -> Result<(Enderezado, RgbImage, Vec<Palabra>), ErrorNucleo> {
        let intento = |imagen: RgbImage, cuartos: u8| -> Result<_, ErrorNucleo> {
            let imagen = enderezar(imagen, Enderezado { cuartos, grados: 0.0 });
            let grados = estimar_inclinacion(&imagen);
            let imagen = enderezar(imagen, Enderezado { cuartos: 0, grados });
            let palabras = self.leer(&imagen, escala)?;
            Ok((Enderezado { cuartos, grados }, imagen, palabras))
        };
        let cuartos = self.ocr()?.cuartos_para_enderezar(&imagen)?;
        // Si casi no se entiende nada, puede que la página esté de lado o del revés.
        let mut mejor = intento(imagen.clone(), cuartos)?;
        if mejor.2.len() >= 5 && legibilidad(&mejor.2) < 0.5 {
            for otro in (0..4).filter(|&c| c != cuartos) {
                let nuevo = intento(imagen.clone(), otro)?;
                if nuevo.2.len() >= 5 && legibilidad(&nuevo.2) > legibilidad(&mejor.2) + 0.1 {
                    mejor = nuevo;
                }
            }
        }
        Ok(mejor)
    }

    fn leer(&self, imagen: &RgbImage, escala: f32) -> Result<Vec<Palabra>, ErrorNucleo> {
        let renglones: Vec<Vec<Palabra>> = self.ocr()?.reconocer(imagen)?.into_iter().map(|l| l.palabras).collect();
        let mut leidas = vinetas::buscar_vinetas(imagen, &renglones);
        leidas.extend(renglones.into_iter().flatten());
        let a_puntos = 1.0 / escala;
        Ok(espacios::separar_pegadas(imagen, leidas)
            .into_iter()
            .map(|p| Palabra { caja: p.caja.escalar(a_puntos), ..p })
            .collect())
    }

    /// Lee el texto de las imágenes de una página digital que no llevan texto encima.
    fn leer_imagenes(
        &self,
        imagen: &RgbImage,
        escala: f32,
        palabras: &[Palabra],
        imagenes: &[Rect],
    ) -> Result<Vec<Palabra>, ErrorNucleo> {
        let mut leidas = Vec::new();
        for zona in imagenes {
            // Los logotipos y adornos pequeños no compensan el tiempo de OCR.
            let pequena = zona.ancho < 60.0 || zona.alto < 20.0;
            if pequena || palabras.iter().any(|p| zona.contiene(p.caja.centro())) {
                continue;
            }
            let recorte = recortar(imagen, &zona.escalar(escala));
            for mut p in self.leer(&recorte, escala)? {
                p.caja.x += zona.x;
                p.caja.y += zona.y;
                leidas.push(p);
            }
        }
        Ok(leidas)
    }
}

/// Confianza media, dando más peso a las palabras largas.
fn legibilidad(palabras: &[Palabra]) -> f32 {
    let (suma, letras) = palabras.iter().fold((0.0, 0.0), |(s, n), p| {
        let l = p.texto.chars().count() as f32;
        (s + p.confianza * l, n + l)
    });
    if letras > 0.0 { suma / letras } else { 0.0 }
}

/// Coloca una caja de la página del PDF en la página enderezada.
fn girar(r: &Rect, giro: Enderezado, ancho: f32, alto: f32) -> Rect {
    if giro == Enderezado::default() {
        return *r;
    }
    let (x, y) = giro.desde_original(r.centro(), ancho, alto);
    let (an, al) = if giro.cuartos % 2 == 1 { (r.alto, r.ancho) } else { (r.ancho, r.alto) };
    Rect { x: x - an / 2.0, y: y - al / 2.0, ancho: an, alto: al }
}

fn pagina_con_error(numero: u32, e: &ErrorNucleo) -> Pagina {
    Pagina {
        numero,
        ancho: 595.0,
        alto: 842.0,
        origen: OrigenTexto::SinTexto,
        enderezado: Enderezado::default(),
        columnas: 1,
        bloques: Vec::new(),
        controles: Vec::new(),
        error: Some(e.to_string()),
    }
}

fn recortar(imagen: &RgbImage, r: &Rect) -> RgbImage {
    let (w, h) = imagen.dimensions();
    let (x, y) = ((r.x.max(0.0) as u32).min(w - 1), (r.y.max(0.0) as u32).min(h - 1));
    let (ancho, alto) = ((r.ancho.ceil() as u32).clamp(1, w - x), (r.alto.ceil() as u32).clamp(1, h - y));
    imageops::crop_imm(imagen, x, y, ancho, alto).to_image()
}

/// Página vacía: casi ningún píxel se aparta del tono del papel.
fn en_blanco(imagen: &RgbImage) -> bool {
    let paso = 3;
    let luz = |p: &image::Rgb<u8>| (u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])) / 3;
    let muestra: Vec<u32> = imagen.pixels().step_by(paso).map(luz).collect();
    let media = muestra.iter().map(|&v| u64::from(v)).sum::<u64>() / muestra.len().max(1) as u64;
    let distintos = muestra.iter().filter(|&&v| u64::from(v).abs_diff(media) > 60).count();
    distintos * 20_000 < muestra.len()
}
