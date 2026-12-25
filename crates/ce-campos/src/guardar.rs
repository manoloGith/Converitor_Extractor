//! Guarda los datos de uno o varios documentos juntos.

#[cfg(feature = "excel")]
use crate::Estado;
use crate::{Registro, TipoCampo, Valor};
use std::{io, path::Path};

/// Escribe `.csv`, `.json` o `.xlsx`, según la extensión.
pub fn guardar(registros: &[Registro], ruta: impl AsRef<Path>) -> io::Result<()> {
    let ruta = ruta.as_ref();
    let extension = ruta.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let datos = match extension.as_str() {
        "csv" => a_csv(registros).into_bytes(),
        "json" => a_json(registros).into_bytes(),
        #[cfg(feature = "excel")]
        "xlsx" => a_xlsx(registros)?,
        _ => {
            let texto = format!("no se puede guardar en «.{extension}»: usa csv, json o xlsx");
            return Err(io::Error::new(io::ErrorKind::InvalidInput, texto));
        }
    };
    std::fs::write(ruta, datos)
}

pub fn a_json(registros: &[Registro]) -> String {
    serde_json::to_string_pretty(registros).expect("los registros siempre se pueden escribir en JSON")
}

/// Nombres de los campos de todos los registros, en orden de aparición.
fn columnas(registros: &[Registro]) -> Vec<&str> {
    let mut salida: Vec<&str> = Vec::new();
    for c in registros.iter().flat_map(|r| &r.campos) {
        if !salida.contains(&c.nombre.as_str()) {
            salida.push(&c.nombre);
        }
    }
    salida
}

fn a_revisar(r: &Registro) -> String {
    let avisos = r.campos.iter().filter_map(|c| c.motivo.as_ref().map(|m| format!("{}: {m}", c.nombre)));
    avisos.collect::<Vec<_>>().join("; ")
}

fn paginas(r: &Registro) -> String {
    match r.paginas[..] {
        [] => String::new(),
        [una] => una.to_string(),
        [primera, .., ultima] => format!("{primera}-{ultima}"),
    }
}

/// Si no se entiende el dato, se deja lo leído para poder corregirlo.
fn visible(c: &Valor) -> &str {
    if c.valor.is_empty() { &c.texto } else { &c.valor }
}

/// Una fila por documento, con «;» y coma decimal: es lo que abre Excel en español.
pub fn a_csv(registros: &[Registro]) -> String {
    let columnas = columnas(registros);
    let mut salida = String::from('\u{feff}');
    let mut fila = |celdas: Vec<String>| {
        salida.push_str(&celdas.iter().map(|c| proteger(c)).collect::<Vec<_>>().join(";"));
        salida.push_str("\r\n");
    };
    let fijas = |a: &str, b: &str| vec![a.to_string(), b.to_string()];
    let mut cabecera = fijas("Archivo", "Páginas");
    cabecera.extend(columnas.iter().map(|c| c.to_string()));
    cabecera.push("Revisar".into());
    fila(cabecera);
    for r in registros {
        let mut celdas = fijas(&r.archivo, &paginas(r));
        for nombre in &columnas {
            celdas.push(r.campo(nombre).map_or_else(String::new, |c| match c.tipo {
                TipoCampo::Importe | TipoCampo::Numero if !c.valor.is_empty() => c.valor.replace('.', ","),
                TipoCampo::Fecha => fecha_corta(visible(c)),
                _ => visible(c).to_string(),
            }));
        }
        celdas.push(a_revisar(r));
        fila(celdas);
    }
    salida
}

/// De `2026-03-14` a `14/03/2026`.
fn fecha_corta(valor: &str) -> String {
    match valor.split('-').collect::<Vec<_>>()[..] {
        [a, m, d] if a.len() == 4 => format!("{d}/{m}/{a}"),
        _ => valor.into(),
    }
}

fn proteger(celda: &str) -> String {
    // Un texto de un PDF ajeno no debe convertirse en fórmula al abrir el archivo.
    let numero = celda.strip_prefix(['-', '+']).is_some_and(|r| r.chars().all(|c| c.is_ascii_digit() || c == ','));
    let formula = celda.starts_with(['=', '@', '+', '-', '\t', '\r']) && !numero;
    let celda = if formula { format!("'{celda}") } else { celda.to_string() };
    if celda.contains([';', '"', '\n', '\r', '\t']) { format!("\"{}\"", celda.replace('"', "\"\"")) } else { celda }
}

/// Libro de Excel: una hoja con una fila por documento y otra por cada campo de tipo tabla.
///
/// Los importes y las fechas van como tales, y las celdas dudosas, en amarillo.
#[cfg(feature = "excel")]
pub fn a_xlsx(registros: &[Registro]) -> io::Result<Vec<u8>> {
    crear_libro(registros).map_err(io::Error::other)
}

