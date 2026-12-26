//! Reconocer una página igual a otra y pasar posiciones de una a otra.

use crate::alinear::{Ajuste, Ancla, ajustar, elegir_anclas};
use crate::plantilla::PaginaModelo;
use crate::texto::fichas;
use ce_modelo::{Pagina, Rect};

/// Cómo se coloca una página modelo encima de otra.
pub struct Encaje(Ajuste);

impl Encaje {
    /// Parte de las palabras de referencia que aparecen en su sitio, de 0 a 1.
    pub fn parecido(&self) -> f32 {
        self.0.parecido
    }

    /// Número de palabras de referencia que aparecen en su sitio.
    pub fn coincidencias(&self) -> usize {
        self.0.halladas.iter().filter(|h| **h).count()
    }

    /// Lleva un recuadro del modelo a la página.
    pub fn rect(&self, r: &Rect) -> Rect {
        self.0.movimiento.rect(r)
    }

    pub fn punto(&self, p: (f32, f32)) -> (f32, f32) {
        self.0.movimiento.punto(p)
    }
}

impl PaginaModelo {
    /// Toma como referencia las palabras de la página que caen fuera de `zonas`.
    pub fn de(pagina: &Pagina, zonas: &[Rect]) -> Self {
        Self { numero: pagina.numero, ancho: pagina.ancho, alto: pagina.alto, anclas: elegir_anclas(&fichas(pagina), zonas) }
    }

    /// Busca cómo encaja en otra página. `None` si no se parecen.
    pub fn encajar(&self, pagina: &Pagina) -> Option<Encaje> {
        ajustar(&self.anclas, &fichas(pagina), pagina.alto).map(Encaje)
    }

    /// Se queda solo con las referencias que también estaban en otra página igual: las
    /// demás eran datos. `encaje` coloca esa otra página sobre esta.
    ///
    /// Si quedan menos de `minimo`, no cambia nada.
    pub fn afinar(&mut self, otra: &PaginaModelo, encaje: &Encaje, minimo: usize) {
        let comunes: Vec<(&str, (f32, f32))> = otra.anclas.iter().zip(&encaje.0.halladas).filter(|(_, h)| **h).map(|(a, _)| (a.texto.as_str(), encaje.punto((a.x, a.y)))).collect();
        let fija = |a: &Ancla| comunes.iter().any(|(t, (x, y))| *t == a.texto && (x - a.x).hypot(y - a.y) < 0.01 * self.alto);
        let fijas: Vec<Ancla> = self.anclas.iter().filter(|a| fija(a)).cloned().collect();
        if fijas.len() >= minimo {
            self.anclas = fijas;
        }
    }
}
