//! Excel (`.xlsx`): una hoja por tabla, con números y fechas de verdad.

mod valores;

use crate::{CONFIANZA_DUDOSA, ErrorExportar, guardar};
use ce_modelo::{Alineacion, Celda, Documento, Linea, Tabla, TipoBloque};
use rust_xlsxwriter::{DocProperties, Format, FormatAlign, FormatBorder, Workbook, Worksheet};
use std::path::Path;
use valores::{Columna, Valor};

#[derive(Debug, Clone, Default)]
pub struct OpcionesExcel {
    /// Marca en amarillo las celdas con palabras que el OCR leyó con dudas.
    pub resaltar_dudosas: bool,
}

/// Crea un libro con una hoja por tabla y devuelve cuántas hay.
///
/// Si no hay ninguna devuelve [`ErrorExportar::SinTablas`] y no crea el archivo.
pub fn exportar(doc: &Documento, destino: &Path, opciones: &OpcionesExcel) -> Result<usize, ErrorExportar> {
    let mut libro = Workbook::new();
    libro.set_properties(&DocProperties::new().set_title(&doc.archivo));
    let mut hechas = 0;
    for pagina in &doc.paginas {
        let tablas = pagina.bloques.iter().filter(|b| b.tipo == TipoBloque::Tabla).filter_map(|b| b.tabla.as_ref());
        for tabla in tablas {
            hechas += 1;
            let hoja = libro.add_worksheet();
            hoja.set_name(format!("Tabla {hechas} (pág. {})", pagina.numero))?;
            escribir(hoja, tabla, opciones)?;
        }
    }
    if hechas == 0 {
        return Err(ErrorExportar::SinTablas);
    }
    guardar(destino, &libro.save_to_buffer()?)?;
    Ok(hechas)
}

/// Texto de una celda, con un salto donde el autor cambió de línea.
fn texto(lineas: &[Linea]) -> String {
    ce_modelo::unir_parrafo(lineas)
}

fn escribir(hoja: &mut Worksheet, t: &Tabla, opciones: &OpcionesExcel) -> Result<(), ErrorExportar> {
    for (i, ancho) in t.anchos.iter().enumerate() {
        // Excel mide las columnas en letras de unos 5,3 puntos.
        hoja.set_column_width(i as u16, f64::from(ancho / 5.3).clamp(4.0, 80.0))?;
    }
    for (i, alto) in t.altos.iter().enumerate() {
        hoja.set_row_height(i as u32, f64::from(*alto).clamp(13.0, 400.0))?;
    }
    let columnas: Vec<Columna> = (0..t.columnas)
        .map(|c| Columna::nueva(t.celdas.iter().filter(|x| x.columna == c).map(|x| texto(&x.lineas))))
        .collect();
    for c in t.celdas.iter().filter(|c| c.fila < t.filas && c.columna < t.columnas) {
        let contenido = texto(&c.lineas);
        let valor = columnas[c.columna as usize].leer(&contenido);
        let formato = formato(c, t.con_bordes, &valor, opciones);
        let (fila, columna) = (c.fila, c.columna as u16);
        let ultima = ((c.fila + c.filas_unidas.max(1)).min(t.filas) - 1, (c.columna + c.columnas_unidas.max(1)).min(t.columnas) as u16 - 1);
        // Una unión que pisara a otra daría un archivo estropeado: se deja sin unir.
        if ultima != (fila, columna) {
            let _ = hoja.merge_range(fila, columna, ultima.0, ultima.1, "", &formato);
        }
        match valor {
            Valor::Texto if contenido.is_empty() => hoja.write_blank(fila, columna, &formato)?,
            Valor::Texto => hoja.write_string_with_format(fila, columna, &contenido, &formato)?,
            Valor::Numero { valor, .. } => hoja.write_number_with_format(fila, columna, valor, &formato)?,
            Valor::Fecha(fecha) => hoja.write_datetime_with_format(fila, columna, &fecha, &formato)?,
        };
    }
    Ok(())
}

fn formato(c: &Celda, con_bordes: bool, valor: &Valor, opciones: &OpcionesExcel) -> Format {
    let mut f = Format::new().set_text_wrap().set_align(FormatAlign::VerticalCenter);
    if con_bordes {
        f = f.set_border(FormatBorder::Thin);
    }
    f = match c.alineacion {
        Alineacion::Centro => f.set_align(FormatAlign::Center),
        Alineacion::Derecha => f.set_align(FormatAlign::Right),
        // Los números van a la derecha, como los pone Excel.
        _ if !matches!(valor, Valor::Texto) => f,
        _ => f.set_align(FormatAlign::Left),
    };
    let palabras = || c.lineas.iter().flat_map(|l| &l.palabras);
    if palabras().next().is_some() && palabras().all(|p| p.estilo.as_ref().is_some_and(|e| e.negrita)) {
        f = f.set_bold();
    }
    if opciones.resaltar_dudosas && palabras().any(|p| p.confianza < CONFIANZA_DUDOSA) {
        f = f.set_background_color("#FFF2A8");
    }
    match valor {
        Valor::Texto => f,
        Valor::Numero { formato, .. } => f.set_num_format(formato),
        Valor::Fecha(_) => f.set_num_format("dd/mm/yyyy"),
    }
}
