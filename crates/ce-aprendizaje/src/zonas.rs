//! Memoria de zonas: qué ha marcado el usuario en una página, para repetirlo en
//! los documentos iguales.
//!
//! No guarda el contenido de las zonas, sino su sitio, su tipo y las líneas de sus
//! tablas. La página se reconoce por sus palabras impresas, como en las plantillas.

use ce_campos::{Encaje, PaginaModelo};
use ce_modelo::{Bloque, Control, Pagina, Rect, Tabla, TipoBloque};
use serde::{Deserialize, Serialize};

const MAX_PAGINAS: usize = 300;
/// Parecido mínimo entre dos páginas para repetir en una lo aprendido en la otra.
const PARECIDO: f32 = 0.35;
/// Con menos palabras en común, dos páginas pueden parecerse por casualidad.
const COINCIDENCIAS: usize = 8;

/// Qué hay en una zona, según la persona que la ha marcado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaseZona {
    /// Texto corrido con sus títulos, párrafos y listas: puede dar varios bloques.
    Texto,
    /// Un solo bloque de ese tipo.
    Bloque(TipoBloque),
    /// Impreso con huecos y casillas para rellenar.
    Formulario,
}

/// Zona aprendida, ya colocada en la página en la que se va a usar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZonaAprendida {
    pub caja: Rect,
    pub clase: ClaseZona,
    /// Líneas de la tabla, si lo es.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rejilla: Option<Rejilla>,
    /// Huecos y casillas, si es un formulario. Sin lo que tengan escrito.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controles: Vec<Control>,
}

/// Posición de las líneas de una tabla, con sus bordes, y celdas unidas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rejilla {
    pub xs: Vec<f32>,
    pub ys: Vec<f32>,
    /// Fila, columna, filas y columnas de cada celda unida.
    pub uniones: Vec<(u32, u32, u32, u32)>,
}

impl Rejilla {
    fn de(caja: &Rect, t: &Tabla) -> Self {
        let bordes = |inicio: f32, medidas: &[f32]| {
            let resto = medidas.iter().scan(inicio, |p, m| {
                *p += m;
                Some(*p)
            });
            std::iter::once(inicio).chain(resto).collect()
        };
        let unidas = t.celdas.iter().filter(|c| c.filas_unidas * c.columnas_unidas > 1);
        Self {
            xs: bordes(caja.x, &t.anchos),
            ys: bordes(caja.y, &t.altos),
            uniones: unidas.map(|c| (c.fila, c.columna, c.filas_unidas, c.columnas_unidas)).collect(),
        }
    }

    fn igual(&self, o: &Self) -> bool {
        let cerca = |a: &[f32], b: &[f32]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 2.0);
        cerca(&self.xs, &o.xs) && cerca(&self.ys, &o.ys) && self.uniones == o.uniones
    }
}

impl ZonaAprendida {
    fn colocar(&self, e: &Encaje) -> Self {
        let (cx, cy) = self.caja.centro();
        Self {
            caja: e.rect(&self.caja),
            clase: self.clase,
            rejilla: self.rejilla.as_ref().map(|r| Rejilla {
                xs: r.xs.iter().map(|&x| e.punto((x, cy)).0).collect(),
                ys: r.ys.iter().map(|&y| e.punto((cx, y)).1).collect(),
                uniones: r.uniones.clone(),
            }),
            controles: self.controles.iter().map(|c| Control { caja: e.rect(&c.caja), ..c.clone() }).collect(),
        }
    }
}

/// Lo marcado en una página, con lo necesario para reconocer otra igual.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct PaginaAprendida {
    modelo: PaginaModelo,
    zonas: Vec<ZonaAprendida>,
}

/// Tablas e imágenes: no se corrigen solo cambiando el nombre del bloque.
fn con_datos(t: TipoBloque) -> bool {
    matches!(t, TipoBloque::Tabla | TipoBloque::Imagen)
}

fn mismo_sitio(a: &Rect, b: &Rect) -> bool {
    a.interseccion(b) > 0.85 * a.area().max(b.area())
}

fn rejilla_de(b: &Bloque) -> Option<Rejilla> {
    b.tabla.as_ref().map(|t| Rejilla::de(&b.caja, t))
}

