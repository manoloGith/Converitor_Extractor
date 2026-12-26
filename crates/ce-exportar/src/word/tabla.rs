//! Tablas de verdad, con celdas unidas, bordes y colores.

use super::Creador;
use super::parrafo::{Formato, Region};
use super::xml::{hueco, vigesimas};
use crate::aspecto::PaginaVista;
use ce_modelo::{Celda, Tabla};

/// Lo que el borde le quita de altura a una celda. Sin contarlo, cada fila crece.
const GROSOR: f32 = 0.75;

/// Principio de una tabla de medidas fijas.
pub fn inicio(anchos: &[f32], sangria: f32) -> String {
    let total: i32 = anchos.iter().map(|a| vigesimas(*a)).sum();
    let mut s = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"{total}\" w:type=\"dxa\"/><w:tblInd w:w=\"{}\" w:type=\"dxa\"/><w:tblLayout w:type=\"fixed\"/>\
         <w:tblCellMar><w:left w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"0\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr><w:tblGrid>",
        vigesimas(sangria)
    );
    for a in anchos {
        s += &format!("<w:gridCol w:w=\"{}\"/>", vigesimas(*a));
    }
    s + "</w:tblGrid>"
}

/// `entera` impide que la fila siga en otra página.
pub fn fila(alto: f32, entera: bool, celdas: &str) -> String {
    let entera = if entera { "<w:cantSplit/>" } else { "" };
    format!("<w:tr><w:trPr>{entera}<w:trHeight w:val=\"{}\" w:hRule=\"atLeast\"/></w:trPr>{celdas}</w:tr>", vigesimas(alto).max(1))
}

/// Una celda. Word exige que acabe en un párrafo.
pub fn celda(ancho: f32, propiedades: &str, contenido: &str) -> String {
    let final_ = if contenido.ends_with("</w:p>") { String::new() } else { hueco(0.0, "") };
    format!("<w:tc><w:tcPr><w:tcW w:w=\"{}\" w:type=\"dxa\"/>{propiedades}</w:tcPr>{contenido}{final_}</w:tc>", vigesimas(ancho))
}

impl Creador<'_> {
    /// Escribe la tabla del bloque `i`.
    ///
    /// Con `escala` distinta de `None` el texto fluye libre dentro de las celdas
    /// y las anchuras se multiplican; si no, cada renglón queda en su sitio.
    pub fn tabla(&mut self, v: &PaginaVista, i: usize, t: &Tabla, region: Region, escala: Option<f32>) -> String {
        let x = t.celdas.iter().map(|c| c.caja.x).fold(f32::MAX, f32::min);
        let factor = escala.unwrap_or(1.0);
        let anchos: Vec<f32> = (0..t.columnas as usize).map(|c| (t.anchos.get(c).copied().unwrap_or(20.0) * factor).max(2.0)).collect();
        let mut s = inicio(&anchos, if escala.is_some() { 0.0 } else { x - region.x });
        // Qué celda ocupa cada posición.
        let mut mapa: Vec<Option<usize>> = vec![None; (t.filas * t.columnas) as usize];
        for (n, c) in t.celdas.iter().enumerate() {
            for f in c.fila..(c.fila + c.filas_unidas.max(1)).min(t.filas) {
                for k in c.columna..(c.columna + c.columnas_unidas.max(1)).min(t.columnas) {
                    mapa[(f * t.columnas + k) as usize].get_or_insert(n);
                }
            }
        }
        for f in 0..t.filas {
            let mut celdas = String::new();
            let mut k = 0;
            while k < t.columnas {
                let Some(n) = mapa[(f * t.columnas + k) as usize] else {
                    celdas += &celda(anchos[k as usize], "", "");
                    k += 1;
                    continue;
                };
                let fin = (k..t.columnas).find(|&j| mapa[(f * t.columnas + j) as usize] != Some(n)).unwrap_or(t.columnas);
                let ancho = anchos[k as usize..fin as usize].iter().sum();
                let c = &t.celdas[n];
                let mut propiedades = String::new();
                if fin - k > 1 {
                    propiedades += &format!("<w:gridSpan w:val=\"{}\"/>", fin - k);
                }
                let empieza = c.fila == f;
                if c.filas_unidas > 1 {
                    propiedades += if empieza { "<w:vMerge w:val=\"restart\"/>" } else { "<w:vMerge/>" };
                }
                propiedades += &bordes(v.bordes[i].get(n).copied().unwrap_or([t.con_bordes; 4]));
                if let Some(Some([r, g, b])) = v.fondos_celdas[i].get(n) {
                    propiedades += &format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{r:02X}{g:02X}{b:02X}\"/>");
                }
                let contenido = match (empieza, escala) {
                    (false, _) => String::new(),
                    (true, None) => self.contenido_fijo(v, c),
                    (true, Some(_)) => {
                        propiedades += "<w:tcMar><w:left w:w=\"60\" w:type=\"dxa\"/><w:right w:w=\"60\" w:type=\"dxa\"/></w:tcMar><w:vAlign w:val=\"center\"/>";
                        let sobre_papel = !matches!(v.fondos_celdas[i].get(n), Some(Some(_)));
                        self.parrafo_libre(v, &c.lineas, "", c.alineacion, 0.0, sobre_papel)
                    }
                };
                celdas += &celda(ancho, &propiedades, &contenido);
                k = fin;
            }
            s += &fila(if escala.is_some() { 0.0 } else { t.altos.get(f as usize).copied().unwrap_or(12.0) }, true, &celdas);
        }
        s + "</w:tbl>"
    }

    fn contenido_fijo(&mut self, v: &PaginaVista, c: &Celda) -> String {
        let region = Region { x: c.caja.x, ancho: c.caja.ancho };
        let formato = Formato { alineacion: c.alineacion, suelo: Some(c.caja.abajo() - GROSOR), ..Default::default() };
        let mut cursor = c.caja.y;
        self.renglones(v, &c.lineas, &formato, region, &mut cursor)
    }
}

fn bordes(lados: [bool; 4]) -> String {
    if lados == [false; 4] {
        return String::new();
    }
    let [arriba, abajo, izquierda, derecha] = lados;
    let mut s = String::from("<w:tcBorders>");
    for (nombre, hay) in [("top", arriba), ("left", izquierda), ("bottom", abajo), ("right", derecha)] {
        if hay {
            s += &format!("<w:{nombre} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/>");
        }
    }
    s + "</w:tcBorders>"
}
