//! Reconocimiento de texto en español, en local y sin GPU.
//!
//! El resto del proyecto solo conoce el rasgo [`MotorOcr`], de modo que se
//! puede cambiar el motor sin tocar nada más. [`MotorPaddle`] es el motor
//! incluido: usa los modelos PP-OCRv6 pequeños con ONNX Runtime. Los renglones que no
//! lee con seguridad los repasa otro modelo pequeño que conoce la letra manuscrita.

pub mod manuscrita;

mod lector;

use ce_modelo::{Lectura, Linea, Palabra, Rect};
use image::RgbImage;
use manuscrita::{LectorManuscrito, elegir};
use oar_ocr::core::config::OrtSessionConfig;
use oar_ocr::core::inference::set_ort_environment;
use oar_ocr::oarocr::{EdgeProcessor, TextCroppingProcessor};
use oar_ocr::predictors::{DocumentOrientationPredictor, TextDetectionConfig, TextDetectionPredictor};
use oar_ocr::processors::{BoundingBox, LimitType, quad_box_order};
use oar_ocr::utils::read_character_dict;
use lector::{Lector, Marca, Renglon};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

#[derive(Debug, thiserror::Error)]
pub enum ErrorOcr {
    #[error("falta el archivo {0}; ejecuta «converitor preparar» para descargarlo")]
    FaltaArchivo(PathBuf),
    #[error("no se pudo cargar ONNX Runtime: {0}")]
    Biblioteca(String),
    #[error("no se pudo cargar un modelo: {0}")]
    Carga(String),
    #[error("falló el modelo: {0}")]
    Modelo(String),
}

pub fn error_modelo(e: impl std::fmt::Display) -> ErrorOcr {
    ErrorOcr::Modelo(e.to_string())
}

pub fn error_carga(e: impl std::fmt::Display) -> ErrorOcr {
    ErrorOcr::Carga(e.to_string())
}

/// Motor de reconocimiento de texto.
pub trait MotorOcr: Send + Sync {
    /// Reconoce el texto de una imagen. Las cajas van en píxeles.
    fn reconocer(&self, imagen: &RgbImage) -> Result<Vec<Linea>, ErrorOcr>;

    /// Cuartos de vuelta en sentido horario que hay que dar para ver la página derecha.
    fn cuartos_para_enderezar(&self, _imagen: &RgbImage) -> Result<u8, ErrorOcr> {
        Ok(0)
    }
}

/// Nombre de la biblioteca de ONNX Runtime en este sistema.
pub fn nombre_onnxruntime() -> &'static str {
    if cfg!(windows) {
        "onnxruntime.dll"
    } else if cfg!(target_os = "macos") {
        "libonnxruntime.dylib"
    } else {
        "libonnxruntime.so"
    }
}

/// El entorno de ONNX Runtime, para los modelos que no pasan por oar-ocr.
static ENTORNO: OnceLock<ort::environment::Environment> = OnceLock::new();

/// Carga ONNX Runtime de una carpeta. Hay que llamarla antes de crear modelos.
pub fn iniciar(carpeta: &Path) -> Result<(), ErrorOcr> {
    static INICIADO: Mutex<bool> = Mutex::new(false);
    let mut iniciado = INICIADO.lock().unwrap_or_else(PoisonError::into_inner);
    if !*iniciado {
        let error = |e: &dyn std::fmt::Display| ErrorOcr::Biblioteca(e.to_string());
        let ruta = exigir(carpeta.join(nombre_onnxruntime()))?;
        let creador = ort::init_from(&ruta).map_err(|e| error(&e))?;
        // Todo es local: tampoco se envían datos de uso.
        let entorno = creador.with_telemetry(false).build().map_err(|e| error(&e))?;
        let _ = ENTORNO.set(entorno.clone());
        set_ort_environment(entorno).map_err(|e| error(&e))?;
        *iniciado = true;
    }
    Ok(())
}

/// Devuelve la ruta si el archivo existe.
pub fn exigir(ruta: PathBuf) -> Result<PathBuf, ErrorOcr> {
    if ruta.is_file() { Ok(ruta) } else { Err(ErrorOcr::FaltaArchivo(ruta)) }
}

