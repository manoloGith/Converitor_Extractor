//! Herramientas para corregir una tabla encima de la imagen: líneas y celdas.

use crate::app::App;
use crate::tareas::Tarea;
use crate::vista::{self, Eleccion};
use crate::{Marco, Programa};
use ce_edicion::{CambioTabla, Eje, celdas_entre};
use ce_modelo::{Rect, Tabla, TipoBloque};
use slint::ComponentHandle;

type Punto = (f32, f32);

/// Arrastre más corto que esto, en puntos: es un clic y la línea va de lado a lado.
const CLIC: f32 = 6.0;

/// Mismo orden que los botones de la barra.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Herramienta {
    /// Elige celdas y mueve líneas.
    Elegir,
    Trazar(Eje),
    Borrar,
}

impl Herramienta {
    fn de(n: i32) -> Self {
        match n {
            1 => Self::Trazar(Eje::Filas),
            2 => Self::Trazar(Eje::Columnas),
            3 => Self::Borrar,
            _ => Self::Elegir,
        }
    }
}

/// Lo que se está haciendo con el botón pulsado.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GestoTabla {
    Trazar { eje: Eje, inicio: Punto },
    Mover { eje: Eje, linea: u32 },
    Celdas { desde: (u32, u32) },
    /// Se ha pulsado con la goma fuera de una línea: no hace nada.
    Nada,
}

fn bordes(inicio: f32, medidas: &[f32]) -> Vec<f32> {
    let mut v = vec![inicio];
    for m in medidas {
        v.push(v[v.len() - 1] + m);
    }
    v
}

fn franja(bordes: &[f32], p: f32) -> u32 {
    (1..bordes.len().saturating_sub(1)).take_while(|&i| p >= bordes[i]).count() as u32
}

/// Fila y columna de un punto. Fuera de la tabla, la más cercana.
fn celda_en(caja: &Rect, t: &Tabla, p: Punto) -> (u32, u32) {
    (franja(&bordes(caja.y, &t.altos), p.1), franja(&bordes(caja.x, &t.anchos), p.0))
}

/// Línea interior que pasa por un punto. No cuenta donde hay una celda unida por encima.
fn linea_en(caja: &Rect, t: &Tabla, p: Punto, alcance: f32) -> Option<(Eje, u32)> {
    let (f, c) = celda_en(caja, t, p);
    let cerca = |v: Vec<f32>, p: f32| {
        let interiores = 1..v.len().saturating_sub(1);
        interiores.map(|i| (i as u32, (v[i] - p).abs())).filter(|(_, d)| *d <= alcance).min_by(|a, b| a.1.total_cmp(&b.1))
    };
    let separa = |a: (u32, u32), b: (u32, u32)| match (t.celda(a.0, a.1), t.celda(b.0, b.1)) {
        (Some(x), Some(y)) => (x.fila, x.columna) != (y.fila, y.columna),
        _ => true,
    };
    let fila = cerca(bordes(caja.y, &t.altos), p.1).filter(|(n, _)| separa((n - 1, c), (*n, c)));
    let columna = cerca(bordes(caja.x, &t.anchos), p.0).filter(|(n, _)| separa((f, n - 1), (f, *n)));
    match (fila, columna) {
        (Some((n, d)), Some((_, e))) if d <= e => Some((Eje::Filas, n)),
        (_, Some((n, _))) => Some((Eje::Columnas, n)),
        (Some((n, _)), None) => Some((Eje::Filas, n)),
        _ => None,
    }
}

/// Recuadro sin grosor por donde pasa una línea, para enseñarla.
fn trazo(caja: &Rect, eje: Eje, en: f32, desde: f32, hasta: f32) -> Rect {
    if eje == Eje::Filas {
        let (a, b) = (desde.min(hasta).max(caja.x), desde.max(hasta).min(caja.derecha()));
        Rect { x: a, y: en, ancho: (b - a).max(0.0), alto: 0.0 }
    } else {
        let (a, b) = (desde.min(hasta).max(caja.y), desde.max(hasta).min(caja.abajo()));
        Rect { x: en, y: a, ancho: 0.0, alto: (b - a).max(0.0) }
    }
}

/// Dónde va la línea que se está dibujando y qué parte de la tabla recorre.
fn recorrido(eje: Eje, inicio: Punto, p: Punto) -> (f32, f32, f32) {
    let (en, desde, hasta) = if eje == Eje::Filas { (inicio.1, inicio.0, p.0) } else { (inicio.0, inicio.1, p.1) };
    if (hasta - desde).abs() < CLIC { (en, f32::MIN, f32::MAX) } else { (en, desde, hasta) }
}

