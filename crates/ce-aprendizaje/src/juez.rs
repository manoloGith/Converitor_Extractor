//! La red más pequeña posible, una sola neurona, que decide si una corrección
//! propuesta es de fiar. Se reentrena con cada corrección del usuario.

use crate::lexico;
use serde::{Deserialize, Serialize};

const SENALES: usize = 11;
pub type Senales = [f32; SENALES];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Juez {
    pesos: Senales,
}

/// Una propuesta de cambio y lo que se sabe de ella.
pub struct Propuesta<'a> {
    pub leida: &'a str,
    pub nueva: &'a str,
    /// Confianza del OCR en la palabra leída.
    pub confianza: f32,
    /// Veces que esa confusión de letras resultó cierta y falsa.
    pub votos: (u32, u32),
    /// Usos en el vocabulario del usuario de la palabra leída y de la nueva.
    pub usos: (u32, u32),
    /// Frecuencia de la mejor de las demás propuestas.
    pub rival: f32,
}

/// Frecuencia de una palabra, en log10, contando los usos propios.
pub fn frecuencia(palabra: &str, propios: u32) -> f32 {
    let general = lexico::frecuencia(&palabra.to_lowercase()).unwrap_or(lexico::DESCONOCIDA);
    // Diez usos propios valen como una palabra corriente del idioma.
    let propia = if propios > 0 { -6.0 + (propios as f32).log10() } else { lexico::DESCONOCIDA };
    general.max(propia)
}

pub fn sin_tildes(t: &str) -> String {
    let quitar = |c| match c {
        'á' => 'a',
        'é' => 'e',
        'í' => 'i',
        'ó' => 'o',
        'ú' | 'ü' => 'u',
        _ => c,
    };
    t.to_lowercase().chars().map(quitar).collect()
}

impl Propuesta<'_> {
    pub fn senales(&self) -> Senales {
        let si = |v: bool| if v { 1.0 } else { 0.0 };
        let (antes, despues) = (frecuencia(self.leida, self.usos.0), frecuencia(self.nueva, self.usos.1));
        let largo = self.leida.chars().count();
        let tilde = sin_tildes(self.leida) == sin_tildes(self.nueva);
        let mayusculas = !self.leida.chars().any(char::is_lowercase);
        let nombre = !mayusculas && self.leida.chars().next().is_some_and(char::is_uppercase);
        let (ciertas, falsas) = (self.votos.0 as f32 + 0.5, self.votos.1 as f32 + 0.5);
        [
            1.0,
            (despues - antes) / 3.0,
            si(antes > lexico::DESCONOCIDA),
            ((1.0 - self.confianza).max(0.0) + 0.01).log10() + 1.0,
            (ciertas / falsas).log10(),
            si(tilde),
            si(tilde && mayusculas),
            si(nombre),
            largo as f32 / 10.0,
            si(mayusculas && largo <= 4),
            (despues - self.rival) / 3.0,
        ]
    }
}

impl Juez {
    /// Probabilidad de que la propuesta sea correcta. Suma lo aprendido por `base`.
    pub fn probabilidad(&self, base: Option<&Juez>, s: &Senales) -> f32 {
        let suma = |j: &Juez| j.pesos.iter().zip(s).map(|(p, s)| p * s).sum::<f32>();
        1.0 / (1.0 + (-(suma(self) + base.map_or(0.0, suma))).exp())
    }

    /// Da un paso hacia la respuesta correcta.
    pub fn ajustar(&mut self, base: Option<&Juez>, s: &Senales, correcta: bool, paso: f32) {
        let error = if correcta { 1.0 } else { 0.0 } - self.probabilidad(base, s);
        for (p, s) in self.pesos.iter_mut().zip(s) {
            *p += paso * error * s;
        }
    }

    /// Acerca los pesos a cero, para no fiarse de más de pocos ejemplos.
    pub fn moderar(&mut self, cantidad: f32) {
        self.pesos.iter_mut().for_each(|p| *p *= 1.0 - cantidad);
    }
}
