//! Escribe un PDF con una imagen por página.

use image::metadata::Orientation;
use lopdf::{Dictionary, Document, Object, Stream, dictionary};

/// Lados de un A4, en puntos.
const A4: (f32, f32) = (595.0, 842.0);
/// Lado máximo que admite un PDF, en puntos.
const LADO_MAXIMO: f32 = 14_400.0;

/// Una página, con su imagen ya codificada como la quiere el PDF.
pub struct Hoja {
    /// En píxeles, tal como está guardada, antes de girarla.
    pub ancho: u32,
    pub alto: u32,
    pub ppp: Option<(f32, f32)>,
    pub giro: Orientation,
    /// Las tiras de la imagen, de arriba abajo: su alto en píxeles y su contenido.
    pub tiras: Vec<(u32, Stream)>,
    pub perfil: Option<Vec<u8>>,
}

/// Datos comunes de una imagen de PDF.
pub fn diccionario(ancho: u32, alto: u32, color: &str, bits: i64) -> Dictionary {
    dictionary! {
        "Type" => "XObject",
        "Subtype" => "Image",
        "Width" => i64::from(ancho),
        "Height" => i64::from(alto),
        "ColorSpace" => color,
        "BitsPerComponent" => bits,
    }
}

/// Tamaño de la página en puntos, sin girar.
///
/// Las cámaras y las capturas de pantalla ponen 72 o 96 ppp sin que signifique
/// nada. En ese caso se supone una hoja A4, sin ampliar las imágenes pequeñas.
fn tamano(ancho: u32, alto: u32, ppp: Option<(f32, f32)>) -> (f32, f32) {
    let (w, h) = (ancho as f32, alto as f32);
    let creible = |(x, y): &(f32, f32)| x.max(*y) >= 100.0 && x.min(*y) >= 90.0 && x.max(*y) <= 4800.0;
    let (w, h) = match ppp.filter(creible) {
        Some((x, y)) => (w * 72.0 / x, h * 72.0 / y),
        None => {
            let (corto, largo) = (w.min(h), w.max(h));
            let mut escala = (A4.0 / corto).min(72.0 / 96.0);
            // Una captura muy larga no cabe en un A4 sin quedar ilegible.
            if largo <= 2.0 * corto {
                escala = escala.min(A4.1 / largo);
            }
            (w * escala, h * escala)
        }
    };
    let reduccion = (LADO_MAXIMO / w.max(h)).min(1.0);
    ((w * reduccion).max(3.0), (h * reduccion).max(3.0))
}

/// Matriz que lleva el cuadrado unidad de una imagen a su sitio en la página girada de `w` × `h`.
fn matriz(giro: Orientation, w: f32, h: f32) -> [f32; 6] {
    match giro {
        Orientation::NoTransforms => [w, 0.0, 0.0, h, 0.0, 0.0],
        Orientation::FlipHorizontal => [-w, 0.0, 0.0, h, w, 0.0],
        Orientation::Rotate180 => [-w, 0.0, 0.0, -h, w, h],
        Orientation::FlipVertical => [w, 0.0, 0.0, -h, 0.0, h],
        Orientation::Rotate90FlipH => [0.0, -h, -w, 0.0, w, h],
        Orientation::Rotate90 => [0.0, -h, w, 0.0, 0.0, h],
        Orientation::Rotate270FlipH => [0.0, h, w, 0.0, 0.0, 0.0],
        Orientation::Rotate270 => [0.0, h, -w, 0.0, w, 0.0],
    }
}