/// Zonas que alguien ha marcado o cambiado en una página, comparándola con la original.
fn marcadas(antes: &Pagina, despues: &Pagina) -> Vec<ZonaAprendida> {
    let zona = |caja: Rect, clase| ZonaAprendida { caja, clase, rejilla: None, controles: Vec::new() };
    let mut salida = Vec::new();
    for b in despues.bloques.iter().filter(|b| con_datos(b.tipo)) {
        let rejilla = rejilla_de(b);
        let ya_estaba = antes.bloques.iter().any(|a| {
            let lineas = match (rejilla_de(a), &rejilla) {
                (Some(x), Some(y)) => x.igual(y),
                (x, y) => x.is_none() && y.is_none(),
            };
            a.tipo == b.tipo && mismo_sitio(&a.caja, &b.caja) && lineas
        });
        if !ya_estaba {
            salida.push(ZonaAprendida { rejilla, ..zona(b.caja, ClaseZona::Bloque(b.tipo)) });
        }
    }
    // Lo que parecía una tabla o una imagen y era texto.
    for a in antes.bloques.iter().filter(|b| con_datos(b.tipo)) {
        let sigue = despues.bloques.iter().any(|b| con_datos(b.tipo) && b.caja.interseccion(&a.caja) > 0.3 * a.caja.area());
        let texto = despues.bloques.iter().filter(|b| !con_datos(b.tipo)).flat_map(Bloque::palabras);
        if !sigue && texto.filter(|w| a.caja.contiene(w.caja.centro())).nth(1).is_some() {
            salida.push(zona(a.caja, ClaseZona::Texto));
        }
    }
    let nuevos: Vec<Control> = despues
        .controles
        .iter()
        .filter(|c| c.nombre.is_empty() && !antes.controles.iter().any(|a| a.caja.interseccion(&c.caja) > 0.3 * a.caja.area().min(c.caja.area())))
        .map(|c| Control { valor: String::new(), marcado: false, ..c.clone() })
        .collect();
    if let Some(caja) = Rect::envolver(nuevos.iter().map(|c| &c.caja)) {
        salida.push(ZonaAprendida { controles: nuevos, ..zona(caja, ClaseZona::Formulario) });
    }
    salida
}

/// La página aprendida que más se parece a otra.
fn buscar(memoria: &[PaginaAprendida], pagina: &Pagina) -> Option<(usize, Encaje)> {
    let parecida = |(i, m): (usize, &PaginaAprendida)| {
        let e = m.modelo.encajar(pagina)?;
        (e.parecido() >= PARECIDO && e.coincidencias() >= COINCIDENCIAS).then_some((i, e))
    };
    memoria.iter().enumerate().filter_map(parecida).max_by(|a, b| a.1.parecido().total_cmp(&b.1.parecido()))
}

/// Aprende lo que se ha marcado en una página y dice cuántas zonas son.
pub(crate) fn aprender(memoria: &mut Vec<PaginaAprendida>, antes: &Pagina, despues: &Pagina) -> usize {
    let mut zonas = marcadas(antes, despues);
    let nuevas = zonas.len();
    if nuevas == 0 {
        return 0;
    }
    let mut modelo = PaginaModelo::de(despues, &[]);
    if modelo.anclas.len() < COINCIDENCIAS {
        return 0;
    }
    // Si ya se conocía el impreso, se conserva lo que no se haya vuelto a marcar.
    if let Some((i, e)) = buscar(memoria, despues) {
        let vieja = memoria.remove(i);
        let pisada = |z: &ZonaAprendida| {
            zonas.iter().any(|n| (n.clase == ClaseZona::Formulario) == (z.clase == ClaseZona::Formulario) && n.caja.interseccion(&z.caja) > 0.3 * n.caja.area().min(z.caja.area()))
        };
        let quedan: Vec<ZonaAprendida> = vieja.zonas.iter().map(|z| z.colocar(&e)).filter(|z| !pisada(z)).collect();
        zonas.extend(quedan);
        // Las palabras que salen en los dos son las del impreso; las demás son datos.
        modelo.afinar(&vieja.modelo, &e, 2 * COINCIDENCIAS);
    }
    if memoria.len() >= MAX_PAGINAS {
        memoria.remove(0);
    }
    memoria.push(PaginaAprendida { modelo, zonas });
    nuevas
}

/// Zonas que hay que leer de otra manera en una página recién analizada.
pub(crate) fn para(memoria: &[PaginaAprendida], pagina: &Pagina) -> Vec<ZonaAprendida> {
    let Some((i, e)) = buscar(memoria, pagina) else { return Vec::new() };
    memoria[i].zonas.iter().map(|z| z.colocar(&e)).collect()
}

pub(crate) fn cuantas(memoria: &[PaginaAprendida]) -> usize {
    memoria.iter().map(|m| m.zonas.len()).sum()
}