/// Las celdas de la tabla elegida, para dibujar sus líneas sobre la imagen.
pub fn marcos(caja: &Rect, t: &Tabla, eleccion: &Eleccion) -> Vec<Marco> {
    let marcadas = eleccion.celdas(t);
    let xs = bordes(caja.x, &t.anchos);
    let ys = bordes(caja.y, &t.altos);
    let sitio = |v: &[f32], i: u32| v[(i as usize).min(v.len() - 1)];
    let caja_de = |c: &ce_modelo::Celda| {
        Rect::desde_bordes(sitio(&xs, c.columna), sitio(&ys, c.fila), sitio(&xs, c.columna + c.columnas_unidas), sitio(&ys, c.fila + c.filas_unidas))
    };
    t.celdas.iter().enumerate().map(|(i, c)| vista::marco("", &caja_de(c), vista::numero_de_tipo(TipoBloque::Tabla), "", marcadas.contains(&i))).collect()
}

pub fn preparar(ventana: &crate::Ventana) {
    use crate::app::con_app;
    let p = ventana.global::<Programa>();
    p.on_extender_celda(|id, c| con_app(move |a| a.extender_celda(id.into(), c as usize)));
    p.on_combinar_celdas(|| con_app(|a| a.combinar_celdas()));
    p.on_separar_celda(|| con_app(|a| a.separar_celda()));
    p.on_releer_tabla(|| con_app(|a| a.releer_tabla()));
    p.on_herramienta_cambiada(|| con_app(|a| a.poner_guia(None, false)));
}

impl App {
    /// Tabla elegida, si se está corrigiendo el texto.
    fn tabla_elegida(&self) -> Option<(&str, Rect, &Tabla)> {
        if self.panel() == 1 {
            return None;
        }
        let id = self.eleccion.bloque.as_deref()?;
        let b = self.editor.bloque(self.pagina, id)?;
        Some((id, b.caja, b.tabla.as_ref()?))
    }

    fn herramienta(&self) -> Herramienta {
        let mut n = 0;
        self.con_ventana(|p| n = p.get_herramienta());
        Herramienta::de(n)
    }

    fn poner_guia(&self, guia: Option<Rect>, borrar: bool) {
        self.con_ventana(|p| {
            if let Some(g) = guia {
                p.set_guia(vista::marco("", &g, 0, "", borrar));
            }
            p.set_hay_guia(guia.is_some());
        });
    }

    /// Empieza un gesto sobre la tabla elegida. `false` si no es cosa suya.
    pub fn tabla_pulsar(&mut self, p: Punto) -> bool {
        let alcance = 5.0 / self.escala;
        let herramienta = self.herramienta();
        let Some((_, caja, t)) = self.tabla_elegida() else { return false };
        if !caja.ampliar(alcance).contiene(p) {
            return false;
        }
        let linea = linea_en(&caja, t, p, alcance);
        let gesto = match (herramienta, linea) {
            (Herramienta::Trazar(eje), _) => GestoTabla::Trazar { eje, inicio: p },
            (Herramienta::Borrar, None) => GestoTabla::Nada,
            (Herramienta::Borrar, Some((eje, linea))) => {
                self.cambiar_lineas(CambioTabla::QuitarLinea { eje, linea }, "Línea quitada.");
                self.poner_guia(None, false);
                GestoTabla::Nada
            }
            (Herramienta::Elegir, Some((eje, linea))) => GestoTabla::Mover { eje, linea },
            (Herramienta::Elegir, None) => GestoTabla::Celdas { desde: celda_en(&caja, t, p) },
        };
        self.gesto_tabla = Some(gesto);
        true
    }

    /// Cursor sobre la tabla elegida, y la línea que se dibujaría o se quitaría.
    pub fn tabla_mover(&mut self, p: Punto) -> Option<i32> {
        let alcance = 5.0 / self.escala;
        let herramienta = self.herramienta();
        let (_, caja, t) = self.tabla_elegida()?;
        if !caja.ampliar(alcance).contiene(p) {
            self.poner_guia(None, false);
            return None;
        }
        let linea = linea_en(&caja, t, p, alcance);
        let (guia, cursor) = match (herramienta, linea) {
            (Herramienta::Trazar(eje), _) => {
                let (en, desde, hasta) = recorrido(eje, p, p);
                (Some(trazo(&caja, eje, en, desde, hasta)), 1)
            }
            (Herramienta::Borrar, Some((eje, n))) => {
                let en = if eje == Eje::Filas { bordes(caja.y, &t.altos) } else { bordes(caja.x, &t.anchos) }[n as usize];
                (Some(trazo(&caja, eje, en, f32::MIN, f32::MAX)), 0)
            }
            (Herramienta::Elegir, Some((Eje::Filas, _))) => (None, 5),
            (Herramienta::Elegir, Some((Eje::Columnas, _))) => (None, 6),
            _ => (None, 0),
        };
        self.poner_guia(guia, herramienta == Herramienta::Borrar);
        Some(cursor)
    }

