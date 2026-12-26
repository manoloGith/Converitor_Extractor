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

use ce_aprendizaje::Perfil;
use ce_campos::{Plantilla, Registro};
use ce_estructura::imagen::{buscar_casillas, buscar_segmentos, enderezar, estimar_inclinacion};
use ce_estructura::{DetectorDocLayout, DetectorZonas, EntradaPagina, SinDetector, Zona, bloque_en_zona, completar_controles, cenir, esta_leido, fila_mas_clara, franja_de_letras, montar, renglones_sin_leer, revisar_titulos};
use ce_modelo::{Bloque, Control, Documento, Enderezado, OrigenTexto, Pagina, Palabra, Rect, TipoBloque, VERSION_FORMATO};
use ce_ocr::{ErrorOcr, MotorOcr, MotorPaddle};
use ce_pdf::{ErrorPdf, LectorPdf, PaginaPdf, texto_fiable};
use image::{RgbImage, imageops};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

pub use ce_aprendizaje::Aprendido;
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
}

/// Una página reconocida, antes de montar sus bloques.
struct Reconocida {
    entrada: EntradaPagina,
    imagen: RgbImage,
    giro: Enderezado,
    origen: OrigenTexto,
    controles: Vec<Control>,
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
            let _ = self.ocr.set(Box::new(MotorPaddle::nuevo(&self.modelos(), self.config.hilos)?));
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

    /// Lee solo una zona, en puntos de la página enderezada, como un bloque del tipo pedido.
    ///
    /// Es para las zonas que dibuja o cambia una persona, y para releer un dato que
    /// no salió bien. El bloque no lleva identificador.
    pub fn leer_zona(&self, pagina: &PaginaPreparada, zona: Rect, tipo: TipoBloque) -> Result<Bloque, ErrorNucleo> {
        let limites = Rect::desde_bordes(
            0.0,
            0.0,
            pagina.imagen.width() as f32 / pagina.escala,
            pagina.imagen.height() as f32 / pagina.escala,
        );
        let dentro = |p: &Palabra| zona.contiene(p.caja.centro());
        // Con algo de margen, el OCR no corta las letras que tocan el borde.
        let amplia = zona.ampliar(8.0);
        let amplia = Rect::desde_bordes(
            amplia.x.max(0.0),
            amplia.y.max(0.0),
            amplia.derecha().min(limites.ancho),
            amplia.abajo().min(limites.alto),
        );
        let recorte = recortar(&pagina.imagen, &amplia.escalar(pagina.escala));
        let mut palabras: Vec<Palabra> = pagina.palabras.iter().filter(|p| dentro(p)).cloned().collect();
        if palabras.is_empty() && !en_blanco(&recorte) {
            palabras = self.leer(&recorte, pagina.escala)?;
            palabras.iter_mut().for_each(|p| (p.caja.x, p.caja.y) = (p.caja.x + amplia.x, p.caja.y + amplia.y));
            palabras.retain(dentro);
            if self.config.corregir {
                self.perfil().corregir_palabras(&mut palabras);
            }
        }
        let segmentos: Vec<_> = if tipo == TipoBloque::Tabla {
            buscar_segmentos(&recorte, pagina.escala * 72.0)
                .into_iter()
                .map(|s| s.escalar(1.0 / pagina.escala).desplazar(amplia.x, amplia.y))
                .collect()
        } else {
            Vec::new()
        };
        Ok(bloque_en_zona(tipo, zona, palabras, &segmentos))
    }

    fn es_digital(&self, pagina: &PaginaPdf, op: &Opciones) -> bool {
        !op.forzar_ocr
            && texto_fiable(pagina)
            && !ce_aprendizaje::sin_sentido(pagina.palabras.iter().map(|p| p.texto.as_str()))
    }

    /// Lo que se reconoce en cada página antes de montar los bloques. Con esto se
    /// preparan los ejemplos de entrenamiento (`herramientas/entrenar`).
    pub fn entradas(&self, ruta: impl AsRef<Path>, opciones: &Opciones) -> Result<Vec<EntradaPagina>, ErrorNucleo> {
        let pdf = self.lector.abrir(ruta.as_ref(), opciones.contrasena.as_deref())?;
        (1..=pdf.numero_paginas()).map(|n| Ok(self.reconocer(pdf.leer_pagina(n, PPP, LADO_MAXIMO)?, opciones)?.entrada)).collect()
    }