/// Ajustes de ejecución comunes a todos los modelos.
pub fn sesion(hilos: usize) -> OrtSessionConfig {
    // Sin patrones de memoria: las imágenes cambian de tamaño y reservarlos gasta RAM.
    OrtSessionConfig::new().with_intra_threads(hilos.max(1)).with_memory_pattern(false)
}

pub struct MotorPaddle {
    detector: TextDetectionPredictor,
    lector: Lector,
    orientacion: DocumentOrientationPredictor,
    manuscrito: Option<LectorManuscrito>,
}

impl MotorPaddle {
    /// Carga los modelos de `carpeta` y usa como mucho `hilos` hilos.
    ///
    /// Con `repasar`, los renglones dudosos se leen otra vez con el modelo de letra
    /// manuscrita, si está en la carpeta. Gasta unos 65 MB más de memoria.
    pub fn nuevo(carpeta: &Path, hilos: usize, repasar: bool) -> Result<Self, ErrorOcr> {
        let modelo = |nombre: &str| exigir(carpeta.join(nombre));
        let (det, rec) = (modelo("pp-ocrv6_small_det.onnx")?, modelo("pp-ocrv6_small_rec.onnx")?);
        let letras = read_character_dict(&modelo("ppocrv6_dict.txt")?).map_err(error_carga)?;
        let detector = TextDetectionPredictor::builder()
            .with_config(TextDetectionConfig {
                score_threshold: 0.3,
                box_threshold: 0.6,
                unclip_ratio: 2.0,
                limit_side_len: Some(960),
                limit_type: Some(LimitType::Max),
                max_side_len: Some(4000),
                ..Default::default()
            })
            .with_ort_config(sesion(hilos))
            .build(det)
            .map_err(error_carga)?;
        let lector = Lector::nuevo(&rec, &letras, hilos)?;
        let orientacion = DocumentOrientationPredictor::builder()
            .with_ort_config(sesion(hilos))
            .build(modelo("pp-lcnet_x1_0_doc_ori.onnx")?)
            .map_err(error_carga)?;
        let manuscrito = if repasar { LectorManuscrito::nuevo(carpeta.join(manuscrita::MODELO), hilos) } else { None };
        Ok(Self { detector, lector, orientacion, manuscrito })
    }

    /// Vuelve a leer un renglón dudoso. `None` si no mejora.
    fn releer(&self, imagen: &RgbImage, contorno: &BoundingBox, marcas: &[Marca]) -> Result<Option<Linea>, ErrorOcr> {
        let Some(lector) = &self.manuscrito else { return Ok(None) };
        let texto: String = marcas.iter().map(|m| m.letra).collect();
        let confianza = marcas.iter().map(|m| m.confianza).sum::<f32>() / marcas.len().max(1) as f32;
        if confianza >= manuscrita::DUDOSO {
            return Ok(None);
        }
        let Some(nueva) = elegir(&texto, confianza, lector.leer(imagen, &esquinas(contorno))?) else { return Ok(None) };
        let (x0, y0, x1, y1) = contorno.aabb();
        let letra = |(letra, b): (char, &(f32, f32))| Letra {
            letra,
            x0: x0 + b.0 * (x1 - x0),
            x1: x0 + b.1 * (x1 - x0),
            confianza: nueva.confianza,
        };
        let letras: Vec<Letra> = nueva.texto.chars().zip(&nueva.bordes).map(letra).collect();
        Ok(en_palabras(&letras, Rect::desde_bordes(x0, y0, x1, y1), contorno, |_, _, _| (0.0, Vec::new())))
    }
}