pub fn crear(hojas: Vec<Hoja>) -> Vec<u8> {
    let mut pdf = Document::with_version("1.5");
    let arbol = pdf.new_object_id();
    let mut paginas: Vec<Object> = Vec::new();
    for hoja in hojas {
        let (mut w, mut h) = tamano(hoja.ancho, hoja.alto, hoja.ppp);
        if matches!(hoja.giro, Orientation::Rotate90 | Orientation::Rotate270 | Orientation::Rotate90FlipH | Orientation::Rotate270FlipH) {
            (w, h) = (h, w);
        }
        let m = matriz(hoja.giro, w, h).map(|n| n.to_string()).join(" ");
        let mut contenido = format!("q {m} cm\n");
        let perfil = hoja.perfil.map(|p| pdf.add_object(comprimido(Dictionary::new(), p)));
        let mut imagenes = Dictionary::new();
        let mut hecho = 0;
        for (i, (alto, mut imagen)) in hoja.tiras.into_iter().enumerate() {
            if let Some(id) = perfil {
                con_perfil(&mut pdf, &mut imagen, id);
            }
            hecho += alto;
            let total = hoja.alto as f32;
            contenido += &format!("q 1 0 0 {} 0 {} cm /I{i} Do Q\n", alto as f32 / total, 1.0 - hecho as f32 / total);
            imagenes.set(format!("I{i}"), pdf.add_object(imagen));
        }
        contenido += "Q";
        let contenido = pdf.add_object(Stream::new(Dictionary::new(), contenido.into_bytes()));
        paginas.push(
            pdf.add_object(dictionary! {
                "Type" => "Page",
                "Parent" => arbol,
                "MediaBox" => vec![0.into(), 0.into(), w.into(), h.into()],
                "Resources" => dictionary! { "XObject" => imagenes },
                "Contents" => contenido,
            })
            .into(),
        );
    }
    let cuantas = paginas.len() as i64;
    pdf.objects.insert(arbol, dictionary! { "Type" => "Pages", "Count" => cuantas, "Kids" => paginas }.into());
    let catalogo = pdf.add_object(dictionary! { "Type" => "Catalog", "Pages" => arbol });
    pdf.trailer.set("Root", catalogo);
    let mut salida = Vec::new();
    pdf.save_to(&mut salida).expect("escribir en memoria no falla");
    salida
}

/// Pone a la imagen el perfil de color que traía.
fn con_perfil(pdf: &mut Document, imagen: &mut Stream, id: lopdf::ObjectId) {
    let Ok(color) = imagen.dict.get(b"ColorSpace").cloned() else { return };
    let n = if color.as_name().is_ok_and(|c| c == b"DeviceGray") { 1 } else { 3 };
    if let Ok(p) = pdf.get_object_mut(id).and_then(Object::as_stream_mut) {
        p.dict.set("N", n);
        p.dict.set("Alternate", color);
    }
    imagen.dict.set("ColorSpace", vec!["ICCBased".into(), id.into()]);
}

pub fn comprimido(dic: Dictionary, datos: Vec<u8>) -> Stream {
    let mut s = Stream::new(dic, datos);
    // Si no se puede comprimir, se queda como estaba, que también vale.
    let _ = s.compress();
    s
}

#[cfg(test)]
mod pruebas {
    use super::tamano;

    #[test]
    fn tamano_de_la_pagina() {
        let cerca = |a: (f32, f32), b: (f32, f32)| assert!((a.0 - b.0).abs() < 1.0 && (a.1 - b.1).abs() < 1.0, "{a:?} {b:?}");
        cerca(tamano(2480, 3508, Some((300.0, 300.0))), (595.0, 842.0));
        // Un fax tiene distinta resolución a lo ancho y a lo alto.
        cerca(tamano(1728, 1145, Some((204.0, 98.0))), (610.0, 841.0));
        // Una foto con los 72 ppp que ponen los móviles.
        cerca(tamano(3000, 4000, Some((72.0, 72.0))), (595.0, 793.0));
        cerca(tamano(4000, 3000, None), (793.0, 595.0));
        cerca(tamano(400, 200, None), (300.0, 150.0));
        // Captura larga de un móvil: se respeta el ancho.
        cerca(tamano(1080, 4320, None), (595.0, 2380.0));
        assert!(tamano(100, 60_000, None).1 <= 14_400.0);
    }
}
