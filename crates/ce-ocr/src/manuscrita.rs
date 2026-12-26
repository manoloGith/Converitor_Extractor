//! Segunda lectura de los renglones dudosos, con un modelo que conoce la letra manuscrita.
//!
//! El modelo principal está hecho para texto impreso. Este pesa 13 MB, es más lento y
//! solo se carga cuando aparece un renglón que el otro no lee con seguridad.

use crate::{ENTORNO, ErrorOcr, error_carga, error_modelo};
use image::{RgbImage, imageops};
use ort::session::Session;
use ort::value::Tensor;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

/// Nombre del modelo en la carpeta de modelos. Si no está, no hay segunda lectura.
pub const MODELO: &str = "htr-small-fp32.onnx";

/// Por debajo de esta confianza se lee otra vez.
pub(crate) const DUDOSO: f32 = 0.9;
/// Lo leído a mano siempre queda señalado para que alguien lo revise.
const CONFIANZA_MAXIMA: f32 = 0.79;

/// Alto con el que trabaja el modelo y margen blanco que espera a los lados.
const ALTO: usize = 96;
const MARGEN: usize = 16;

/// Lo leído en un renglón.
#[derive(Debug, Clone, Default)]
pub(crate) struct Lectura {
    pub texto: String,
    pub confianza: f32,
    /// Principio y final de cada letra, de 0 a 1 a lo largo del renglón.
    pub bordes: Vec<(f32, f32)>,
}

pub(crate) struct LectorManuscrito {
    ruta: PathBuf,
    hilos: usize,
    sesion: Mutex<Option<Session>>,
    /// Letra de cada clase del modelo. Solo las latinas: conoce otras nueve escrituras.
    letras: Vec<Option<char>>,
}

impl LectorManuscrito {
    /// `None` si el modelo no está descargado.
    pub fn nuevo(ruta: PathBuf, hilos: usize) -> Option<Self> {
        if !ruta.is_file() {
            return None;
        }
        let mut letras = Vec::new();
        for linea in include_str!("manuscrita_letras.txt").lines() {
            let (clase, letra) = linea.split_once('\t')?;
            let clase: usize = clase.parse().ok()?;
            letras.resize(letras.len().max(clase + 1), None);
            letras[clase] = u32::from_str_radix(letra, 16).ok().and_then(char::from_u32);
        }
        Some(Self { ruta, hilos, sesion: Mutex::new(None), letras })
    }

    /// Lee un renglón a partir de sus esquinas en la imagen.
    pub fn leer(&self, imagen: &RgbImage, esquinas: &[(f32, f32)]) -> Result<Lectura, ErrorOcr> {
        let Some(renglon) = recortar(imagen, esquinas) else { return Ok(Lectura::default()) };
        let ancho = renglon.width() as usize + 2 * MARGEN;
        // En negativo: la tinta, clara, y el papel, negro.
        let mut datos = vec![0.0f32; 3 * ALTO * ancho];
        for (x, y, p) in renglon.enumerate_pixels() {
            for canal in 0..3 {
                datos[(canal * ALTO + y as usize) * ancho + x as usize + MARGEN] = 1.0 - f32::from(p[canal]) / 255.0;
            }
        }
        let mut sesion = self.sesion.lock().unwrap_or_else(PoisonError::into_inner);
        if sesion.is_none() {
            *sesion = Some(self.abrir()?);
        }
        let Some(sesion) = sesion.as_mut() else { return Ok(Lectura::default()) };
        let entrada = Tensor::from_array(([1, 3, ALTO, ancho], datos)).map_err(error_modelo)?;
        let salida = sesion.run(ort::inputs![entrada]).map_err(error_modelo)?;
        let (forma, valores) = salida[0].try_extract_tensor::<f32>().map_err(error_modelo)?;
        let &[_, clases, pasos] = &forma[..] else { return Ok(Lectura::default()) };
        Ok(self.descifrar(valores, clases as usize, pasos as usize, ancho))
    }

    fn abrir(&self) -> Result<Session, ErrorOcr> {
        let entorno = ENTORNO.get().ok_or_else(|| ErrorOcr::Biblioteca("falta llamar a «iniciar»".into()))?;
        Session::builder(entorno)
            .map_err(error_carga)?
            .with_intra_threads(self.hilos.max(1))
            .map_err(error_carga)?
            .with_memory_pattern(false)
            .map_err(error_carga)?
            .commit_from_file(&self.ruta)
            .map_err(error_carga)
    }

