//! PostScript y EPS, con el intérprete `stet`, escrito en Rust y de licencia libre.

use crate::ErrorEntrada;
use std::time::Duration;
use stet::{Interpreter, StetError};

/// Bytes del principio en los que se busca la marca de PostScript.
pub const CABECERA: usize = 4096;
/// Un PostScript es un programa y puede no terminar nunca.
const TIEMPO: Duration = Duration::from_secs(90);
const MEMORIA: usize = 1 << 30;
/// Los programas muy anidados gastan mucha pila.
const PILA: usize = 64 << 20;
const PPP: f64 = 300.0;
const A4: (f64, f64) = (595.0, 842.0);
/// Marca de Windows y de las impresoras delante y detrás del trabajo.
const PJL: &[u8] = b"\x1b%-12345X";
const EPS_DE_DOS: [u8; 4] = [0xc5, 0xd0, 0xd3, 0xc6];

/// Dónde empieza el programa: al principio, o detrás de las órdenes para la impresora.
fn inicio(datos: &[u8]) -> Option<usize> {
    let cabecera = &datos[..datos.len().min(CABECERA)];
    let blancos = cabecera.iter().take_while(|c| matches!(c, 4 | b' ' | b'\r' | b'\n' | b'\t' | 0xef | 0xbb | 0xbf)).count();
    if cabecera[blancos..].starts_with(b"%!") {
        return Some(blancos);
    }
    cabecera[blancos..].starts_with(PJL).then(|| cabecera.windows(2).position(|v| v == b"%!")).flatten()
}

pub fn es(datos: &[u8]) -> bool {
    datos.starts_with(&EPS_DE_DOS) || inicio(datos).is_some()
}

/// Deja solo el programa, sin lo que lo envuelve.
fn limpiar(datos: &[u8]) -> &[u8] {
    if datos.starts_with(&EPS_DE_DOS) {
        return sin_vista_previa(datos);
    }
    let datos = &datos[inicio(datos).unwrap_or(0)..];
    let fin = datos.windows(PJL.len()).rposition(|v| v == PJL).unwrap_or(datos.len());
    let datos = &datos[..fin];
    &datos[..datos.len() - datos.iter().rev().take_while(|c| **c == 4).count()]
}

/// El EPS de DOS lleva una cabecera con el sitio del programa y una vista previa.
fn sin_vista_previa(datos: &[u8]) -> &[u8] {
    let numero = |i: usize| datos.get(i..i + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let (inicio, largo) = (numero(4).min(datos.len()), numero(8));
    &datos[inicio..inicio.saturating_add(largo).min(datos.len())]
}

/// Hoja de partida, para los programas que no dicen la suya.
fn hoja(datos: &[u8]) -> (f64, f64) {
    let cabecera = String::from_utf8_lossy(&datos[..datos.len().min(CABECERA)]);
    let caja = cabecera.lines().find_map(|l| l.strip_prefix("%%BoundingBox:"));
    let lados: Vec<f64> = caja.unwrap_or_default().split_whitespace().filter_map(|n| n.parse().ok()).collect();
    // La caja ciñe lo dibujado, no el papel: el A4 solo se tumba o se agranda si no cabe.
    match lados[..] {
        [_, _, x, y] if x > A4.0 + 20.0 && x <= A4.1 + 20.0 && y <= A4.0 + 20.0 => (A4.1.max(x), A4.0.max(y)),
        [_, _, x, y] => (A4.0.max(x), A4.1.max(y)),
        _ => A4,
    }
}

pub fn convertir(datos: &[u8]) -> Result<Vec<u8>, ErrorEntrada> {
    let programa = limpiar(datos);
    std::thread::scope(|s| {
        let hilo = std::thread::Builder::new().name("postscript".into()).stack_size(PILA).spawn_scoped(s, || interpretar(programa))?;
        hilo.join().unwrap_or_else(|_| Err(ErrorEntrada::PostScript("no se puede interpretar".into())))
    })
}

fn interpretar(programa: &[u8]) -> Result<Vec<u8>, ErrorEntrada> {
    // Un documento no tiene por qué leer ni escribir archivos del equipo.
    stet::deny_host_access();
    let (ancho, alto) = hoja(programa);
    let mut interprete = Interpreter::builder().suppress_output().default_page_size(ancho, alto).build();
    let mut pasar = |programa: &[u8]| {
        let contexto = interprete.context();
        contexto.max_local_vm = MEMORIA;
        contexto.set_timeout(Some(TIEMPO));
        let pdf = interprete.render_to_pdf(programa, PPP).map_err(|e| match e {
            StetError::PostScript(m) if m.contains("timeout") => ErrorEntrada::Tiempo,
            StetError::PostScript(m) | StetError::Init(m) => ErrorEntrada::PostScript(m),
        })?;
        Ok::<_, ErrorEntrada>((pdf, !interprete.warnings().is_empty()))
    };
    let (mut pdf, sin_terminar) = pasar(programa)?;
    if sin_terminar {
        // Dibuja la última página pero no la da por acabada: la impresora no la sacaría.
        pdf = pasar(&[programa, b"\nshowpage\n"].concat())?.0;
    }
    let paginas = lopdf::Document::load_mem(&pdf).map_or(0, |d| d.get_pages().len());
    if paginas == 0 { Err(ErrorEntrada::SinPaginas) } else { Ok(pdf) }
}
