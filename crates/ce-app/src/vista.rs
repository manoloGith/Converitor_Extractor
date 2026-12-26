//! Pasa el documento a lo que enseña la ventana.

use crate::{BloqueVista, CeldaVista, Marco};
use ce_edicion::{Sitio, texto_editable};
use ce_modelo::{Alineacion, Bloque, Linea, Pagina, Palabra, Rect, TipoBloque, TipoControl, Tramo, tramos_parrafo};
use slint::{Image, ModelRc, Rgb8Pixel, SharedPixelBuffer, StyledText, VecModel};

/// Mismo orden que `Estilo.tipos` en la interfaz.
pub const TIPOS: [TipoBloque; 12] = [
    TipoBloque::Titulo,
    TipoBloque::Parrafo,
    TipoBloque::Lista,
    TipoBloque::Tabla,
    TipoBloque::Imagen,
    TipoBloque::Leyenda,
    TipoBloque::Encabezado,
    TipoBloque::Pie,
    TipoBloque::NumeroPagina,
    TipoBloque::NotaPie,
    TipoBloque::Formula,
    TipoBloque::Sello,
];
pub const NOMBRES: [&str; 12] = [
    "Título", "Párrafo", "Lista", "Tabla", "Imagen", "Leyenda", "Encabezado", "Pie de página", "Número de página",
    "Nota al pie", "Fórmula", "Sello",
];
/// Color de los recuadros de campos, en `Estilo.color`.
pub const TIPO_CAMPO: i32 = 100;
/// Color de una zona de la que aún no se sabe qué es.
pub const TIPO_ZONA: i32 = 101;
/// El de las firmas.
const FIRMA: i32 = 102;

pub fn numero_de_tipo(t: TipoBloque) -> i32 {
    TIPOS.iter().position(|x| *x == t).unwrap_or(1) as i32
}

pub fn modelo<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

pub fn a_imagen(i: &image::RgbImage) -> Image {
    Image::from_rgb8(SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(i.as_raw(), i.width(), i.height()))
}

pub fn marco(id: &str, caja: &Rect, tipo: i32, etiqueta: &str, elegido: bool) -> Marco {
    Marco { id: id.into(), x: caja.x, y: caja.y, ancho: caja.ancho, alto: caja.alto, tipo, etiqueta: etiqueta.into(), elegido }
}

pub fn marcos(p: &Pagina, elegido: Option<&str>) -> Vec<Marco> {
    let mut v: Vec<Marco> = p
        .bloques
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let es = Some(b.id.as_str()) == elegido;
            let n = numero_de_tipo(b.tipo);
            let etiqueta = if es { format!("{}. {}", i + 1, NOMBRES[n as usize]) } else { String::new() };
            marco(&b.id, &b.caja, n, &etiqueta, es)
        })
        .collect();
    // El elegido, encima de todos.
    v.sort_by_key(|m| m.elegido);
    v
}

pub fn dudas(p: &Pagina) -> Vec<Marco> {
    let con_texto = p.bloques.iter().filter(|b| b.tipo != TipoBloque::Imagen);
    con_texto.flat_map(Bloque::palabras).filter(|w| w.es_dudosa()).map(|w| marco("", &w.caja, 0, "", false)).collect()
}

/// Firmas encontradas en la página.
pub fn firmas(p: &Pagina) -> Vec<Marco> {
    let firmas = p.controles.iter().filter(|c| c.tipo == TipoControl::Firma);
    firmas.map(|c| marco("", &c.caja, FIRMA, "Firma", false)).collect()
}

/// Escapa los signos que en Markdown tienen significado.
fn escapar(t: &str, salida: &mut String) {
    for c in t.chars() {
        if c.is_ascii_punctuation() {
            salida.push('\\');
        }
        salida.push(c);
    }
}

