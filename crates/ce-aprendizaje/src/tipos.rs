//! Clasificador por vecinos: un bloque recibe el tipo que el usuario dio a
//! otros con el mismo aspecto.

use ce_modelo::{Bloque, Pagina, TipoBloque, es_marca_lista};
use serde::{Deserialize, Serialize};

/// Distancia máxima para considerar que dos bloques se parecen.
const PARECIDO: f32 = 0.3;
const VECINOS: usize = 5;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EjemploTipo {
    detectado: TipoBloque,
    correcto: TipoBloque,
    aspecto: Vec<f32>,
}

/// Tablas e imágenes llevan datos propios: no basta con cambiarles el nombre.
fn es_texto(t: TipoBloque) -> bool {
    !matches!(t, TipoBloque::Tabla | TipoBloque::Imagen)
}

impl EjemploTipo {
    pub fn nuevo(b: &Bloque, pagina: &Pagina, correcto: TipoBloque) -> Option<Self> {
        let detectado = b.tipo_detectado.unwrap_or(b.tipo);
        (es_texto(detectado) && es_texto(correcto))
            .then(|| Self { detectado, correcto, aspecto: aspecto(b, pagina) })
    }
}

/// Resume el aspecto de un bloque en números entre 0 y 1.
fn aspecto(b: &Bloque, pagina: &Pagina) -> Vec<f32> {
    let mut altos: Vec<f32> = pagina.bloques.iter().flat_map(|b| &b.lineas).map(|l| l.caja.alto).collect();
    altos.sort_by(f32::total_cmp);
    let normal = altos.get(altos.len() / 2).copied().unwrap_or(10.0).max(1.0);
    let letra = b.lineas.iter().map(|l| l.caja.alto).sum::<f32>() / b.lineas.len().max(1) as f32;
    let texto = b.texto();
    let letras = texto.chars().filter(|c| c.is_alphabetic()).count().max(1) as f32;
    let mayusculas = texto.chars().filter(|c| c.is_uppercase()).count() as f32 / letras;
    let cifras = texto.chars().filter(char::is_ascii_digit).count() as f32 / texto.chars().count().max(1) as f32;
    let primera = b.lineas.first().and_then(|l| l.palabras.first());
    let si = |v: bool| if v { 0.5 } else { 0.0 };
    vec![
        b.caja.centro().0 / pagina.ancho,
        b.caja.centro().1 / pagina.alto,
        b.caja.ancho / pagina.ancho,
        (letra / normal / 3.0).min(1.0),
        (b.lineas.len() as f32 / 10.0).min(1.0),
        mayusculas * 0.5,
        cifras * 0.5,
        si(texto.ends_with(['.', ':', ';', ','])),
        si(primera.is_some_and(|p| es_marca_lista(&p.texto))),
        si(b.palabras().any(|p| p.estilo.as_ref().is_some_and(|e| e.negrita))),
    ]
}

/// Tipo aprendido para un bloque, solo si es distinto del detectado.
pub fn predecir(ejemplos: &[&EjemploTipo], b: &Bloque, pagina: &Pagina) -> Option<TipoBloque> {
    if ejemplos.is_empty() || !es_texto(b.tipo) {
        return None;
    }
    let mio = aspecto(b, pagina);
    let mut cerca: Vec<(f32, TipoBloque)> = ejemplos
        .iter()
        .filter(|e| e.detectado == b.tipo)
        .map(|e| {
            let d2: f32 = e.aspecto.iter().zip(&mio).map(|(x, y)| (x - y).powi(2)).sum();
            (d2.sqrt(), e.correcto)
        })
        .filter(|(d, _)| *d < PARECIDO)
        .collect();
    cerca.sort_by(|a, b| a.0.total_cmp(&b.0));
    cerca.truncate(VECINOS);
    // Los más parecidos pesan más; los que dicen «así está bien» también votan.
    let votos = |t: TipoBloque| -> f32 {
        cerca.iter().filter(|(_, c)| *c == t).map(|(d, _)| 1.0 / (d + 0.05)).sum()
    };
    let mejor = cerca.iter().map(|(_, t)| *t).max_by(|a, b| votos(*a).total_cmp(&votos(*b)))?;
    (mejor != b.tipo).then_some(mejor)
}