    /// Junta las letras repetidas en pasos seguidos. La clase 0 separa unas de otras.
    fn descifrar(&self, valores: &[f32], clases: usize, pasos: usize, ancho: usize) -> Lectura {
        let mut letras: Vec<char> = Vec::new();
        let mut centros: Vec<f32> = Vec::new();
        let (mut suma, mut cuantas) = (0.0, 0);
        let mut anterior = 0;
        for t in 0..pasos {
            let conocida = |c: &usize| *c == 0 || self.letras.get(*c).is_some_and(Option::is_some);
            let mejor = (0..clases).filter(conocida).max_by(|a, b| valores[a * pasos + t].total_cmp(&valores[b * pasos + t]));
            let clase = mejor.unwrap_or(0);
            if clase != 0 && clase != anterior {
                suma += valores[clase * pasos + t];
                cuantas += 1;
                match (self.letras[clase], letras.last_mut()) {
                    // Las tildes van sueltas, detrás de su letra.
                    (Some(tilde @ '\u{300}'..='\u{36f}'), ultima) => {
                        if let Some(l) = ultima {
                            *l = con_tilde(*l, tilde);
                        }
                    }
                    (Some(letra), _) => {
                        letras.push(letra);
                        centros.push((t as f32 + 0.5) / pasos as f32 * ancho as f32);
                    }
                    (None, _) => {}
                }
            }
            anterior = clase;
        }
        let util = (ancho - 2 * MARGEN).max(1) as f32;
        let parte = |x: f32| ((x - MARGEN as f32) / util).clamp(0.0, 1.0);
        let medio = |i: usize| (centros[i - 1] + centros[i]) / 2.0;
        let n = centros.len();
        let bordes = (0..n)
            .map(|i| {
                let (x0, x1) = (if i == 0 { 0.0 } else { parte(medio(i)) }, if i + 1 == n { 1.0 } else { parte(medio(i + 1)) });
                (x0, x1)
            })
            .collect();
        Lectura { texto: letras.into_iter().collect(), confianza: suma / cuantas.max(1) as f32, bordes }
    }
}

/// Lee como `primera` o como `segunda`: la que parezca mejor.
pub(crate) fn elegir(primera: &str, confianza: f32, segunda: Lectura) -> Option<Lectura> {
    let cifras = |t: &str| t.chars().filter(char::is_ascii_digit).collect::<String>();
    let t = segunda.texto.trim();
    let alfabeticas: Vec<char> = t.chars().filter(|c| c.is_alphabetic()).flat_map(char::to_lowercase).collect();
    let signos = t.chars().filter(|c| !c.is_whitespace() && *c != '.').count();
    let mut distintas = alfabeticas.clone();
    distintas.sort_unstable();
    distintas.dedup();
    // Una fila de círculos o un cero con barra también se leen «oooo» o «e».
    let es_texto = distintas.len() >= 3 && alfabeticas.len() * 2 >= signos && t.chars().count() * 5 >= primera.trim().chars().count() * 2;
    let segura = segunda.confianza > confianza.max(if primera.trim().is_empty() { 0.7 } else { 0.6 });
    // Un número dudoso no se cambia por otro igual de dudoso.
    let mismas_cifras = cifras(primera).is_empty() || cifras(primera) == cifras(t);
    // Este modelo confunde más las mayúsculas y los espacios: si solo cambia eso, no aporta nada.
    let sin_espacios = |t: &str| t.split_whitespace().collect::<String>().to_lowercase();
    let distinta = sin_espacios(primera) != sin_espacios(t) || t.split_whitespace().count() > primera.split_whitespace().count();
    (es_texto && segura && mismas_cifras && distinta).then(|| Lectura { confianza: segunda.confianza.min(CONFIANZA_MAXIMA), ..segunda })
}

