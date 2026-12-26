//! Qué significa cada movimiento del ratón sobre la página.
//!
//! Todo va en puntos de la página, sin saber nada de la interfaz.

use ce_modelo::Rect;

type Punto = (f32, f32);

/// Lado mínimo de una zona. Un gesto más corto es un clic.
const MINIMO: f32 = 4.0;

#[derive(Debug, Clone, PartialEq)]
enum Gesto {
    Nuevo { inicio: Punto },
    Mover { id: String, caja: Rect, inicio: Punto },
    /// `asa` va de 0 a 8, por filas; la 4 sería el centro y no existe.
    Estirar { id: String, caja: Rect, asa: usize },
}

/// Lo que hay que hacer al soltar el botón.
#[derive(Debug, Clone, PartialEq)]
pub enum Hecho {
    Elegir(Option<String>),
    Nueva(Rect),
    Cambiada(String, Rect),
}

#[derive(Default)]
pub struct Lienzo {
    gesto: Option<Gesto>,
    /// Bloque que había debajo al pulsar, por si al final es un clic.
    debajo: Option<String>,
}

pub struct Escena<'a> {
    pub cajas: &'a [(String, Rect)],
    pub elegido: Option<&'a str>,
    /// Con esto activo siempre se dibuja, también encima de otros bloques.
    pub dibujar: bool,
    /// Distancia en puntos a la que se agarra un tirador.
    pub alcance: f32,
}

impl Escena<'_> {
    /// El más pequeño manda: así se puede elegir lo que está dentro de otro.
    fn en(&self, (x, y): Punto) -> Option<&(String, Rect)> {
        self.cajas.iter().filter(|(_, r)| r.contiene((x, y))).min_by(|a, b| a.1.area().total_cmp(&b.1.area()))
    }

    fn caja_elegida(&self) -> Option<&(String, Rect)> {
        self.cajas.iter().find(|(id, _)| Some(id.as_str()) == self.elegido)
    }

    fn asa(&self, p: Punto) -> Option<usize> {
        let (_, r) = self.caja_elegida()?;
        (0..9).filter(|&k| k != 4).find(|&k| {
            let (x, y) = (r.x + r.ancho * (k % 3) as f32 / 2.0, r.y + r.alto * (k / 3) as f32 / 2.0);
            (p.0 - x).abs() <= self.alcance && (p.1 - y).abs() <= self.alcance
        })
    }

    /// Si el punto cae en un tirador del recuadro elegido.
    pub fn en_asa(&self, p: Punto) -> bool {
        self.asa(p).is_some()
    }

    /// Cursor: 0 normal, 1 dibujar, 2 mover, 3 y 4 diagonales, 5 vertical, 6 horizontal.
    pub fn cursor(&self, p: Punto) -> i32 {
        match self.asa(p) {
            Some(0 | 8) => 3,
            Some(2 | 6) => 4,
            Some(1 | 7) => 5,
            Some(_) => 6,
            None if self.dibujar => 1,
            None => match self.en(p) {
                Some((id, _)) if Some(id.as_str()) == self.elegido => 2,
                Some(_) => 0,
                None => 1,
            },
        }
    }
}

impl Lienzo {
    pub fn pulsar(&mut self, p: Punto, escena: &Escena) {
        self.debajo = escena.en(p).map(|(id, _)| id.clone());
        self.gesto = Some(match (escena.caja_elegida(), escena.asa(p)) {
            (Some((id, caja)), Some(asa)) => Gesto::Estirar { id: id.clone(), caja: *caja, asa },
            (Some((id, caja)), None) if !escena.dibujar && self.debajo.as_ref() == Some(id) => {
                Gesto::Mover { id: id.clone(), caja: *caja, inicio: p }
            }
            _ => Gesto::Nuevo { inicio: p },
        });
    }

    /// Recuadro que hay que enseñar mientras se arrastra.
    pub fn arrastrar(&self, p: Punto, pagina: (f32, f32)) -> Option<Rect> {
        let dentro = (p.0.clamp(0.0, pagina.0), p.1.clamp(0.0, pagina.1));
        Some(match self.gesto.as_ref()? {
            Gesto::Nuevo { inicio } => Rect::desde_bordes(inicio.0, inicio.1, dentro.0, dentro.1),
            Gesto::Mover { caja, inicio, .. } => Rect {
                x: (caja.x + p.0 - inicio.0).clamp(0.0, (pagina.0 - caja.ancho).max(0.0)),
                y: (caja.y + p.1 - inicio.1).clamp(0.0, (pagina.1 - caja.alto).max(0.0)),
                ..*caja
            },
            Gesto::Estirar { caja, asa, .. } => {
                let (mut x0, mut y0, mut x1, mut y1) = (caja.x, caja.y, caja.derecha(), caja.abajo());
                match asa % 3 {
                    0 => x0 = dentro.0,
                    2 => x1 = dentro.0,
                    _ => {}
                }
                match asa / 3 {
                    0 => y0 = dentro.1,
                    2 => y1 = dentro.1,
                    _ => {}
                }
                Rect::desde_bordes(x0, y0, x1, y1)
            }
        })
    }