#[cfg(feature = "excel")]
fn crear_libro(registros: &[Registro]) -> Result<Vec<u8>, rust_xlsxwriter::XlsxError> {
    use rust_xlsxwriter::{Color, ExcelDateTime, Format, Note, Workbook};
    let mut libro = Workbook::new();
    let negrita = Format::new().set_bold().set_background_color(Color::RGB(0xE4E8EE));
    let formato = |tipo: TipoCampo, dudoso: bool| {
        let f = match tipo {
            TipoCampo::Importe => Format::new().set_num_format("#,##0.00"),
            TipoCampo::Fecha => Format::new().set_num_format("dd/mm/yyyy"),
            _ => Format::new(),
        };
        if dudoso { f.set_background_color(Color::RGB(0xFFF2A8)) } else { f }
    };
    let de_tabla = |r: &Registro, n: &str| r.campo(n).is_some_and(|c| c.tipo == TipoCampo::Tabla);
    let (tablas, simples): (Vec<&str>, Vec<&str>) =
        columnas(registros).into_iter().partition(|n| registros.iter().any(|r| de_tabla(r, n)));

    let hoja = libro.add_worksheet().set_name("Datos")?;
    let cabecera = ["Archivo", "Páginas"].into_iter().chain(simples.iter().copied()).chain(["Revisar"]);
    for (i, titulo) in cabecera.enumerate() {
        hoja.write_string_with_format(0, i as u16, recortar(titulo), &negrita)?;
    }
    for (n, r) in registros.iter().enumerate() {
        let fila = n as u32 + 1;
        hoja.write_string(fila, 0, recortar(&r.archivo))?;
        hoja.write_string(fila, 1, paginas(r))?;
        for (i, nombre) in simples.iter().enumerate() {
            let Some(c) = r.campo(nombre) else { continue };
            let columna = i as u16 + 2;
            let f = formato(c.tipo, c.estado == Estado::Dudoso || c.motivo.is_some());
            let cifra = || c.valor.parse::<f64>().ok().filter(|_| matches!(c.tipo, TipoCampo::Importe | TipoCampo::Numero));
            let fecha = || ExcelDateTime::parse_from_str(&c.valor).ok().filter(|_| c.tipo == TipoCampo::Fecha);
            if let Some(v) = cifra() {
                hoja.write_number_with_format(fila, columna, v, &f)?;
            } else if let Some(v) = fecha() {
                hoja.write_datetime_with_format(fila, columna, v, &f)?;
            } else {
                hoja.write_string_with_format(fila, columna, recortar(visible(c)), &f)?;
            }
            if let Some(m) = &c.motivo {
                hoja.insert_note(fila, columna, &Note::new(m.as_str()).add_author_prefix(false))?;
            }
        }
        hoja.write_string(fila, simples.len() as u16 + 2, recortar(&a_revisar(r)))?;
    }
    hoja.set_freeze_panes(1, 0)?;
    hoja.autofit();

    for (i, nombre) in tablas.iter().enumerate() {
        // Excel limita a 31 letras el nombre de una hoja y prohíbe algunos signos.
        let limpio: String = nombre.chars().filter(|c| !"[]:*?/\\'".contains(*c)).take(26).collect();
        let hoja = libro.add_worksheet().set_name(format!("{} {}", i + 1, limpio.trim()).trim())?;
        hoja.write_string_with_format(0, 0, "Archivo", &negrita)?;
        let mut fila = 1;
        for r in registros {
            for f in r.campo(nombre).map_or(&[][..], |c| &c.filas) {
                hoja.write_string(fila, 0, recortar(&r.archivo))?;
                for (j, celda) in f.iter().enumerate().take(200) {
                    let numero = TipoCampo::Importe.exacto(celda).filter(|n| n.aviso.is_none() && !es_codigo(celda));
                    match numero.and_then(|n| n.valor.parse::<f64>().ok()) {
                        Some(v) => hoja.write_number(fila, j as u16 + 1, v)?,
                        None => hoja.write_string(fila, j as u16 + 1, recortar(celda))?,
                    };
                }
                fila += 1;
            }
        }
        hoja.set_freeze_panes(1, 0)?;
        hoja.autofit();
    }
    libro.save_to_buffer()
}

/// «00123» o un número muy largo son códigos: como cifra perderían dígitos.
#[cfg(feature = "excel")]
fn es_codigo(celda: &str) -> bool {
    let cifras = celda.chars().filter(char::is_ascii_digit).count();
    cifras > 15 || (celda.starts_with('0') && celda.len() > 1 && !celda.starts_with("0,") && !celda.starts_with("0."))
}

/// Una celda de Excel admite 32 767 caracteres.
#[cfg(feature = "excel")]
fn recortar(texto: &str) -> String {
    texto.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).take(32_000).collect()
}
