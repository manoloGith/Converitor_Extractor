use serde::{Deserialize, Serialize};

/// Rectángulo con el origen arriba a la izquierda.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub ancho: f32,
    pub alto: f32,
}

impl Rect {
    pub fn desde_bordes(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        Self { x: x0.min(x1), y: y0.min(y1), ancho: (x1 - x0).abs(), alto: (y1 - y0).abs() }
    }
    pub fn derecha(&self) -> f32 {
        self.x + self.ancho
    }
    pub fn abajo(&self) -> f32 {
        self.y + self.alto
    }
    pub fn centro(&self) -> (f32, f32) {
        (self.x + self.ancho / 2.0, self.y + self.alto / 2.0)
    }
    pub fn area(&self) -> f32 {
        self.ancho * self.alto
    }
    pub fn contiene(&self, (x, y): (f32, f32)) -> bool {
        x >= self.x && x <= self.derecha() && y >= self.y && y <= self.abajo()
    }
    pub fn union(&self, o: &Rect) -> Rect {
        Rect::desde_bordes(
            self.x.min(o.x),
            self.y.min(o.y),
            self.derecha().max(o.derecha()),
            self.abajo().max(o.abajo()),
        )
    }
    pub fn interseccion(&self, o: &Rect) -> f32 {
        self.solape_x(o) * self.solape_y(o)
    }
    /// Longitud común en horizontal.
    pub fn solape_x(&self, o: &Rect) -> f32 {
        (self.derecha().min(o.derecha()) - self.x.max(o.x)).max(0.0)
    }
    /// Longitud común en vertical.
    pub fn solape_y(&self, o: &Rect) -> f32 {
        (self.abajo().min(o.abajo()) - self.y.max(o.y)).max(0.0)
    }
    /// Parte de este rectángulo que queda dentro de otro, de 0 a 1.
    pub fn dentro_de(&self, o: &Rect) -> f32 {
        if self.area() > 0.0 { self.interseccion(o) / self.area() } else { 0.0 }
    }
    pub fn escalar(&self, f: f32) -> Rect {
        Rect { x: self.x * f, y: self.y * f, ancho: self.ancho * f, alto: self.alto * f }
    }
    pub fn ampliar(&self, m: f32) -> Rect {
        Rect { x: self.x - m, y: self.y - m, ancho: self.ancho + 2.0 * m, alto: self.alto + 2.0 * m }
    }
    /// Rectángulo que envuelve a todos.
    pub fn envolver<'a>(cajas: impl IntoIterator<Item = &'a Rect>) -> Option<Rect> {
        cajas.into_iter().copied().reduce(|a, b| a.union(&b))
    }
}

/// Giro aplicado a la página antes de analizarla.
///
/// Primero se gira `cuartos` × 90° en sentido horario y después se corrige la
/// inclinación de `grados` alrededor del centro.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Enderezado {
    pub cuartos: u8,
    pub grados: f32,
}

impl Enderezado {
    /// Pasa un punto de la página enderezada a la página tal como se ve en el PDF.
    ///
    /// `ancho` y `alto` son los de la página enderezada.
    pub fn a_original(&self, (x, y): (f32, f32), ancho: f32, alto: f32) -> (f32, f32) {
        let (sen, cos) = self.grados.to_radians().sin_cos();
        let (dx, dy) = (x - ancho / 2.0, y - alto / 2.0);
        let (x, y) = (ancho / 2.0 + dx * cos - dy * sen, alto / 2.0 + dx * sen + dy * cos);
        match self.cuartos % 4 {
            1 => (y, ancho - x),
            2 => (ancho - x, alto - y),
            3 => (alto - y, x),
            _ => (x, y),
        }
    }

    /// Lo contrario de [`a_original`](Self::a_original): de la página del PDF a la enderezada.
    pub fn desde_original(&self, (x, y): (f32, f32), ancho: f32, alto: f32) -> (f32, f32) {
        let (x, y) = match self.cuartos % 4 {
            1 => (ancho - y, x),
            2 => (ancho - x, alto - y),
            3 => (y, alto - x),
            _ => (x, y),
        };
        let (sen, cos) = (-self.grados).to_radians().sin_cos();
        let (dx, dy) = (x - ancho / 2.0, y - alto / 2.0);
        (ancho / 2.0 + dx * cos - dy * sen, alto / 2.0 + dx * sen + dy * cos)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn deshace_los_giros_de_90() {
        // Página original de 200 × 100; el punto (10, 20) está arriba a la izquierda.
        let casos = [(0, (10.0, 20.0), (200.0, 100.0)), (1, (80.0, 10.0), (100.0, 200.0)),
            (2, (190.0, 80.0), (200.0, 100.0)), (3, (20.0, 190.0), (100.0, 200.0))];
        for (cuartos, girado, (an, al)) in casos {
            let e = Enderezado { cuartos, grados: 0.0 };
            assert_eq!(e.a_original(girado, an, al), (10.0, 20.0), "{cuartos} cuartos");
        }
    }

    #[test]
    fn ida_y_vuelta_del_enderezado() {
        for cuartos in 0..4 {
            let e = Enderezado { cuartos, grados: 1.7 };
            let (x, y) = e.desde_original(e.a_original((30.0, 40.0), 200.0, 300.0), 200.0, 300.0);
            assert!((x - 30.0).abs() < 0.01 && (y - 40.0).abs() < 0.01, "{cuartos} cuartos: {x} {y}");
        }
    }

    #[test]
    fn solapes() {
        let a = Rect::desde_bordes(0.0, 0.0, 10.0, 10.0);
        let b = Rect::desde_bordes(5.0, 5.0, 25.0, 15.0);
        assert_eq!(a.interseccion(&b), 25.0);
        assert_eq!(a.dentro_de(&b), 0.25);
        assert_eq!(a.interseccion(&Rect::desde_bordes(20.0, 0.0, 30.0, 5.0)), 0.0);
    }
}
