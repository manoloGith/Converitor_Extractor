//! Lee renglones con el modelo de reconocimiento y conserva sus dudas.
//!
//! El modelo da, para cada franja del renglón, la probabilidad de cada letra. Además
//! de la lectura más probable se guardan las que casi lo son: con ellas y con el
//! contexto se puede saber después que «caso» era «casa».

use crate::{ErrorOcr, a_latino, error_carga, error_modelo, sesion};
use image::{RgbImage, imageops};
use ndarray::Array4;
use oar_ocr::core::inference::{OrtInfer, TensorInput};
use std::collections::BTreeMap;
use std::path::Path;

/// Altura a la que el modelo espera los renglones, y anchos que admite.
const ALTO: usize = 48;
const ANCHO_MINIMO: usize = 320;
const ANCHO_MAXIMO: usize = 3200;
/// Renglones que se leen a la vez. Con más, la CPU no va más rápida.
const LOTE: usize = 4;
/// Las letras menos probables no se tienen en cuenta.
const PROBABILIDAD_MINIMA: f32 = 1e-4;
const GRUPO: usize = 64;
/// Lecturas que se siguen a la vez y las que se devuelven.
const HAZ: usize = 12;
const MAXIMO_LECTURAS: usize = 8;

/// Una letra leída. Las franjas van de `inicio` a `fin`, sin incluirla.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Marca {
    pub letra: char,
    pub inicio: usize,
    pub fin: usize,
    pub confianza: f32,
}

/// Lo leído en un renglón.
#[derive(Debug, Clone, Default)]
pub struct Renglon {
    pub marcas: Vec<Marca>,
    /// Franjas que ocupa el renglón: el resto es relleno.
    pub largo: f32,
    /// Letras posibles en cada franja y su probabilidad. `None` es que no hay letra.
    franjas: Vec<Vec<(Option<char>, f32)>>,
}

pub struct Lector {
    modelo: OrtInfer,
    /// La primera es la ausencia de letra.
    letras: Vec<char>,
}

impl Lector {
    pub fn nuevo(modelo: &Path, letras: &[String], hilos: usize) -> Result<Self, ErrorOcr> {
        let config = oar_ocr::core::config::ModelInferenceConfig::new().ort_session(sesion(hilos));
        let letras = std::iter::once('\0').chain(letras.iter().filter_map(|l| l.chars().next())).chain([' ']).collect();
        Ok(Self { modelo: OrtInfer::from_config(&config, modelo, None).map_err(error_carga)?, letras })
    }

    /// Lee los renglones, que se dan ya recortados. Los devuelve en el mismo orden.
    pub fn leer(&self, recortes: &[impl AsRef<RgbImage>]) -> Result<Vec<Renglon>, ErrorOcr> {
        let ancho = |i: usize| {
            let (w, h) = recortes[i].as_ref().dimensions();
            ALTO as f32 * w as f32 / h.max(1) as f32
        };
        // Se juntan los de ancho parecido, para no gastar tiempo en el relleno.
        let mut orden: Vec<usize> = (0..recortes.len()).collect();
        orden.sort_by(|&a, &b| ancho(a).total_cmp(&ancho(b)));
        let mut renglones = vec![Renglon::default(); recortes.len()];
        for lote in orden.chunks(LOTE) {
            let mayor = lote.last().map_or(0.0, |&i| ancho(i));
            let total = (mayor as usize).clamp(ANCHO_MINIMO, ANCHO_MAXIMO);
            let mut entrada = Array4::<f32>::zeros((lote.len(), 3, ALTO, total));
            for (n, &i) in lote.iter().enumerate() {
                let propio = (ancho(i).ceil() as usize).clamp(1, total);
                let imagen = imageops::resize(recortes[i].as_ref(), propio as u32, ALTO as u32, imageops::FilterType::Triangle);
                for (x, y, p) in imagen.enumerate_pixels() {
                    // El modelo se entrenó con los colores en orden azul, verde y rojo.
                    for (canal, valor) in [p[2], p[1], p[0]].into_iter().enumerate() {
                        entrada[[n, canal, y as usize, x as usize]] = f32::from(valor) / 127.5 - 1.0;
                    }
                }
            }
            let clases = self.letras.len();
            let largo = |i: usize, pasos: usize| pasos as f32 * ancho(i).ceil().clamp(1.0, total as f32) / total as f32;
            // Se interpreta sin copiar la salida, que ocupa decenas de megas.
            let leidos = self
                .modelo
                .infer_first_output_f32(&[(self.modelo.input_name(), TensorInput::Array4(&entrada))], |forma, datos| {
                    Ok(match *forma {
                        [_, pasos, n] if n == clases && pasos > 0 => {
                            let filas = datos.chunks_exact(pasos * clases);
                            lote.iter().zip(filas).map(|(&i, f)| self.interpretar(f, largo(i, pasos))).collect()
                        }
                        _ => Vec::new(),
                    })
                })
                .map_err(error_modelo)?;
            if leidos.len() != lote.len() {
                return Err(ErrorOcr::Modelo("el modelo de lectura y su lista de letras no coinciden".into()));
            }
            lote.iter().zip(leidos).for_each(|(&i, r)| renglones[i] = r);
        }
        Ok(renglones)
    }

