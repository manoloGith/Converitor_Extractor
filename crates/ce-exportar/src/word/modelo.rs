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
    // Por líneas, porque en Windows Git puede cambiar los finales de línea.
    let mut lineas = texto.lines().skip(1);
    if !lineas.next()?.split_whitespace().eq(RASGOS) {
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
    let lineas: Vec<&str> = lineas.collect();
    lineas.split(|l| l.is_empty()).filter(|a| !a.is_empty()).map(|a| a.iter().map(|l| nodo(l)).collect()).collect()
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
    fn se_lee_igual_con_finales_de_linea_de_windows() {
        let unix = include_str!("modelo.txt").replace("\r\n", "\n");
        let nodos = |texto: &str| leer(texto).map(|a| a.iter().map(Vec::len).collect::<Vec<_>>());
        assert!(nodos(&unix).is_some_and(|n| n.len() > 1));
        assert_eq!(nodos(&unix), nodos(&unix.replace('\n', "\r\n")));
    }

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