/// Texto con algunas palabras señaladas en otro color y subrayadas.
fn con_marcas(tramos: &[Tramo], negrita: bool, marcar: impl Fn(usize, &Palabra) -> bool) -> StyledText {
    let mut md = String::new();
    for (i, t) in tramos.iter().enumerate() {
        match t.separador {
            Some('\n') => md.push_str("\\\n"),
            Some(c) => md.push(c),
            None => {}
        }
        let marcada = marcar(i, t.palabra);
        let fuerte = negrita || t.palabra.estilo.as_ref().is_some_and(|e| e.negrita);
        md.push_str(if fuerte { "**" } else { "" });
        md.push_str(if marcada { "<font color='#c77700'><u>" } else { "" });
        escapar(t.texto, &mut md);
        md.push_str(if marcada { "</u></font>" } else { "" });
        md.push_str(if fuerte { "**" } else { "" });
    }
    StyledText::from_markdown(&md).unwrap_or_else(|_| {
        let texto: String = tramos.iter().flat_map(|t| t.separador.into_iter().chain(t.texto.chars())).collect();
        StyledText::from_plain_text(&texto)
    })
}

/// Las palabras con cada renglón en el suyo.
fn por_renglones(lineas: &[Linea]) -> Vec<Tramo<'_>> {
    let mut v: Vec<Tramo> = Vec::new();
    for (linea, l) in lineas.iter().enumerate() {
        for (j, palabra) in l.palabras.iter().enumerate() {
            let separador = (!v.is_empty()).then_some(if j == 0 { '\n' } else { ' ' });
            v.push(Tramo { separador, texto: &palabra.texto, palabra, linea });
        }
    }
    v
}

pub fn contexto(l: &Linea, palabra: usize) -> StyledText {
    con_marcas(&por_renglones(std::slice::from_ref(l)), false, |i, _| i == palabra)
}

fn con_dudas(tramos: &[Tramo], negrita: bool) -> StyledText {
    con_marcas(tramos, negrita, |_, w| w.es_dudosa())
}

/// Lo que está elegido en la página.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Eleccion {
    pub bloque: Option<String>,
    pub celda: Option<usize>,
    /// La otra esquina, si hay varias celdas elegidas.
    pub hasta: Option<usize>,
}

fn numero_de_alineacion(a: Alineacion) -> i32 {
    match a {
        Alineacion::Centro => 1,
        Alineacion::Derecha => 2,
        _ => 0,
    }
}

pub fn bloque(b: &Bloque, eleccion: &Eleccion, ancho_panel: f32) -> BloqueVista {
    let tipo = numero_de_tipo(b.tipo);
    let elegido = eleccion.bloque.as_deref() == Some(&b.id);
    let (celdas, alto_tabla) = celdas(b, elegido.then_some(eleccion), ancho_panel - 45.0);
    let seguido = matches!(b.tipo, TipoBloque::Titulo | TipoBloque::Parrafo | TipoBloque::NotaPie | TipoBloque::Leyenda);
    BloqueVista {
        id: b.id.as_str().into(),
        tipo,
        etiqueta: NOMBRES[tipo as usize].into(),
        nivel: b.nivel.unwrap_or(2).into(),
        alineacion: numero_de_alineacion(b.alineacion),
        texto: texto_editable(&b.lineas).into(),
        vista: con_dudas(&if seguido { tramos_parrafo(&b.lineas) } else { por_renglones(&b.lineas) }, b.tipo == TipoBloque::Titulo),
        elegido,
        alto_tabla,
        celdas: modelo(celdas),
    }
}