    pub fn tabla_arrastrar(&mut self, p: Punto) -> bool {
        let Some(gesto) = self.gesto_tabla else { return false };
        let Some((_, caja, t)) = self.tabla_elegida() else { return true };
        match gesto {
            GestoTabla::Trazar { eje, inicio } => {
                let (en, desde, hasta) = recorrido(eje, inicio, p);
                self.poner_guia(Some(trazo(&caja, eje, en, desde, hasta)), false);
            }
            GestoTabla::Mover { eje, .. } => {
                let en = if eje == Eje::Filas { p.1 } else { p.0 };
                self.poner_guia(Some(trazo(&caja, eje, en, f32::MIN, f32::MAX)), false);
            }
            GestoTabla::Celdas { desde } => {
                let hasta = celda_en(&caja, t, p);
                self.marcar_celdas(desde, hasta);
            }
            GestoTabla::Nada => {}
        }
        true
    }

    pub fn tabla_soltar(&mut self, p: Punto) -> bool {
        let Some(gesto) = self.gesto_tabla.take() else { return false };
        self.poner_guia(None, false);
        let Some((_, caja, t)) = self.tabla_elegida() else { return true };
        match gesto {
            GestoTabla::Trazar { eje, inicio } => {
                let (en, desde, hasta) = recorrido(eje, inicio, p);
                self.cambiar_lineas(CambioTabla::Trazar { eje, en, desde, hasta }, "Línea añadida.");
            }
            GestoTabla::Mover { eje, linea } => {
                let (en, antes) = if eje == Eje::Filas { (p.1, bordes(caja.y, &t.altos)) } else { (p.0, bordes(caja.x, &t.anchos)) };
                if (en - antes[linea as usize]).abs() > 1.0 {
                    self.cambiar_lineas(CambioTabla::MoverLinea { eje, linea, en }, "Línea movida.");
                }
            }
            GestoTabla::Celdas { desde } => {
                let hasta = celda_en(&caja, t, p);
                self.marcar_celdas(desde, hasta);
            }
            GestoTabla::Nada => {}
        }
        true
    }

    /// Elige las celdas entre dos posiciones, o una sola.
    fn marcar_celdas(&mut self, desde: (u32, u32), hasta: (u32, u32)) {
        let Some((id, _, t)) = self.tabla_elegida() else { return };
        let indice = |(f, c): (u32, u32)| t.celda(f, c).and_then(|x| t.celdas.iter().position(|y| std::ptr::eq(x, y)));
        let nueva = Eleccion { bloque: Some(id.into()), celda: indice(desde), hasta: indice(hasta).filter(|h| Some(*h) != indice(desde)) };
        if nueva != self.eleccion {
            self.eleccion = nueva;
            self.refrescar();
        }
    }

    /// Mayúsculas y clic en el panel: elige desde la celda anterior hasta esta.
    fn extender_celda(&mut self, id: String, celda: usize) {
        self.volcar();
        if self.eleccion.bloque.as_deref() == Some(&id) && self.eleccion.celda.is_some() {
            self.eleccion.hasta = Some(celda).filter(|c| Some(*c) != self.eleccion.celda);
        } else {
            self.eleccion = Eleccion { bloque: Some(id), celda: Some(celda), hasta: None };
        }
        self.refrescar();
    }

    /// Cambia la tabla y manda leer otra vez las celdas en las que la línea ha partido una palabra.
    fn cambiar_lineas(&mut self, cambio: CambioTabla, hecho: &str) {
        self.volcar();
        let Some((id, ..)) = self.tabla_elegida() else { return };
        let id = id.to_string();
        match self.editor.cambiar_tabla(self.pagina, &id, cambio) {
            Ok(cortadas) => {
                (self.eleccion.celda, self.eleccion.hasta) = (None, None);
                self.cambiado();
                if cortadas.is_empty() {
                    return self.decir(hecho);
                }
                let Some((_, _, t)) = self.tabla_elegida() else { return };
                let cajas: Vec<Rect> = cortadas.iter().filter_map(|&i| t.celdas.get(i)).map(|c| c.caja).collect();
                self.encargar(Tarea::LeerCeldas { sitio: self.sitio_de(id), cajas });
                self.decir(format!("{hecho} Leyendo otra vez las celdas que ha dividido…"));
            }
            Err(e) => self.decir_error(format!("No se puede: {e}.")),
        }
    }

