//! Modelo que calcula cuánto se parecerá al original una página ya montada.
//!
//! Son unos cientos de árboles de decisión pequeños, entrenados con PDF reales:
//! cada página se escribió de todas las formas, se abrió con LibreOffice y se
//! comparó con el original (`herramientas/entrenar`). No necesita nada más que
//! este código, y responde en microsegundos.

use super::plan::RASGOS;
use std::sync::LazyLock;

enum Nodo {
    Hoja(f32),
    Corte { rasgo: usize, umbral: f64, menor: usize, mayor: usize },
}

static ARBOLES: LazyLock<Vec<Vec<Nodo>>> =
    LazyLock::new(|| leer(include_str!("modelo.txt")).expect("el modelo va dentro del programa y una prueba lo comprueba"));

/// Tras un comentario y los nombres de los rasgos, un árbol por párrafo y un nodo por línea.
fn leer(texto: &str) -> Option<Vec<Vec<Nodo>>> {
    let (cabecera, arboles) = texto.split_once('\n')?.1.split_once('\n')?;
    if !cabecera.split_whitespace().eq(RASGOS) {
        return None;
    }
    let nodo = |linea: &str| {
        let campos: Vec<&str> = linea.split_whitespace().collect();
        Some(match campos[..] {
            ["=", valor] => Nodo::Hoja(valor.parse().ok()?),
            [rasgo, umbral, menor, mayor] => Nodo::Corte {
                rasgo: rasgo.parse().ok().filter(|r| *r < RASGOS.len())?,
                umbral: umbral.parse().ok()?,
                menor: menor.parse().ok()?,
                mayor: mayor.parse().ok()?,
            },
            _ => return None,
        })
    };
    arboles.trim().split("\n\n").map(|a| a.lines().map(nodo).collect()).collect()
}

/// Parecido con el original, comparado con el de la página toda en cuadros de texto.
pub fn parecido(rasgos: &[f32; RASGOS.len()]) -> f32 {
    ARBOLES.iter().map(|arbol| {
        let mut i = 0;
        loop {
            match arbol[i] {
                Nodo::Hoja(valor) => return valor,
                Nodo::Corte { rasgo, umbral, menor, mayor } => {
                    i = if f64::from(rasgos[rasgo]) <= umbral { menor } else { mayor };
                }
            }
        }
    }).sum()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_modelo_se_lee_y_los_nodos_avanzan() {
        let arboles = leer(include_str!("modelo.txt")).expect("modelo.txt no corresponde a estos rasgos: hay que volver a entrenar");
        assert!(!arboles.is_empty());
        for arbol in &arboles {
            for (i, nodo) in arbol.iter().enumerate() {
                if let Nodo::Corte { menor, mayor, .. } = nodo {
                    assert!(i < *menor && menor < mayor && *mayor < arbol.len());
                }
            }
        }
    }
}