    pub fn soltar(&mut self, p: Punto, pagina: (f32, f32)) -> Option<Hecho> {
        let caja = self.arrastrar(p, pagina)?;
        let util = caja.ancho >= MINIMO && caja.alto >= MINIMO;
        let clic = || Hecho::Elegir(self.debajo.clone());
        let hecho = match self.gesto.as_ref()? {
            Gesto::Nuevo { .. } if util => Hecho::Nueva(caja),
            Gesto::Nuevo { .. } => clic(),
            Gesto::Mover { id, caja: antes, .. } | Gesto::Estirar { id, caja: antes, .. } => {
                let movida = [caja.x - antes.x, caja.y - antes.y, caja.derecha() - antes.derecha(), caja.abajo() - antes.abajo()]
                    .iter()
                    .any(|d| d.abs() > 1.5);
                if movida && util { Hecho::Cambiada(id.clone(), caja) } else { Hecho::Elegir(Some(id.clone())) }
            }
        };
        self.gesto = None;
        Some(hecho)
    }

    pub fn en_marcha(&self) -> bool {
        self.gesto.is_some()
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const PAGINA: (f32, f32) = (600.0, 800.0);

    fn cajas() -> Vec<(String, Rect)> {
        let r = |x, y, ancho, alto| Rect { x, y, ancho, alto };
        vec![("grande".into(), r(100.0, 100.0, 200.0, 200.0)), ("dentro".into(), r(150.0, 150.0, 50.0, 20.0))]
    }

    fn gesto(elegido: Option<&str>, dibujar: bool, a: Punto, b: Punto) -> Hecho {
        let cajas = cajas();
        let mut l = Lienzo::default();
        l.pulsar(a, &Escena { cajas: &cajas, elegido, dibujar, alcance: 5.0 });
        l.soltar(b, PAGINA).unwrap()
    }

    #[test]
    fn clic_elige_el_mas_pequeno() {
        assert_eq!(gesto(None, false, (160.0, 160.0), (161.0, 160.0)), Hecho::Elegir(Some("dentro".into())));
        assert_eq!(gesto(None, false, (110.0, 110.0), (110.0, 110.0)), Hecho::Elegir(Some("grande".into())));
        assert_eq!(gesto(Some("grande"), false, (10.0, 10.0), (10.0, 10.0)), Hecho::Elegir(None));
    }

    #[test]
    fn dibujar_mover_y_estirar() {
        let r = |x, y, ancho, alto| Rect { x, y, ancho, alto };
        assert_eq!(gesto(None, false, (10.0, 10.0), (60.0, 40.0)), Hecho::Nueva(r(10.0, 10.0, 50.0, 30.0)));
        assert_eq!(gesto(Some("grande"), false, (110.0, 110.0), (130.0, 120.0)), Hecho::Cambiada("grande".into(), r(120.0, 110.0, 200.0, 200.0)));
        // Con «Dibujar zona» se dibuja encima del elegido, pero sus tiradores siguen sirviendo.
        assert_eq!(gesto(Some("grande"), true, (110.0, 110.0), (130.0, 120.0)), Hecho::Nueva(r(110.0, 110.0, 20.0, 10.0)));
        assert_eq!(gesto(Some("grande"), true, (300.0, 300.0), (320.0, 310.0)), Hecho::Cambiada("grande".into(), r(100.0, 100.0, 220.0, 210.0)));
        assert_eq!(gesto(Some("grande"), false, (100.0, 200.0), (50.0, 0.0)), Hecho::Cambiada("grande".into(), r(50.0, 100.0, 250.0, 200.0)));
    }

    #[test]
    fn nada_se_sale_de_la_pagina() {
        let r = |x, y, ancho, alto| Rect { x, y, ancho, alto };
        assert_eq!(gesto(None, false, (590.0, 700.0), (900.0, 900.0)), Hecho::Nueva(r(590.0, 700.0, 10.0, 100.0)));
        assert_eq!(gesto(Some("grande"), false, (110.0, 110.0), (-900.0, 9000.0)), Hecho::Cambiada("grande".into(), r(0.0, 600.0, 200.0, 200.0)));
    }
}
