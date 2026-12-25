//! Encaja la página de una plantilla sobre otra página del mismo impreso.
//!
//! Un escaneado sale desplazado, algo girado o a otro tamaño. Se comparan las
//! palabras impresas de las dos páginas y se busca el movimiento que hace
//! coincidir más.

use crate::texto::{Ficha, clave, se_parecen};
use ce_modelo::Rect;
use serde::{Deserialize, Serialize};

/// Palabra de referencia de la plantilla.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ancla {
    pub texto: String,
    /// Centro de la palabra, en puntos.
    pub x: f32,
    pub y: f32,
}

const MAX_ANCLAS: usize = 150;

/// Elige como referencia las palabras menos repetidas, sin cifras y fuera de los recuadros.
pub(crate) fn elegir_anclas(fichas: &[Ficha], zonas: &[Rect]) -> Vec<Ancla> {
    let repetida = |c: &str| fichas.iter().filter(|f| f.clave == c).count();
    let mut candidatas: Vec<(usize, &Ficha)> = fichas
        .iter()
        .filter(|f| f.clave.chars().count() >= 3 && f.clave.chars().all(char::is_alphabetic))
        .filter(|f| !zonas.iter().any(|z| f.caja.interseccion(z) > 0.0))
        .map(|f| (repetida(&f.clave), f))
        .filter(|(n, _)| *n <= 4)
        .collect();
    candidatas.sort_by_key(|(n, _)| *n);
    // En una página muy llena, se toman repartidas en lugar de las primeras.
    let paso = (candidatas.len() as f32 / MAX_ANCLAS as f32).max(1.0);
    (0..candidatas.len().min(MAX_ANCLAS))
        .map(|i| candidatas[(i as f32 * paso) as usize].1)
        .map(|f| Ancla { texto: f.clave.clone(), x: f.caja.centro().0, y: f.caja.centro().1 })
        .collect()
}

/// Movimiento de la plantilla a la página: `x' = a·x + c·y + e`, `y' = b·x + d·y + f`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Movimiento([f32; 6]);

impl Movimiento {
    pub fn escala(x: f32, y: f32) -> Self {
        Self([x, 0.0, 0.0, y, 0.0, 0.0])
    }

    pub fn punto(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let [a, b, c, d, e, f] = self.0;
        (a * x + c * y + e, b * x + d * y + f)
    }

    pub fn rect(&self, r: &Rect) -> Rect {
        let (x, y) = self.punto(r.centro());
        let [a, b, c, d, ..] = self.0;
        let (ancho, alto) = (r.ancho * a.hypot(b), r.alto * c.hypot(d));
        Rect { x: x - ancho / 2.0, y: y - alto / 2.0, ancho, alto }
    }

    /// Gira, escala por igual y desplaza para llevar dos puntos a otros dos.
    fn de_dos(p: [(f32, f32); 2], q: [(f32, f32); 2]) -> Option<Self> {
        let (u, v) = ((p[1].0 - p[0].0, p[1].1 - p[0].1), (q[1].0 - q[0].0, q[1].1 - q[0].1));
        let n = u.0 * u.0 + u.1 * u.1;
        if n < 60.0 * 60.0 {
            return None;
        }
        let (a, b) = ((u.0 * v.0 + u.1 * v.1) / n, (u.0 * v.1 - u.1 * v.0) / n);
        // Las páginas ya vienen enderezadas: solo queda un giro pequeño.
        let escala = a.hypot(b);
        if !(0.4..2.5).contains(&escala) || b.abs() > 0.12 * escala || a < 0.0 {
            return None;
        }
        Some(Self([a, b, -b, a, q[0].0 - a * p[0].0 + b * p[0].1, q[0].1 - b * p[0].0 - a * p[0].1]))
    }
}

type Pareja = ((f32, f32), (f32, f32));

pub(crate) struct Ajuste {
    pub movimiento: Movimiento,
    /// Parte de las anclas que aparecen en su sitio, de 0 a 1.
    pub parecido: f32,
    /// Qué anclas aparecen.
    pub halladas: Vec<bool>,
}