/// Coloca las celdas: anchos en proporción al original y altos según su texto.
fn celdas(b: &Bloque, eleccion: Option<&Eleccion>, ancho: f32) -> (Vec<CeldaVista>, f32) {
    let Some(t) = &b.tabla else { return (Vec::new(), 0.0) };
    let marcadas = eleccion.map(|e| e.celdas(t)).unwrap_or_default();
    let total: f32 = t.anchos.iter().sum::<f32>().max(1.0);
    // A cada columna, el ancho de su palabra más larga; lo que sobra, en proporción a la original.
    let mut palabra = vec![1usize; t.anchos.len()];
    for c in t.celdas.iter().filter(|c| c.columnas_unidas == 1) {
        let larga = c.lineas.iter().flat_map(|l| &l.palabras).map(|w| w.texto.chars().count()).max().unwrap_or(1);
        if let Some(n) = palabra.get_mut(c.columna as usize) {
            *n = (*n).max(larga);
        }
    }
    let minimos: Vec<f32> = palabra.iter().map(|&n| (n as f32 * 7.5 + 12.0) / ancho.max(100.0)).collect();
    let sobra = (1.0 - minimos.iter().sum::<f32>()).max(0.0);
    let partes: Vec<f32> = t.anchos.iter().zip(minimos).map(|(a, m)| m + sobra * a / total).collect();
    let suma: f32 = partes.iter().sum();
    let x: Vec<f32> = std::iter::once(0.0)
        .chain(partes.iter().scan(0.0, |s, p| {
            *s += p / suma;
            Some(*s)
        }))
        .collect();
    let mut altos = vec![24.0f32; t.filas as usize];
    let textos: Vec<String> = t.celdas.iter().map(|c| texto_editable(&c.lineas)).collect();
    let borde = |i: u32| x[(i as usize).min(x.len() - 1)];
    let alto_de = |c: &ce_modelo::Celda, texto: &str| {
        let letras = (((borde(c.columna + c.columnas_unidas) - borde(c.columna)) * ancho - 10.0) / 6.6).max(1.0);
        let renglones: f32 = texto.lines().map(|l| (l.chars().count() as f32 / letras).ceil().max(1.0)).sum();
        renglones.max(1.0) * 16.5 + 8.0
    };
    for (c, texto) in t.celdas.iter().zip(&textos).filter(|(c, _)| c.filas_unidas == 1) {
        let alto = &mut altos[c.fila as usize];
        *alto = alto.max(alto_de(c, texto));
    }
    for (c, texto) in t.celdas.iter().zip(&textos).filter(|(c, _)| c.filas_unidas > 1) {
        // Lo que no cabe en sus filas agranda la última.
        let filas = c.fila as usize..(c.fila + c.filas_unidas) as usize;
        let falta = alto_de(c, texto) - altos[filas.clone()].iter().sum::<f32>();
        altos[filas.end - 1] += falta.max(0.0);
    }
    let y = |i: u32| altos[..i as usize].iter().sum::<f32>();
    let vistas = t
        .celdas
        .iter()
        .zip(textos)
        .enumerate()
        .map(|(i, (c, texto))| CeldaVista {
            indice: i as i32,
            x: borde(c.columna),
            ancho: borde(c.columna + c.columnas_unidas) - borde(c.columna),
            y: y(c.fila),
            alto: y(c.fila + c.filas_unidas) - y(c.fila),
            texto: texto.into(),
            vista: con_dudas(&por_renglones(&c.lineas), false),
            // Con varias celdas elegidas no se escribe en ninguna.
            elegida: marcadas == [i],
            marcada: marcadas.contains(&i),
            alineacion: numero_de_alineacion(c.alineacion),
        })
        .collect();
    (vistas, altos.iter().sum::<f32>() + 1.0)
}

pub fn plural(n: usize, uno: &str, varios: &str) -> String {
    if n == 1 { format!("1 {uno}") } else { format!("{n} {varios}") }
}

pub fn eleccion_de(s: &Sitio) -> Eleccion {
    Eleccion { bloque: Some(s.bloque.clone()), celda: s.celda, hasta: None }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_markdown_no_altera_el_texto() {
        let raros = "*uno* _dos_ <b>tres</b> 1. # cinco [a](b) \\ `x` & $ ~~z~~ 5€ «ñ» - |";
        let palabras = raros
            .split(' ')
            .map(|t| Palabra { texto: t.into(), caja: Rect::default(), confianza: 0.5, estilo: None, texto_ocr: None, lecturas: vec![] })
            .collect();
        let l = Linea { caja: Rect::default(), palabras };
        let mut md = String::new();
        escapar(raros, &mut md);
        assert!(StyledText::from_markdown(&md).is_ok());
        // Si el Markdown no se entendiera, saldría como texto plano y sería igual a este.
        assert_ne!(con_marcas(&por_renglones(&[l.clone(), l.clone()]), true, |_, _| true), StyledText::from_plain_text(&format!("{raros}\n{raros}")));
        let sin = con_marcas(&por_renglones(std::slice::from_ref(&l)), false, |_, _| false);
        assert_eq!(format!("{sin:?}").contains("**"), false);
    }

    #[test]
    fn tipos_y_nombres_cuadran() {
        for (i, t) in TIPOS.iter().enumerate() {
            assert_eq!(numero_de_tipo(*t), i as i32);
        }
        assert_eq!(TIPOS.len(), NOMBRES.len());
    }
}