impl MotorOcr for MotorPaddle {
    fn reconocer(&self, imagen: &RgbImage) -> Result<Vec<Linea>, ErrorOcr> {
        let hallados = self.detector.predict_refs(&[imagen]).map_err(error_modelo)?.detections;
        let cajas: Vec<BoundingBox> = hallados.into_iter().flatten().map(|d| d.bbox).collect();
        let cajas: Vec<BoundingBox> = quad_box_order(&cajas).into_iter().map(|i| cajas[i].clone()).collect();
        let recortes = TextCroppingProcessor::new(true)
            .process((Arc::new(imagen.clone()), cajas.clone()))
            .map_err(error_modelo)?;
        let (cajas, recortes): (Vec<_>, Vec<_>) = cajas.into_iter().zip(recortes).filter_map(|(c, r)| Some((c, r?))).unzip();

        // Se pide la seguridad de cada letra: con la media del renglón, una palabra mal
        // leída pasa inadvertida entre las demás.
        let renglones = self.lector.leer(&recortes)?;
        let mut lineas = Vec::with_capacity(cajas.len());
        for (caja, renglon) in cajas.iter().zip(&renglones) {
            lineas.extend(self.releer(imagen, caja, &renglon.marcas)?.or_else(|| a_linea(caja, renglon)));
        }
        Ok(lineas)
    }

    fn cuartos_para_enderezar(&self, imagen: &RgbImage) -> Result<u8, ErrorOcr> {
        let r = self.orientacion.predict_refs(&[imagen]).map_err(error_modelo)?;
        let mejor = r.orientations.first().and_then(|o| o.first());
        // La etiqueta es el giro horario que tiene la página: se deshace con el complementario.
        Ok(match mejor {
            Some(c) if c.score > 0.7 => match c.label.trim_end_matches('°') {
                "90" => 3,
                "180" => 2,
                "270" => 1,
                _ => 0,
            },
            _ => 0,
        })
    }
}

/// Una letra leída, con sus límites horizontales y la seguridad del modelo en ella.
#[derive(Debug, Clone, Copy)]
struct Letra {
    letra: char,
    x0: f32,
    x1: f32,
    confianza: f32,
}

/// Coloca las letras de un renglón. El límite entre dos está a medio camino de sus centros.
fn a_letras(renglon: &Renglon, caja: Rect) -> Vec<Letra> {
    let marcas = &renglon.marcas;
    let franja = 1.0 / renglon.largo;
    let izquierda = |m: &Marca| m.inicio as f32 * franja;
    // En un recorte más alto que ancho puede inventar letras fuera de él: se reparten por igual.
    let fuera = marcas.iter().filter(|m| izquierda(m) >= 1.0).count() > 2 || franja >= 1.0;
    let centro = |(i, m): (usize, &Marca)| {
        let parte = if fuera { (i as f32 + 0.5) / marcas.len() as f32 } else { izquierda(m).min(1.0) + franja / 2.0 };
        caja.x + caja.ancho * parte
    };
    let centros: Vec<f32> = marcas.iter().enumerate().map(centro).collect();
    let limite = |i: usize| ((centros[i] + centros[i + 1]) / 2.0).clamp(caja.x, caja.derecha());
    let ultima = marcas.len().saturating_sub(1);
    let letra = |(i, m): (usize, &Marca)| Letra {
        letra: m.letra,
        x0: if i == 0 { caja.x } else { limite(i - 1) },
        x1: if i == ultima { caja.derecha() } else { limite(i) },
        confianza: m.confianza,
    };
    marcas.iter().enumerate().map(letra).collect()
}

fn a_linea(contorno: &BoundingBox, renglon: &Renglon) -> Option<Linea> {
    let (x0, y0, x1, y1) = contorno.aabb();
    let caja = Rect::desde_bordes(x0, y0, x1, y1);
    en_palabras(&a_letras(renglon, caja), caja, contorno, |a, b, leida| renglon.dudas(a, b, leida))
}

fn esquinas(contorno: &BoundingBox) -> Vec<(f32, f32)> {
    contorno.points.iter().map(|p| (p.x, p.y)).collect()
}

fn en_palabras(letras: &[Letra], caja: Rect, contorno: &BoundingBox, dudas: impl Fn(usize, usize, &str) -> (f32, Vec<(String, f32)>)) -> Option<Linea> {
    let mut palabras = separar_palabras(letras, caja, dudas);
    if let Some((pendiente, alto)) = inclinacion(&esquinas(contorno)) {
        for p in &mut palabras {
            let y = caja.centro().1 + pendiente * (p.caja.centro().0 - caja.centro().0);
            p.caja = Rect { y: y - alto / 2.0, alto, ..p.caja };
        }
    }
    let caja = Rect::envolver(palabras.iter().map(|p| &p.caja))?;
    Some(Linea { caja, palabras })
}