    /// Texto, zonas y líneas dibujadas de una página ya enderezada.
    fn reconocer(&self, pagina: PaginaPdf, op: &Opciones) -> Result<Reconocida, ErrorNucleo> {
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
                palabras = self.repasar(&imagen, escala, palabras)?;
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
        for c in &mut controles {
            c.caja = girar(&c.caja, giro, ancho, alto);
        }
        Ok(Reconocida { entrada: EntradaPagina { ancho, alto, palabras, zonas, segmentos, imagenes }, imagen, giro, origen, controles })
    }

    fn analizar_pagina(&self, numero: u32, pagina: PaginaPdf, op: &Opciones) -> Result<Pagina, ErrorNucleo> {
        let escala = pagina.escala;
        let a_puntos = 1.0 / escala;
        let Reconocida { entrada, imagen, giro, origen, mut controles } = self.reconocer(pagina, op)?;
        let (ancho, alto, segmentos) = (entrada.ancho, entrada.alto, entrada.segmentos.clone());
        let montada = montar(entrada);
        let mut bloques = montada.bloques;
        // En un PDF digital, la negrita y el tamaño exactos ya se han tenido en cuenta.
        if self.config.corregir && !matches!(origen, OrigenTexto::Digital | OrigenTexto::Mixto) {
            revisar_titulos(&mut bloques, &imagen, escala);
        }
        let casillas = buscar_casillas(&imagen, escala * 72.0).into_iter().map(|c| Control { caja: c.caja.escalar(a_puntos), ..c });
        completar_controles(&mut controles, casillas, &segmentos, &bloques, ancho);
        if let Some(carpeta) = &op.carpeta_imagenes {
            let recortables =
                bloques.iter_mut().filter(|b| matches!(b.tipo, TipoBloque::Imagen | TipoBloque::Sello));
            for (i, b) in recortables.enumerate() {
                let nombre = format!("pagina-{numero:04}-imagen-{}.png", i + 1);
                recortar(&imagen, &b.caja.escalar(escala)).save(carpeta.join(&nombre))?;
                b.archivo_imagen = Some(nombre);
            }
        }
        Ok(Pagina { numero, ancho, alto, origen, enderezado: giro, columnas: montada.columnas, bloques, controles, error: None })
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

    /// Repasa lo leído en una página: recupera los renglones que el OCR se ha saltado,
    /// quita los repetidos y separa los que se pisan.
    fn repasar(&self, imagen: &RgbImage, escala: f32, mut palabras: Vec<Palabra>) -> Result<Vec<Palabra>, ErrorNucleo> {
        let mut tintas = Vec::new();
        let mut leidas = Vec::new();
        let dudoso = |l: &[Palabra]| legibilidad(l) < 0.7;
        for l in lineas_leidas(&palabras) {
            let (renglon, propias) = tinta_del_renglon(imagen, &palabras[l.clone()], escala);
            tintas.push(renglon);
            if !dudoso(&palabras[l.clone()]) {
                leidas.extend(propias);
            }
        }
        let nuevas = self.leer_olvidos(imagen, escala, &leidas)?;
        // Un renglón que se leyó mal se cambia por lo que haya salido al volver a leerlo.
        let mejorado = |l: &std::ops::Range<usize>| {
            dudoso(&palabras[l.clone()]) && palabras[l.clone()].iter().any(|p| nuevas.iter().any(|n| p.caja.contiene(n.caja.centro())))
        };
        let quitar: Vec<std::ops::Range<usize>> = lineas_leidas(&palabras).into_iter().filter(mejorado).collect();
        for l in quitar.into_iter().rev() {
            let cual = lineas_leidas(&palabras[..l.end]).len() - 1;
            tintas.remove(cual);
            palabras.drain(l);
        }
        tintas.extend(lineas_leidas(&nuevas).into_iter().map(|l| tinta_del_renglon(imagen, &nuevas[l], escala).0));
        let antes = palabras.len();
        let mut lineas = lineas_leidas(&palabras);
        lineas.extend(lineas_leidas(&nuevas).into_iter().map(|l| l.start + antes..l.end + antes));
        palabras.extend(nuevas);

        let cajas_antes: Vec<Rect> = palabras.iter().map(|p| p.caja).collect();
        // Con las cajas del OCR, altas o inclinadas, al montar los bloques se mezclarían
        // las palabras de dos renglones vecinos.
        let letras: Vec<Rect> = tintas.iter().map(|t| franja_de_letras(imagen, t).escalar(1.0 / escala)).collect();
        let cajas: Vec<Rect> = lineas.iter().map(|l| Rect::envolver(palabras[l.clone()].iter().map(|p| &p.caja)).unwrap_or_default()).collect();
        for (i, l) in lineas.into_iter().enumerate() {
            let choca = |(j, o): (usize, &Rect)| j != i && o.solape_x(&cajas[i]) > 0.0 && o.solape_y(&cajas[i]) > 0.3 * o.alto.min(cajas[i].alto);
            if cajas.iter().enumerate().any(choca) {
                // Toda la tinta del renglón, hasta la mitad del hueco con las letras de los vecinos.
                let (t, todo) = (letras[i], tintas[i].escalar(1.0 / escala));
                let vecinas = || letras.iter().filter(|o| o.solape_x(&t) > 0.0);
                let techo = vecinas().filter(|o| o.abajo() < t.centro().1).map(|o| (o.abajo() + t.y) / 2.0).fold(todo.y - 0.15 * todo.alto, f32::max);
                let suelo = vecinas().filter(|o| o.y > t.centro().1).map(|o| (o.y + t.abajo()) / 2.0).fold(todo.abajo() + 0.15 * todo.alto, f32::min);
                palabras[l].iter_mut().for_each(|p| (p.caja.y, p.caja.alto) = (techo.min(t.y), suelo.max(t.abajo()) - techo.min(t.y)));
            }
        }
        separar_encimadas(imagen, &mut palabras, &cajas_antes, escala);
        repartir_altas(&mut palabras);
        let repetida = |i: usize| {
            let p = &palabras[i];
            palabras.iter().enumerate().any(|(j, o)| {
                let mejor = (o.confianza, j) > (p.confianza, i);
                j != i && mejor && p.caja.dentro_de(&o.caja) > 0.7 && se_parecen(&p.texto, &o.texto)
            })
        };
        let quitar: Vec<bool> = (0..palabras.len()).map(repetida).collect();
        let mut quitar = quitar.into_iter();
        palabras.retain(|_| !quitar.next().unwrap_or(false));
        Ok(palabras)
    }

    /// Lee los renglones que el OCR se ha saltado. `leidas` va en píxeles y el resultado, en puntos.
    ///
    /// Se juntan recortados en una sola imagen: apartados de los marcos y las
    /// casillas que confunden al detector, y con una sola pasada más.
    fn leer_olvidos(&self, imagen: &RgbImage, escala: f32, leidas: &[Rect]) -> Result<Vec<Palabra>, ErrorNucleo> {
        const AIRE: u32 = 24;
        const MAXIMO: usize = 80;
        let mut renglones = renglones_sin_leer(imagen, leidas, escala * 72.0);
        // Cientos de «renglones» son una trama o una foto.
        if renglones.is_empty() || renglones.len() > MAXIMO {
            return Ok(Vec::new());
        }
        renglones.sort_by(|a, b| a.y.total_cmp(&b.y));
        let recortes: Vec<(Rect, RgbImage)> = renglones
            .iter()
            .map(|r| {
                let margen = 3.0;
                let zona = Rect::desde_bordes((r.x - margen).max(0.0).floor(), (r.y - margen).max(0.0).floor(), r.derecha() + margen, r.abajo() + margen);
                let mut recorte = recortar(imagen, &zona);
                // Los trozos de lo ya leído saldrían repetidos.
                for l in leidas.iter().filter(|l| !l.contiene(r.centro())) {
                    borrar(&mut recorte, &Rect { x: l.x - zona.x, y: l.y - zona.y, ..*l });
                }
                (zona, recorte)
            })
            .collect();
        let ancho = recortes.iter().map(|(_, i)| i.width()).max().unwrap_or(0) + 2 * AIRE;
        let alto = recortes.iter().map(|(_, i)| i.height() + AIRE).sum::<u32>() + AIRE;
        let mut hoja = RgbImage::from_pixel(ancho, alto, image::Rgb([255; 3]));
        let mut y = AIRE;
        let mut sitios = Vec::new();
        for (zona, recorte) in &recortes {
            imageops::replace(&mut hoja, recorte, i64::from(AIRE), i64::from(y));
            sitios.push((y as f32, (y + recorte.height()) as f32, zona.x - AIRE as f32, zona.y - y as f32));
            y += recorte.height() + AIRE;
        }
        let mut nuevas = self.leer(&hoja, escala)?;
        // De un dibujo salen letras sueltas con poca confianza.
        for l in lineas_leidas(&nuevas).into_iter().rev() {
            if legibilidad(&nuevas[l.clone()]) < 0.7 {
                nuevas.drain(l);
            }
        }
        let nuevas = nuevas.into_iter().filter_map(|p| {
            let caja = p.caja.escalar(escala);
            let centro = caja.centro().1;
            let (_, _, dx, dy) = *sitios.iter().find(|(y0, y1, ..)| centro >= *y0 && centro <= *y1)?;
            let caja = Rect { x: caja.x + dx, y: caja.y + dy, ..caja };
            let valida = !leidas.iter().any(|l| esta_leido(&caja, l));
            valida.then(|| Palabra { caja: caja.escalar(1.0 / escala), ..p })
        });
        Ok(nuevas.collect())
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

/// Alto que ocupan las letras de un renglón y sitio de cada palabra, en píxeles.
///
/// Se mira palabra por palabra porque un dato escrito más alto que su etiqueta
/// hace que el OCR crea inclinado el renglón.
fn tinta_del_renglon(imagen: &RgbImage, palabras: &[Palabra], escala: f32) -> (Rect, Vec<Rect>) {
    let mut propias: Vec<Rect> = palabras.iter().map(|p| cenir(imagen, &p.caja.escalar(escala))).collect();
    let mediana = |f: fn(&Rect) -> f32| {
        let mut v: Vec<f32> = propias.iter().map(f).collect();
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or_default()
    };
    let (arriba, abajo) = (mediana(|r| r.y), mediana(Rect::abajo));
    let todo = Rect::envolver(&propias).unwrap_or_default();
    let mut anterior = todo.x;
    for r in &mut propias {
        // Entre dos palabras seguidas tampoco falta nada.
        let desde = if r.x - anterior < 1.5 * r.alto { anterior.min(r.x) } else { r.x };
        anterior = r.derecha();
        let cerca = arriba < r.abajo() && abajo > r.y;
        *r = if cerca { Rect::desde_bordes(desde, r.y.min(arriba), r.derecha(), r.abajo().max(abajo)) } else { *r };
    }
    (Rect::desde_bordes(todo.x, arriba, todo.derecha(), abajo), propias)
}

/// Si un texto es casi el otro o un trozo suyo: la mitad de sus letras están en él y no es más largo.
fn se_parecen(trozo: &str, entero: &str) -> bool {
    let letras = trozo.chars().count();
    let comunes = trozo.chars().filter(|c| entero.contains(*c)).count();
    2 * comunes >= letras && letras <= entero.chars().count() + 1
}

/// Coloca en su renglón las palabras tan altas que tocan dos: un dato escrito
/// entre líneas uniría los dos renglones en uno.
fn repartir_altas(palabras: &mut [Palabra]) {
    for i in 0..palabras.len() {
        let p = palabras[i].caja;
        let vecinas = || {
            let cerca = move |c: &Rect| c.x - p.derecha() < 6.0 * p.alto && p.x - c.derecha() < 6.0 * p.alto;
            palabras.iter().map(|o| o.caja).filter(move |c| 1.4 * c.alto < p.alto && p.solape_y(c) > 0.5 * c.alto && cerca(c))
        };
        let medio = p.centro().1;
        let arriba: Vec<Rect> = vecinas().filter(|c| c.centro().1 < medio).collect();
        let abajo: Vec<Rect> = vecinas().filter(|c| c.centro().1 >= medio).collect();
        let (Some(a), Some(b)) = (arriba.first(), abajo.first()) else { continue };
        if a.solape_y(b) > 0.3 * a.alto.min(b.alto) {
            continue;
        }
        // No puede ir donde ya hay otra palabra. En la duda va abajo: los datos se
        // escriben por encima de la línea de puntos.
        let ocupado = |v: &[Rect]| v.iter().map(|c| c.solape_x(&p)).sum::<f32>();
        let sitio = if ocupado(&abajo) > ocupado(&arriba) + 0.3 * p.ancho { a } else { b };
        (palabras[i].caja.y, palabras[i].caja.alto) = (sitio.y, sitio.alto);
    }
}

/// Separa dos renglones que se tocan, como un dato escrito sobre su etiqueta, por la fila con menos tinta.
///
/// `antes` son las cajas del OCR: dicen cuál va encima.
fn separar_encimadas(imagen: &RgbImage, palabras: &mut [Palabra], antes: &[Rect], escala: f32) {
    let ahora: Vec<Rect> = palabras.iter().map(|p| p.caja).collect();
    for l in lineas_leidas(palabras) {
        for i in l {
            let a = ahora[i];
            let debajo = (0..ahora.len()).filter(|&j| {
                let (b, baja) = (&ahora[j], antes[j].centro().1 - antes[i].centro().1);
                baja > 0.25 * antes[i].alto && a.solape_x(b) > 0.0 && a.solape_y(b) > 0.5 * a.alto.min(b.alto)
            });
            for j in debajo.collect::<Vec<_>>() {
                let (arriba, abajo) = (antes[i].centro().1, antes[j].centro().1);
                let zona = Rect::desde_bordes(a.x.max(ahora[j].x), arriba, a.derecha().min(ahora[j].derecha()), abajo).escalar(escala);
                let corte = fila_mas_clara(imagen, &zona) / escala;
                let (y, fin) = (palabras[i].caja.y.min(arriba - 1.0), palabras[j].caja.abajo().max(abajo + 1.0));
                (palabras[i].caja.y, palabras[i].caja.alto) = (y, corte - y);
                (palabras[j].caja.y, palabras[j].caja.alto) = (corte, fin - corte);
            }
        }
    }
}

/// Tapa una zona con el color del papel.
fn borrar(imagen: &mut RgbImage, zona: &Rect) {
    let limite = |v: f32, maximo: u32| v.clamp(0.0, maximo as f32) as u32;
    let (x0, x1) = (limite(zona.x, imagen.width()), limite(zona.derecha(), imagen.width()));
    let (y0, y1) = (limite(zona.y, imagen.height()), limite(zona.abajo(), imagen.height()));
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let mut colores: Vec<[u8; 3]> = imagen.pixels().map(|p| p.0).collect();
    colores.sort_unstable_by_key(|c| c.iter().map(|&v| u32::from(v)).sum::<u32>());
    let papel = image::Rgb(colores[colores.len() * 3 / 4]);
    for y in y0..y1 {
        for x in x0..x1 {
            imagen.put_pixel(x, y, papel);
        }
    }
}

/// Tramos de palabras seguidas que el OCR leyó como un solo renglón: comparten alto
/// y van de izquierda a derecha a la misma altura.
fn lineas_leidas(palabras: &[Palabra]) -> Vec<std::ops::Range<usize>> {
    let mut salida: Vec<std::ops::Range<usize>> = Vec::new();
    for (i, p) in palabras.iter().enumerate() {
        let sigue = |u: &Palabra| {
            let igual_altura = (u.caja.centro().1 - p.caja.centro().1).abs() < 0.5 * p.caja.alto;
            (u.caja.alto - p.caja.alto).abs() < 0.01 && u.caja.x <= p.caja.x && igual_altura
        };
        match salida.last_mut() {
            Some(l) if sigue(&palabras[i - 1]) => l.end = i + 1,
            _ => salida.push(i..i + 1),
        }
    }
    salida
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
