//! Modelos pequeños: árboles de decisión entrenados con `herramientas/entrenar`.
//!
//! No necesitan nada más que este código, y responden en microsegundos.

use crate::formularios::{RASGOS, RASGOS_IMAGEN};
use std::sync::LazyLock;

enum Nodo {
    Hoja(f32),
    Corte { rasgo: usize, umbral: f64, menor: usize, mayor: usize },
}

pub struct Bosque(Vec<Vec<Nodo>>);

const ROTO: &str = "el modelo va dentro del programa y una prueba lo comprueba";

/// Dice si dos tramos vecinos de un formulario son del mismo bloque.
pub static VAN_JUNTOS: LazyLock<Bosque> = LazyLock::new(|| Bosque::leer(include_str!("modelos/van_juntos.txt"), &RASGOS).expect(ROTO));
/// Dice si una zona tomada por imagen es texto.
pub static ES_TEXTO: LazyLock<Bosque> = LazyLock::new(|| Bosque::leer(include_str!("modelos/es_texto.txt"), &RASGOS_IMAGEN).expect(ROTO));

impl Bosque {
    /// Tras un comentario y los nombres de los rasgos, un árbol por párrafo y un nodo por línea.
    fn leer(texto: &str, rasgos: &[&str]) -> Option<Self> {
        // Por líneas, porque en Windows Git puede cambiar los finales de línea.
        let mut lineas = texto.lines().skip(1);
        if !lineas.next()?.split_whitespace().eq(rasgos.iter().copied()) {
            return None;
        }
        let nodo = |linea: &&str| {
            let campos: Vec<&str> = linea.split_whitespace().collect();
            Some(match campos[..] {
                ["=", valor] => Nodo::Hoja(valor.parse().ok()?),
                [rasgo, umbral, menor, mayor] => Nodo::Corte {
                    rasgo: rasgo.parse().ok().filter(|r| *r < rasgos.len())?,
                    umbral: umbral.parse().ok()?,
                    menor: menor.parse().ok()?,
                    mayor: mayor.parse().ok()?,
                },
                _ => return None,
            })
        };
        let lineas: Vec<&str> = lineas.collect();
        lineas.split(|l| l.is_empty()).filter(|a| !a.is_empty()).map(|a| a.iter().map(nodo).collect()).collect::<Option<_>>().map(Self)
    }

    /// Mayor que cero: sí.
    pub fn valor(&self, rasgos: &[f32]) -> f32 {
        let recorrer = |arbol: &Vec<Nodo>| {
            let mut i = 0;
            loop {
                match arbol[i] {
                    Nodo::Hoja(valor) => return valor,
                    Nodo::Corte { rasgo, umbral, menor, mayor } => {
                        i = if f64::from(rasgos[rasgo]) <= umbral { menor } else { mayor };
                    }
                }
            }
        };
        self.0.iter().map(recorrer).sum()
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn los_modelos_se_leen_y_los_nodos_avanzan() {
        for (texto, rasgos) in [(include_str!("modelos/van_juntos.txt"), &RASGOS[..]), (include_str!("modelos/es_texto.txt"), &RASGOS_IMAGEN[..])] {
            let unix = texto.replace("\r\n", "\n");
            for texto in [unix.replace('\n', "\r\n"), unix] {
                let bosque = Bosque::leer(&texto, rasgos).expect("el modelo no corresponde a estos rasgos: hay que volver a entrenar");
                assert!(!bosque.0.is_empty());
                for arbol in &bosque.0 {
                    for (i, nodo) in arbol.iter().enumerate() {
                        if let Nodo::Corte { menor, mayor, .. } = nodo {
                            assert!(i < *menor && menor < mayor && *mayor < arbol.len());
                        }
                    }
                }
            }
        }
    }
}
