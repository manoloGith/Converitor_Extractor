//! La red más pequeña posible, una sola neurona, que puntúa cada corrección
//! propuesta. Se reentrena con cada corrección del usuario.
//!
//! Las propuestas para una palabra compiten entre sí y con dejarla como está.

use crate::lexico;
use serde::{Deserialize, Serialize};

const SENALES: usize = 16;
pub type Senales = [f32; SENALES];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Juez {
    /// Un peso por señal. Vacío es todo ceros.
    pesos: Vec<f32>,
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
    /// Logaritmo de cuánto más probable es la nueva según el OCR, si se sabe.
    pub ventaja: Option<f32>,
    /// Cuánto mejor encaja la nueva con las palabras de al lado.
    pub encaje: f32,
    /// Si el documento pone las tildes, en logaritmo.
    pub tildes: f32,
}

/// Frecuencia de una palabra, en log10, contando los usos propios.
pub fn frecuencia(palabra: &str, propios: u32) -> f32 {
    let general = lexico::uso(&palabra.to_lowercase()).unwrap_or(lexico::DESCONOCIDA);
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
        let pone = sin_tildes(self.leida) == self.leida.to_lowercase();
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
            si(lexico::en_diccionario(&self.nueva.to_lowercase())) - si(lexico::en_diccionario(&self.leida.to_lowercase())),
            self.ventaja.unwrap_or(0.0) / 4.0,
            self.encaje / 4.0,
            si(self.leida.contains(|c: char| c.is_ascii_digit())),
            if tilde { self.tildes / 2.0 * if pone { 1.0 } else { -1.0 } } else { 0.0 },
            si(tilde && !pone),
        ]
    }
}

impl Juez {
    fn puntos(&self, s: &Senales) -> f32 {
        self.pesos.iter().zip(s).map(|(p, s)| p * s).sum()
    }

    /// Probabilidad de que cada propuesta sea la correcta. Lo que falta hasta 1 es la de
    /// que la palabra ya esté bien. Suma lo aprendido por `base`.
    pub fn probabilidades(&self, base: Option<&Juez>, propuestas: &[Senales]) -> Vec<f32> {
        let puntos = propuestas.iter().map(|s| self.puntos(s) + base.map_or(0.0, |b| b.puntos(s)));
        let pesos: Vec<f32> = puntos.map(|p| p.clamp(-30.0, 30.0).exp()).collect();
        let total = 1.0 + pesos.iter().sum::<f32>();
        pesos.into_iter().map(|p| p / total).collect()
    }

    /// Da un paso hacia la respuesta correcta, que es una de las propuestas o ninguna.
    pub fn ajustar(&mut self, base: Option<&Juez>, propuestas: &[Senales], correcta: Option<usize>, paso: f32) {
        let probabilidades = self.probabilidades(base, propuestas);
        self.pesos.resize(SENALES, 0.0);
        for (i, (senales, probabilidad)) in propuestas.iter().zip(probabilidades).enumerate() {
            let error = if correcta == Some(i) { 1.0 } else { 0.0 } - probabilidad;
            for (p, s) in self.pesos.iter_mut().zip(senales) {
                *p += paso * error * s;
            }
        }
    }

    /// Aprende de muchas palabras: las señales de sus propuestas y cuál es la correcta.
    pub fn entrenar(&mut self, casos: &[(Vec<Senales>, Option<usize>)]) {
        for vuelta in 0..40 {
            let paso = 0.02 / (1.0 + vuelta as f32 / 4.0);
            for (senales, buena) in casos {
                self.ajustar(None, senales, *buena, paso);
            }
            // Acerca los pesos a cero, para no fiarse de más de pocos ejemplos.
            self.pesos.iter_mut().for_each(|p| *p *= 0.999);
        }
    }

    /// Olvida lo aprendido con una versión que miraba otras señales.
    pub fn descartar_si_es_antiguo(&mut self) {
        if self.pesos.len() != SENALES {
            self.pesos.clear();
        }
    }
}