/// Endereza un renglón y lo deja con el alto del modelo.
fn recortar(imagen: &RgbImage, esquinas: &[(f32, f32)]) -> Option<RgbImage> {
    let &[a, b, c, d] = esquinas else { return None };
    let largo = |p: (f32, f32), q: (f32, f32)| (q.0 - p.0).hypot(q.1 - p.1);
    let (ancho, alto) = (largo(a, b).max(largo(d, c)), largo(a, d).max(largo(b, c)));
    // El texto vertical no se lee aquí.
    if alto < 6.0 || ancho < alto || b.0 <= a.0 {
        return None;
    }
    let nuevo = ((ancho * ALTO as f32 / alto).round() as u32).clamp(16, 4000);
    // Se copia a su tamaño y luego se cambia con filtro, para no perder trazos finos.
    let (w, h) = (ancho.ceil() as u32, alto.ceil() as u32);
    let recta = RgbImage::from_fn(w, h, |x, y| {
        let (u, v) = ((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
        let mezcla = |p: (f32, f32), q: (f32, f32), t: f32| (p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t);
        let (x, y) = mezcla(mezcla(a, b, u), mezcla(d, c, u), v);
        let (x, y) = (x.clamp(0.0, imagen.width() as f32 - 1.0), y.clamp(0.0, imagen.height() as f32 - 1.0));
        imageops::interpolate_bilinear(imagen, x, y).unwrap_or(image::Rgb([255; 3]))
    });
    Some(imageops::resize(&recta, nuevo, ALTO as u32, imageops::FilterType::Triangle))
}

/// Las letras con signo del español. En las demás se deja la letra sola.
fn con_tilde(letra: char, tilde: char) -> char {
    let (bases, juntas) = match tilde {
        '\u{301}' | '\u{300}' => ("aeiouAEIOU", "áéíóúÁÉÍÓÚ"),
        '\u{303}' | '\u{304}' => ("nN", "ñÑ"),
        '\u{308}' => ("uU", "üÜ"),
        '\u{327}' => ("cC", "çÇ"),
        _ => return letra,
    };
    bases.chars().position(|b| b == letra).and_then(|i| juntas.chars().nth(i)).unwrap_or(letra)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn lectura(texto: &str, confianza: f32) -> Lectura {
        Lectura { texto: texto.into(), confianza, bordes: Vec::new() }
    }

    #[test]
    fn elige_solo_si_mejora() {
        let elegida = |a: &str, ca: f32, b: &str, cb: f32| elegir(a, ca, lectura(b, cb)).map(|l| l.confianza);
        assert_eq!(elegida("Teade las lmas", 0.59, "tema de las líneas", 0.91), Some(CONFIANZA_MAXIMA));
        assert_eq!(elegida("", 0.0, "no la van a arreglar", 0.75), Some(0.75));
        // Menos segura, un cero con barra, unos círculos, solo otras mayúsculas, un trozo y unas cifras cambiadas.
        for (a, ca, b, cb) in [
            ("JUNTA MUNICIPAL", 0.8, "Junzo", 0.7),
            ("0", 0.6, "e", 0.95),
            ("0000", 0.4, "oooo", 0.8),
            ("O Tarde", 0.88, "Otarde", 0.9),
            ("Universidad central", 0.4, "la u", 0.6),
            ("quitan la 81 y 29", 0.77, "quitar la 81 y 89", 0.9),
        ] {
            assert_eq!(elegida(a, ca, b, cb), None, "{b}");
        }
    }

    #[test]
    fn descifra_letras_repetidas_y_tildes() {
        let lector = LectorManuscrito { ruta: PathBuf::new(), hilos: 1, sesion: Mutex::new(None), letras: vec![None, Some('l'), Some('a'), Some('\u{301}'), None] };
        // «l l», hueco, «l», «a» y su tilde. La clase 4 es de otra escritura.
        let orden = [1, 1, 0, 1, 2, 3];
        let mut valores = vec![0.0; 5 * orden.len()];
        for (t, &c) in orden.iter().enumerate() {
            valores[c * orden.len() + t] = 0.8;
            valores[4 * orden.len() + t] = 0.9;
        }
        let l = lector.descifrar(&valores, 5, orden.len(), 632);
        assert_eq!(l.texto, "llá");
        assert_eq!(l.bordes.len(), 3);
        assert!((l.confianza - 0.8).abs() < 1e-6 && l.bordes[0].0 == 0.0 && l.bordes[2].1 == 1.0);
        assert!(l.bordes.windows(2).all(|b| b[0].1 == b[1].0));
    }
}