/// Pendiente y altura de una línea a partir de sus cuatro esquinas.
///
/// La caja recta de una línea torcida invade las de al lado y no sirve para saber
/// qué palabras van juntas. No responde si el texto es vertical.
fn inclinacion(esquinas: &[(f32, f32)]) -> Option<(f32, f32)> {
    let &[a, b, c, _] = esquinas else { return None };
    let lado = |p: (f32, f32), q: (f32, f32)| (q.0 - p.0, q.1 - p.1);
    let largo = |l: (f32, f32)| l.0.hypot(l.1);
    let (uno, otro) = (lado(a, b), lado(b, c));
    let (base, alto) = if largo(uno) >= largo(otro) { (uno, largo(otro)) } else { (otro, largo(uno)) };
    (base.0.abs() > 0.5 * largo(base) && alto > 0.0).then(|| (base.1 / base.0, alto))
}

/// Divide el texto de una línea en palabras y calcula la caja y la confianza de cada una.
///
/// `dudas` da la probabilidad de las letras que van de una posición a otra y sus demás lecturas.
fn separar_palabras(leidas: &[Letra], caja: Rect, dudas: impl Fn(usize, usize, &str) -> (f32, Vec<(String, f32)>)) -> Vec<Palabra> {
    let letras: Vec<char> = leidas.iter().map(|l| a_latino(l.letra)).collect();
    let borde = |i: usize| (leidas[i].x0, leidas[i].x1);
    let mut palabras: Vec<Palabra> = Vec::new();
    let mut inicio = 0;
    for i in 0..=letras.len() {
        // El OCR a veces pega la viñeta a la primera palabra.
        let tras_vineta = i == inicio + 1 && palabras.is_empty() && matches!(letras[inicio], '•' | '●' | '▪');
        let espacio = letras.get(i).is_none_or(|c| c.is_whitespace());
        if !(espacio || tras_vineta) {
            continue;
        }
        if i > inicio {
            // El modelo reparte el espacio en blanco entre las letras vecinas. Se
            // recorta para no perder los huecos que separan las columnas.
            let letra = 0.65 * caja.alto;
            let (mut x0, mut x1) = (borde(inicio).0, borde(i - 1).1);
            if inicio > 0 {
                x0 = x0.max(borde(inicio).1 - letra);
            }
            if i < letras.len() {
                x1 = x1.min(borde(i - 1).0 + letra);
            }
            let leida: String = letras[inicio..i].iter().collect();
            let texto = normalizar(&leida);
            let mut confianza = confianza(&leidas[inicio..i]);
            let mut lecturas = Vec::new();
            if confianza < SIN_DUDA {
                let (probabilidad, otras) = dudas(inicio, i, &leida);
                // El modelo puede dudar solo entre dos signos que aquí son la misma letra.
                confianza = confianza.max(probabilidad.min(SIN_DUDA));
                for (otra, ventaja) in otras {
                    let otra = normalizar(&otra);
                    if otra != texto && !lecturas.iter().any(|l: &Lectura| l.texto == otra) {
                        lecturas.push(Lectura { texto: otra, ventaja });
                    }
                }
            }
            palabras.push(Palabra {
                texto,
                caja: Rect::desde_bordes(x0, caja.y, x1.max(x0), caja.abajo()),
                confianza,
                estilo: None,
                texto_ocr: None,
                lecturas,
            });
        }
        inicio = if espacio { i + 1 } else { i };
    }
    palabras
}

/// Con más confianza que esta no se buscan otras lecturas de una palabra.
const SIN_DUDA: f32 = 0.9995;