    fn combinar_celdas(&mut self) {
        let Some((_, _, t)) = self.tabla_elegida() else { return };
        let celdas: Vec<_> = [self.eleccion.celda, self.eleccion.hasta].iter().flatten().filter_map(|&i| t.celdas.get(i)).collect();
        let [a, b] = celdas[..] else {
            return self.decir_error("Elige antes varias celdas: arrastra sobre ellas en la imagen, o usa Mayúsculas y clic en el panel.");
        };
        let (desde, hasta) = ((a.fila, a.columna), (b.fila, b.columna));
        let primera = (desde.0.min(hasta.0), desde.1.min(hasta.1));
        self.cambiar_lineas(CambioTabla::Combinar { desde, hasta }, "Celdas combinadas.");
        self.marcar_celdas(primera, primera);
    }

    fn separar_celda(&mut self) {
        let Some((_, _, t)) = self.tabla_elegida() else { return };
        let Some((f, c)) = self.eleccion.celda.and_then(|i| t.celdas.get(i)).map(|c| (c.fila, c.columna)) else {
            return self.decir_error("Elige antes la celda que quieres separar.");
        };
        self.cambiar_lineas(CambioTabla::SepararCelda(f, c), "Celda separada.");
        self.marcar_celdas((f, c), (f, c));
    }

    fn releer_tabla(&mut self) {
        self.volcar();
        let Some((id, caja, t)) = self.tabla_elegida() else { return };
        self.encargar(Tarea::LeerTabla { sitio: self.sitio_de(id.into()), caja, tabla: Box::new(t.clone()) });
        self.decir("Leyendo la tabla con estas líneas…");
    }
}

impl Eleccion {
    /// Celdas elegidas, por su orden. Una celda unida que se toca entra entera.
    pub fn celdas(&self, t: &Tabla) -> Vec<usize> {
        let sitio = |i: Option<usize>| i.and_then(|i| t.celdas.get(i)).map(|c| (c.fila, c.columna));
        match (sitio(self.celda), sitio(self.hasta)) {
            (Some(a), Some(b)) => celdas_entre(t, a, b),
            (Some(_), None) => self.celda.into_iter().collect(),
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use ce_modelo::{Alineacion, Celda};

    /// Dos filas de 20 y tres columnas de 50; las dos primeras celdas están unidas.
    fn tabla() -> (Rect, Tabla) {
        let celda = |fila, columna, columnas_unidas| Celda {
            fila,
            columna,
            filas_unidas: 1,
            columnas_unidas,
            caja: Rect::default(),
            alineacion: Alineacion::Izquierda,
            lineas: Vec::new(),
        };
        let celdas = vec![celda(0, 0, 2), celda(0, 2, 1), celda(1, 0, 1), celda(1, 1, 1), celda(1, 2, 1)];
        let t = Tabla { filas: 2, columnas: 3, con_bordes: true, anchos: vec![50.0; 3], altos: vec![20.0; 2], celdas };
        (Rect { x: 100.0, y: 200.0, ancho: 150.0, alto: 40.0 }, t)
    }

    #[test]
    fn encuentra_celdas_y_lineas() {
        let (caja, t) = tabla();
        assert_eq!(celda_en(&caja, &t, (155.0, 225.0)), (1, 1));
        assert_eq!(celda_en(&caja, &t, (0.0, 900.0)), (1, 0));
        assert_eq!(linea_en(&caja, &t, (151.0, 230.0), 3.0), Some((Eje::Columnas, 1)));
        // Por dentro de la celda unida no pasa ninguna línea.
        assert_eq!(linea_en(&caja, &t, (151.0, 210.0), 3.0), None);
        assert_eq!(linea_en(&caja, &t, (120.0, 219.0), 3.0), Some((Eje::Filas, 1)));
        // Los bordes de fuera no se mueven.
        assert_eq!(linea_en(&caja, &t, (120.0, 200.0), 3.0), None);
    }

    #[test]
    fn un_clic_va_de_lado_a_lado() {
        let (caja, _) = tabla();
        let (en, a, b) = recorrido(Eje::Filas, (120.0, 210.0), (122.0, 215.0));
        assert_eq!(trazo(&caja, Eje::Filas, en, a, b), Rect { x: 100.0, y: 210.0, ancho: 150.0, alto: 0.0 });
        let (en, a, b) = recorrido(Eje::Filas, (170.0, 210.0), (120.0, 215.0));
        assert_eq!(trazo(&caja, Eje::Filas, en, a, b), Rect { x: 120.0, y: 210.0, ancho: 50.0, alto: 0.0 });
    }

    #[test]
    fn elegir_varias_celdas() {
        let (_, t) = tabla();
        let e = |celda, hasta| Eleccion { bloque: None, celda, hasta }.celdas(&t);
        assert_eq!(e(Some(3), None), [3]);
        assert_eq!(e(Some(2), Some(4)), [2, 3, 4]);
        // La celda unida arrastra a la que tiene debajo.
        assert_eq!(e(Some(0), Some(3)), [0, 2, 3]);
        assert_eq!(e(None, None), [] as [usize; 0]);
    }
}