/// Busca cómo encajar las anclas en la página. `None` si no se parece.
pub(crate) fn ajustar(anclas: &[Ancla], fichas: &[Ficha], alto: f32) -> Option<Ajuste> {
    let mut parejas: Vec<(usize, Pareja)> = Vec::new();
    for (i, a) in anclas.iter().enumerate() {
        let centro = |f: &Ficha| (i, ((a.x, a.y), f.caja.centro()));
        let mut iguales: Vec<_> = fichas.iter().filter(|f| f.clave == a.texto).map(centro).collect();
        if iguales.is_empty() {
            iguales = fichas.iter().filter(|f| se_parecen(&f.clave, &a.texto)).map(centro).collect();
        }
        // Una palabra muy repetida no orienta.
        if iguales.len() <= 6 {
            parejas.extend(iguales);
        }
    }
    let tolerancia = alto * 0.01;
    let aciertos = |m: &Movimiento, tolerancia: f32| -> Vec<Option<Pareja>> {
        let mut v: Vec<Option<(f32, Pareja)>> = vec![None; anclas.len()];
        for &(i, (p, q)) in &parejas {
            let (x, y) = m.punto(p);
            let d = (x - q.0).hypot(y - q.1);
            if d < tolerancia && v[i].is_none_or(|(antes, _)| d < antes) {
                v[i] = Some((d, (p, q)));
            }
        }
        v.into_iter().map(|o| o.map(|(_, p)| p)).collect()
    };
    let cuenta = |v: &[Option<Pareja>]| v.iter().flatten().count();

    let mut mejor: Option<(usize, Movimiento)> = None;
    // Con muchas parejas se prueba una parte, siempre la misma.
    let total = parejas.len() * parejas.len().saturating_sub(1) / 2;
    let salto = (total / 6000).max(1);
    let mut turno = 0;
    for i in 0..parejas.len() {
        for j in i + 1..parejas.len() {
            turno += 1;
            if turno % salto != 0 || parejas[i].0 == parejas[j].0 {
                continue;
            }
            let (a, b) = (parejas[i].1, parejas[j].1);
            let Some(m) = Movimiento::de_dos([a.0, b.0], [a.1, b.1]) else { continue };
            let n = cuenta(&aciertos(&m, tolerancia));
            if mejor.is_none_or(|(antes, _)| n > antes) {
                mejor = Some((n, m));
            }
        }
    }
    let (n, mut movimiento) = mejor?;
    // Con pocas coincidencias se exige que sean casi todas las que podía haber.
    if n < 4 && (n < 3 || n * 2 < anclas.len()) {
        return None;
    }
    for _ in 0..3 {
        let dentro: Vec<Pareja> = aciertos(&movimiento, tolerancia).into_iter().flatten().collect();
        movimiento = minimos_cuadrados(&dentro).unwrap_or(movimiento);
    }
    let halladas: Vec<bool> = aciertos(&movimiento, tolerancia).iter().map(Option::is_some).collect();
    let parecido = halladas.iter().filter(|h| **h).count() as f32 / anclas.len() as f32;
    Some(Ajuste { movimiento, parecido, halladas })
}

/// Mejor movimiento para todas las parejas. Si hay bastantes y bien repartidas,
/// admite que el papel se haya estirado de forma distinta a lo ancho y a lo alto.
fn minimos_cuadrados(parejas: &[Pareja]) -> Option<Movimiento> {
    let n = parejas.len() as f32;
    if parejas.len() < 3 {
        return None;
    }
    let media = |f: fn(&Pareja) -> f32| parejas.iter().map(f).sum::<f32>() / n;
    let (px, py) = (media(|p| p.0.0), media(|p| p.0.1));
    let (qx, qy) = (media(|p| p.1.0), media(|p| p.1.1));
    let (mut xx, mut yy, mut xy) = (0.0, 0.0, 0.0);
    let (mut xu, mut yu, mut xv, mut yv) = (0.0, 0.0, 0.0, 0.0);
    for &((x, y), (u, v)) in parejas {
        let (x, y, u, v) = (x - px, y - py, u - qx, v - qy);
        xx += x * x;
        yy += y * y;
        xy += x * y;
        xu += x * u;
        yu += y * u;
        xv += x * v;
        yv += y * v;
    }
    let det = xx * yy - xy * xy;
    let repartidas = parejas.len() >= 10 && (xx / n).sqrt() > 60.0 && (yy / n).sqrt() > 60.0;
    let (a, b, c, d) = if repartidas && det > 0.1 * xx * yy {
        let (a, c) = ((xu * yy - yu * xy) / det, (yu * xx - xu * xy) / det);
        let (b, d) = ((xv * yy - yv * xy) / det, (yv * xx - xv * xy) / det);
        (a, b, c, d)
    } else {
        let (a, b) = ((xu + yv) / (xx + yy), (xv - yu) / (xx + yy));
        (a, b, -b, a)
    };
    let m = [a, b, c, d, qx - a * px - c * py, qy - b * px - d * py];
    m.iter().all(|v| v.is_finite()).then_some(Movimiento(m))
}

/// Claves de una frase, sin las palabras que solo son signos.
pub(crate) fn claves(frase: &str) -> Vec<String> {
    frase.split_whitespace().map(clave).filter(|c| !c.is_empty()).collect()
}
