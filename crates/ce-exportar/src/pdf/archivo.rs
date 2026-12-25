//! PDF/A-2u hecho desde cero con la imagen de cada página y su texto.

use super::capa::{self, Fuente, comprimido};
use crate::{ErrorExportar, Imagenes};
use ce_modelo::Documento;
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageError, RgbImage, imageops};
use lopdf::{Dictionary, Document, Object, Stream, StringFormat, dictionary};
use std::hash::{DefaultHasher, Hash, Hasher};

const CALIDAD: u8 = 80;

pub fn crear(doc: &Documento, imagenes: &dyn Imagenes) -> Result<(Document, Vec<String>), ErrorExportar> {
    let mut pdf = Document::with_version("1.7");
    let id_paginas = pdf.new_object_id();
    let id_fuente = pdf.new_object_id();
    let mut fuente = Fuente::default();
    let mut hijas = Vec::new();
    let mut avisos = Vec::new();
    let mut huella = DefaultHasher::new();
    for pagina in &doc.paginas {
        let error = |e| ErrorExportar::Imagen(pagina.numero, e);
        let imagen = match imagenes.pagina(pagina) {
            Ok(i) => i,
            // La página ya falló al analizarla: se avisa y se sigue.
            Err(_) if pagina.error.is_some() => None,
            Err(e) => return Err(error(e)),
        };
        let mut contenido = Vec::new();
        let mut objetos = Dictionary::new();
        match imagen {
            Some(imagen) => {
                let id = pdf.add_object(a_jpeg(imagen).map_err(|e| error(e.into()))?);
                objetos.set("Imagen", id);
                contenido.extend(format!("q {:.2} 0 0 {:.2} 0 0 cm /Imagen Do Q\n", pagina.ancho, pagina.alto).bytes());
            }
            None => avisos.push(format!("La página {} va sin imagen.", pagina.numero)),
        }
        contenido.extend(capa::escribir(pagina, &mut fuente, "Texto", |_| true, |x, y| (x, pagina.alto - y)));
        contenido.hash(&mut huella);
        let contenido = pdf.add_object(comprimido(Dictionary::new(), contenido));
        hijas.push(Object::Reference(pdf.add_object(dictionary! {
            "Type" => "Page", "Parent" => id_paginas, "Contents" => contenido,
            "MediaBox" => vec![0.into(), 0.into(), pagina.ancho.into(), pagina.alto.into()],
            "Resources" => dictionary! { "XObject" => objetos, "Font" => dictionary! { "Texto" => id_fuente } },
        })));
    }
    fuente.guardar(&mut pdf, id_fuente);
    let total = hijas.len() as i64;
    pdf.set_object(id_paginas, dictionary! { "Type" => "Pages", "Kids" => hijas, "Count" => total });

    let perfil = pdf.add_object(comprimido(dictionary! { "N" => 3 }, perfil_srgb()));
    let salida = dictionary! {
        "Type" => "OutputIntent", "S" => "GTS_PDFA1", "OutputConditionIdentifier" => Object::string_literal("sRGB"),
        "Info" => Object::string_literal("sRGB"), "DestOutputProfile" => perfil,
    };
    // Los metadatos van sin comprimir para que los archivos los puedan leer.
    let metadatos = Stream::new(dictionary! { "Type" => "Metadata", "Subtype" => "XML" }, xmp(&doc.archivo).into_bytes())
        .with_compression(false);
    let metadatos = pdf.add_object(metadatos);
    let catalogo = pdf.add_object(dictionary! {
        "Type" => "Catalog", "Pages" => id_paginas, "Metadata" => metadatos, "OutputIntents" => vec![salida.into()],
        "Lang" => Object::string_literal(doc.idioma.as_str()),
    });
    pdf.trailer.set("Root", catalogo);
    let huella = huella.finish();
    let id: Vec<u8> = huella.to_be_bytes().into_iter().chain((!huella).to_be_bytes()).collect();
    let id = Object::String(id, StringFormat::Hexadecimal);
    pdf.trailer.set("ID", vec![id.clone(), id]);
    Ok((pdf, avisos))
}