/// Confianza de una palabra: la de su letra menos segura, porque basta una mal leída.
///
/// No cuentan los signos de los extremos ni las comillas: el modelo duda mucho de
/// ellos y casi nunca importan. El 1 se reserva para el texto digital y lo revisado.
fn confianza(letras: &[Letra]) -> f32 {
    let util = |l: &Letra| l.letra.is_alphanumeric();
    let minima = |l: &mut dyn Iterator<Item = &Letra>| l.map(|l| l.confianza).fold(0.9999, f32::min);
    let (Some(a), Some(b)) = (letras.iter().position(util), letras.iter().rposition(util)) else {
        return minima(&mut letras.iter());
    };
    let comilla = |l: &&Letra| matches!(l.letra, '"' | '“' | '”' | '\'' | '‘' | '’' | '°' | 'º');
    minima(&mut letras[a..=b].iter().filter(|l| !comilla(l)))
}

/// El modelo también conoce el chino y a veces usa sus variantes de los signos latinos.
fn a_latino(c: char) -> char {
    match c {
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
        '\u{3000}' => ' ',
        '、' => ',',
        '。' => '.',
        '\u{2019}' => '\'',
        // Letras de otros idiomas que el modelo confunde con las españolas.
        'ł' | 'ĺ' | 'ľ' => 'l',
        'Ł' => 'L',
        'ş' | 'ș' | 'ś' => 's',
        'Ş' | 'Ș' | 'Ś' => 'S',
        'ġ' | 'ğ' => 'g',
        'Ġ' | 'Ğ' => 'G',
        'ţ' | 'ț' | 'ť' => 't',
        'ń' | 'ň' => 'ñ',
        'Ń' | 'Ň' => 'Ñ',
        'ā' | 'ă' | 'ą' => 'a',
        'ę' | 'ė' => 'e',
        'į' => 'i',
        'Ā' | 'Ă' | 'Ą' => 'A',
        'ē' | 'ĕ' | 'ě' => 'é',
        'Ē' | 'Ĕ' | 'Ė' | 'Ę' | 'Ě' => 'É',
        'ī' | 'ĭ' => 'í',
        'Ī' | 'Ĭ' | 'Į' | 'İ' => 'Í',
        'ı' => 'i',
        'ō' | 'ŏ' | 'ő' => 'ó',
        'Ō' | 'Ŏ' | 'Ő' => 'Ó',
        'ū' | 'ŭ' | 'ů' | 'ű' => 'ú',
        'Ū' | 'Ŭ' | 'Ů' | 'Ű' => 'Ú',
        'û' => 'ü',
        // La «γ» griega, por la «y» suelta.
        'γ' => 'y',
        'Û' => 'Ü',
        // Un ideograma en un texto en español es una mancha mal leída.
        '\u{3001}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' => ' ',
        _ => c,
    }
}

/// Corrige detalles que el modelo confunde de forma sistemática en español.
fn normalizar(palabra: &str) -> String {
    match palabra {
        "N°" => return "Nº".into(),
        "n°" => return "nº".into(),
        // En español solo existe la preposición sin tilde.
        "à" => return "a".into(),
        _ => {}
    }
    let letras: Vec<char> = palabra.chars().collect();
    let n = letras.len();
    // «ARTíCULO»: una tilde minúscula entre mayúsculas.
    let mayuscula = |i: Option<usize>| i.and_then(|i| letras.get(i)).is_some_and(|c| c.is_uppercase());
    let arreglar = |(i, &c): (usize, &char)| match c {
        'á' | 'é' | 'í' | 'ó' | 'ú' | 'ñ' | 'ü'
            if mayuscula(Some(i + 1)) && (i == 0 || mayuscula(i.checked_sub(1))) =>
        {
            c.to_uppercase().next().unwrap_or(c)
        }
        // Comillas de cierre al principio de la palabra, o de apertura al final.
        '”' if i == 0 && n > 1 && letras[1].is_alphanumeric() => '“',
        '“' if i > 0 && letras[i - 1] != '(' && letras[i + 1..].iter().all(|c| !c.is_alphanumeric()) => '”',
        _ => c,
    };
    let arreglada: String = letras.iter().enumerate().map(arreglar).collect();
    if es_mayuscula_mal_leida(&letras) { arreglada.to_uppercase() } else { arreglada }
}

