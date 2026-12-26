//! Formas de montar una página en Word.
//!
//! Lo normal es que todo el texto vaya en párrafos seguidos. Un cuadro de texto
//! solo compensa si sin él la página se descoloca, como en un cartel o un mapa.

use super::pagina::{Maqueta, son_columnas_de_texto};
use crate::aspecto::{PaginaVista, es_dibujo};

/// Cuánto se aprietan los huecos y los renglones para no pasar de página.
const APRETAR: [(f32, f32); 3] = [(1.0, 1.0), (0.85, 0.985), (0.6, 0.96)];

/// Una forma de montar la página.
#[derive(Clone, PartialEq, Debug)]
pub struct Plan {
    /// Bloques que van fijos en su sitio en vez de seguidos.
    pub fijos: Vec<bool>,
    nivel: usize,
}

impl Plan {
    pub fn seguido(bloques: usize) -> Self {
        Self { fijos: vec![false; bloques], nivel: 0 }
    }

    pub fn nivel(&self) -> usize {
        self.nivel
    }

    /// Parte que se conserva de los huecos entre párrafos.
    pub fn huecos(&self) -> f32 {
        APRETAR[self.nivel].0
    }

    /// Parte que se conserva de la distancia entre renglones.
    pub fn renglones(&self) -> f32 {
        APRETAR[self.nivel].1
    }
}

/// Formas posibles de una página, de la que menos cuadros usa a la que más.
pub fn candidatos(v: &PaginaVista) -> Vec<Plan> {
    let bloques = &v.pagina.bloques;
    let n = bloques.len();
    let con_texto: Vec<usize> =
        (0..n).filter(|&i| !es_dibujo(&bloques[i]) && (!bloques[i].lineas.is_empty() || bloques[i].tabla.is_some())).collect();
    let maqueta = Maqueta::nueva(bloques);
    let al_lado: Vec<usize> = maqueta.al_lado(&con_texto, &|columnas| son_columnas_de_texto(v, columnas));
    let palabras = |i: usize| bloques[i].palabras().count();

    let mut grupos: Vec<Vec<bool>> = vec![vec![false; n]];
    let mut anadir = |indices: &[usize]| {
        let mut fijos = grupos.last().cloned().unwrap_or_default();
        indices.iter().for_each(|&i| fijos[i] = true);
        if grupos.last() != Some(&fijos) {
            grupos.push(fijos);
        }
    };
    anadir(&maqueta.sueltos(&con_texto));
    anadir(&al_lado.iter().copied().filter(|&i| palabras(i) <= 4).collect::<Vec<_>>());
    anadir(&al_lado);
    anadir(&con_texto);
    let todos = grupos.len() - 1;
    let mut planes = Vec::new();
    for (g, fijos) in grupos.into_iter().enumerate() {
        // Con todo fijo no hay nada que apretar.
        for nivel in 0..if g == todos && g > 0 { 1 } else { APRETAR.len() } {
            planes.push(Plan { fijos: fijos.clone(), nivel });
        }
    }
    planes
}

impl super::Creador<'_> {
    /// Elige cómo montar una página.
    pub fn elegir(&self, v: &PaginaVista, _hay_marginales: bool) -> Plan {
        let planes = candidatos(v);
        let n: usize = std::env::var("CEP").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
        planes[n.min(planes.len() - 1)].clone()
    }
}