/// Imagen comprimida, en gris si la página no tiene color.
fn a_jpeg(imagen: RgbImage) -> Result<Stream, ImageError> {
    let (ancho, alto) = imagen.dimensions();
    let con_color = imagen.pixels().step_by(3).filter(|p| p.0.iter().max().unwrap_or(&0) - p.0.iter().min().unwrap_or(&0) > 40);
    let gris = con_color.count() * 3 * 5000 < (ancho * alto) as usize;
    let imagen =
        if gris { DynamicImage::ImageLuma8(imageops::grayscale(&imagen)) } else { DynamicImage::ImageRgb8(imagen) };
    let mut jpeg = Vec::new();
    imagen.write_with_encoder(JpegEncoder::new_with_quality(&mut jpeg, CALIDAD))?;
    let dic = dictionary! {
        "Type" => "XObject", "Subtype" => "Image", "Width" => i64::from(ancho), "Height" => i64::from(alto),
        "ColorSpace" => if gris { "DeviceGray" } else { "DeviceRGB" }, "BitsPerComponent" => 8, "Filter" => "DCTDecode",
    };
    Ok(Stream::new(dic, jpeg).with_compression(false))
}

fn xmp(archivo: &str) -> String {
    let titulo = archivo.rsplit_once('.').map_or(archivo, |(n, _)| n);
    let titulo = crate::word::xml::escapar(titulo);
    format!(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
         <x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
         <rdf:Description rdf:about=\"\" xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\" \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\
         <pdfaid:part>2</pdfaid:part><pdfaid:conformance>U</pdfaid:conformance>\
         <dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">{titulo}</rdf:li></rdf:Alt></dc:title>\
         </rdf:Description></rdf:RDF></x:xmpmeta>\n<?xpacket end=\"w\"?>"
    )
}

/// Perfil de color sRGB (ICC versión 2), con los valores de la norma IEC 61966-2.1.
fn perfil_srgb() -> Vec<u8> {
    let fijo = |v: f64| ((v * 65536.0).round() as i32).to_be_bytes();
    let xyz = |v: [f64; 3]| -> Vec<u8> {
        [&b"XYZ \0\0\0\0"[..], &fijo(v[0]), &fijo(v[1]), &fijo(v[2])].concat()
    };
    let mut descripcion = b"desc\0\0\0\0\0\0\0\x05sRGB\0".to_vec();
    descripcion.extend([0; 78]);
    let mut curva = b"curv\0\0\0\0".to_vec();
    curva.extend(1024u32.to_be_bytes());
    for i in 0..1024 {
        let v = f64::from(i) / 1023.0;
        let lineal = if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        curva.extend(((lineal * 65535.0).round() as u16).to_be_bytes());
    }
    let datos: Vec<(&[&[u8; 4]], Vec<u8>)> = vec![
        (&[b"desc"], descripcion),
        (&[b"cprt"], b"text\0\0\0\0CC0\0".to_vec()),
        (&[b"wtpt"], xyz([0.9505, 1.0, 1.0891])),
        (&[b"rXYZ"], xyz([0.43607, 0.22249, 0.01392])),
        (&[b"gXYZ"], xyz([0.38515, 0.71687, 0.09708])),
        (&[b"bXYZ"], xyz([0.14307, 0.06061, 0.71410])),
        (&[b"rTRC", b"gTRC", b"bTRC"], curva),
    ];
    let etiquetas: usize = datos.iter().map(|(n, _)| n.len()).sum();
    let inicio = 128 + 4 + 12 * etiquetas;
    let mut indice = (etiquetas as u32).to_be_bytes().to_vec();
    let mut cuerpo = Vec::new();
    for (nombres, dato) in &datos {
        for nombre in *nombres {
            indice.extend_from_slice(*nombre);
            indice.extend(((inicio + cuerpo.len()) as u32).to_be_bytes());
            indice.extend((dato.len() as u32).to_be_bytes());
        }
        cuerpo.extend(dato);
        cuerpo.resize(cuerpo.len().next_multiple_of(4), 0);
    }
    let mut perfil = ((inicio + cuerpo.len()) as u32).to_be_bytes().to_vec();
    perfil.extend(b"\0\0\0\0\x02\x10\0\0mntrRGB XYZ \x07\xEA\0\x01\0\x01\0\0\0\0\0\0acsp");
    perfil.resize(68, 0);
    perfil.extend(xyz([0.9642, 1.0, 0.8249]).split_off(8));
    perfil.resize(128, 0);
    perfil.extend(indice);
    perfil.extend(cuerpo);
    perfil
}