/// «CONOCIMIENTOs», «ARTicULO»: una minúscula con la misma forma que la mayúscula.
fn es_mayuscula_mal_leida(letras: &[char]) -> bool {
    let mayusculas = letras.iter().filter(|c| c.is_uppercase()).count();
    let minusculas: Vec<char> = letras.iter().copied().filter(|c| c.is_lowercase()).collect();
    // «ONGs» y «PDFs» son siglas en plural.
    let siglas = minusculas == ['s'] && letras.len() <= 5;
    !siglas
        && mayusculas + minusculas.len() == letras.iter().filter(|c| c.is_alphanumeric()).count()
        && !letras.contains(&'/')
        && !minusculas.is_empty()
        && mayusculas >= 3
        && mayusculas > minusculas.len()
        && minusculas.iter().all(|c| "cijkopsuvwxzíóú".contains(*c))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Letras del mismo ancho que llenan la caja, todas con la misma confianza.
    fn letras(texto: &str, caja: Rect, confianza: f32) -> Vec<Letra> {
        let paso = caja.ancho / texto.chars().count() as f32;
        let letra = |(i, letra)| Letra { letra, x0: caja.x + paso * i as f32, x1: caja.x + paso * (i + 1) as f32, confianza };
        texto.chars().enumerate().map(letra).collect()
    }

    #[test]
    fn separa_palabras_con_sus_cajas() {
        let caja = Rect::desde_bordes(0.0, 0.0, 100.0, 10.0);
        let p = separar_palabras(&letras("el año", caja, 0.9), caja, |_, _, _| (0.0, Vec::new()));
        assert_eq!(p.iter().map(|p| p.texto.as_str()).collect::<Vec<_>>(), ["el", "año"]);
        assert!((p[1].caja.x - 60.17).abs() < 0.01 && (p[1].caja.derecha() - 100.0).abs() < 0.01);
    }

    #[test]
    fn cada_palabra_lleva_la_confianza_de_su_peor_letra() {
        let caja = Rect::desde_bordes(0.0, 0.0, 100.0, 10.0);
        let mut l = letras("el año", caja, 1.0);
        l[4].confianza = 0.4;
        let p = separar_palabras(&l, caja, |_, _, _| (0.0, Vec::new()));
        assert_eq!(p[1].confianza, 0.4);
        l[5].letra = '”';
        l[5].confianza = 0.1;
        assert_eq!(separar_palabras(&l, caja, |_, _, _| (0.0, Vec::new()))[1].confianza, 0.4);
        // El 1 es solo para lo digital y lo revisado.
        assert!(p[0].confianza > 0.99 && p[0].confianza < 1.0);
    }

    #[test]
    fn mide_la_inclinacion() {
        let (pendiente, alto) = inclinacion(&[(0.0, 0.0), (100.0, 5.0), (99.5, 15.0), (-0.5, 10.0)]).unwrap();
        assert!((pendiente - 0.05).abs() < 0.001 && (alto - 10.0).abs() < 0.1);
        assert!(inclinacion(&[(0.0, 0.0), (10.0, 0.0), (10.0, 80.0), (0.0, 80.0)]).is_none());
    }

    #[test]
    fn despega_la_vineta_y_normaliza() {
        let caja = Rect::desde_bordes(0.0, 0.0, 100.0, 10.0);
        let textos = |t: &str| separar_palabras(&letras(t, caja, 1.0), caja, |_, _, _| (0.0, Vec::new())).into_iter().map(|p| p.texto).collect::<Vec<_>>();
        assert_eq!(textos("•Pagar la renta"), ["•", "Pagar", "la", "renta"]);
        assert_eq!(textos("• Pagar"), ["•", "Pagar"]);
        assert_eq!(textos("FACTURA N° 7"), ["FACTURA", "Nº", "7"]);
        assert!(textos("  ").is_empty());
        assert_eq!(textos("ＡÑＯS 438， 中"), ["AÑOS", "438,"]);
        assert_eq!(textos("ARTíCULO árbol íNDICE"), ["ARTÍCULO", "árbol", "ÍNDICE"]);
        assert_eq!(textos("”Los hombre“."), ["“Los", "hombre”."]);
    }
}