    fn interpretar(&self, filas: &[f32], largo: f32) -> Renglon {
        let mut marcas: Vec<Marca> = Vec::new();
        let mut franjas = Vec::new();
        let mut anterior = 0;
        for (t, fila) in filas.chunks_exact(self.letras.len()).enumerate() {
            let mut mejor = (0, f32::MIN);
            let mut posibles = Vec::new();
            // De las 18.000 letras casi ninguna es posible: se descartan por grupos.
            for (g, grupo) in fila.chunks(GRUPO).enumerate() {
                if !grupo.iter().fold(false, |hay, &p| hay | (p >= PROBABILIDAD_MINIMA)) {
                    continue;
                }
                for (clase, &p) in (g * GRUPO..).zip(grupo) {
                    if p > mejor.1 {
                        mejor = (clase, p);
                    }
                    if p >= PROBABILIDAD_MINIMA {
                        posibles.push(((clase > 0).then(|| a_latino(self.letras[clase])), p));
                    }
                }
            }
            franjas.push(posibles);
            match marcas.last_mut() {
                _ if mejor.0 == 0 => {}
                Some(m) if mejor.0 == anterior => m.fin = t + 1,
                _ => marcas.push(Marca { letra: self.letras[mejor.0], inicio: t, fin: t + 1, confianza: mejor.1 }),
            }
            anterior = mejor.0;
        }
        Renglon { marcas, largo, franjas }
    }
}

impl Renglon {
    /// Probabilidad de que las marcas `desde..hasta` digan `leida`, y las demás lecturas
    /// con el logaritmo de cuánto más probables son. Casi siempre es negativo.
    pub fn dudas(&self, desde: usize, hasta: usize, leida: &str) -> (f32, Vec<(String, f32)>) {
        let inicio = desde.checked_sub(1).map_or(0, |i| self.marcas[i].fin);
        let fin = self.marcas.get(hasta).map_or(self.franjas.len(), |m| m.inicio);
        let lecturas = buscar(self.franjas.get(inicio..fin).unwrap_or_default());
        let Some(base) = lecturas.iter().find(|(t, _)| t == leida).map(|(_, p)| *p) else { return (0.0, Vec::new()) };
        let otras = lecturas.into_iter().filter(|(t, _)| t != leida && !t.is_empty());
        (base, otras.map(|(t, p)| (t, (p / base).ln())).take(MAXIMO_LECTURAS).collect())
    }
}

/// Textos más probables de unas franjas, de más a menos.
///
/// Una misma letra en franjas seguidas es una sola, y para repetirla tiene que haber
/// entre medias una franja sin letra. Por eso cada texto lleva dos probabilidades: la
/// de acabar sin letra y la de acabar en su última letra.
fn buscar(franjas: &[Vec<(Option<char>, f32)>]) -> Vec<(String, f32)> {
    let mut haz: Vec<(String, (f32, f32))> = vec![(String::new(), (1.0, 0.0))];
    for posibles in franjas {
        let mut nuevo: BTreeMap<String, (f32, f32)> = BTreeMap::new();
        for (texto, (sin, con)) in &haz {
            for &(letra, p) in posibles {
                let Some(letra) = letra else {
                    nuevo.entry(texto.clone()).or_default().0 += (sin + con) * p;
                    continue;
                };
                // Un espacio partiría la palabra en dos.
                if letra.is_whitespace() {
                    continue;
                }
                let repetida = texto.ends_with(letra);
                if repetida {
                    nuevo.entry(texto.clone()).or_default().1 += con * p;
                }
                let desde = if repetida { *sin } else { sin + con };
                if desde > 0.0 {
                    nuevo.entry(format!("{texto}{letra}")).or_default().1 += desde * p;
                }
            }
        }
        let suma: f32 = nuevo.values().map(|(a, b)| a + b).sum();
        haz = nuevo.into_iter().map(|(t, (a, b))| (t, (a / suma, b / suma))).collect();
        haz.sort_by(|a, b| (b.1.0 + b.1.1).total_cmp(&(a.1.0 + a.1.1)));
        haz.truncate(HAZ);
    }
    haz.into_iter().map(|(t, (a, b))| (t, a + b)).collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn encuentra_otras_lecturas() {
        let f = |letras: &[(char, f32)]| letras.iter().map(|&(c, p)| ((c != '_').then_some(c), p)).collect::<Vec<_>>();
        let franjas = vec![
            f(&[('_', 1.0)]),
            f(&[('l', 1.0)]),
            f(&[('_', 0.6), ('l', 0.4)]),
            f(&[('l', 0.9), ('i', 0.1)]),
            f(&[('o', 0.7), ('a', 0.3)]),
            f(&[('o', 0.7), ('a', 0.3)]),
        ];
        let lecturas = buscar(&franjas);
        let p = |t: &str| lecturas.iter().find(|l| l.0 == t).map_or(0.0, |l| l.1);
        // «ll» exige una franja en blanco entre las dos.
        assert!((p("llo") - 0.6 * 0.9 * 0.49).abs() < 1e-4, "{lecturas:?}");
        assert!((p("lo") - 0.4 * 0.9 * 0.49).abs() < 1e-4);
        assert!((p("lla") - 0.6 * 0.9 * 0.09).abs() < 1e-4);
        assert_eq!(lecturas[0].0, "llo");
    }
}
