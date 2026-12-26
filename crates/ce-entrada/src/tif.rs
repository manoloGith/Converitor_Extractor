//! TIFF, con una o varias páginas y las compresiones que usan los escáneres y los faxes.

use crate::imagen::codificar;
use crate::pdf::{Hoja, diccionario};
use crate::{ErrorEntrada, MAXIMO};
use image::metadata::Orientation;
use image::{DynamicImage, GrayImage, RgbImage};
use lopdf::{Stream, dictionary};
use std::io::Cursor;
use tiff::decoder::{Decoder, DecodingResult, Limits};
use tiff::tags::Tag;
use tiff::{ColorType, TiffError};

/// Páginas que se leen como mucho, por si el archivo es malicioso.
const PAGINAS: usize = 5000;

type Lector<'a> = Decoder<Cursor<&'a [u8]>>;

fn error(e: TiffError) -> ErrorEntrada {
    ErrorEntrada::Imagen(e.to_string())
}

fn no_admitido(que: &str) -> ErrorEntrada {
    ErrorEntrada::Imagen(format!("{que} no se puede abrir; guárdalo como PNG o PDF"))
}

fn abrir(datos: &[u8]) -> Result<Lector<'_>, ErrorEntrada> {
    let mut limites = Limits::default();
    limites.decoding_buffer_size = MAXIMO;
    limites.intermediate_buffer_size = MAXIMO;
    Ok(Decoder::new(Cursor::new(datos)).map_err(error)?.with_limits(limites))
}

pub fn leer(datos: &[u8]) -> Result<Vec<Hoja>, ErrorEntrada> {
    let mut tif = abrir(datos)?;
    let mut hojas = Vec::new();
    loop {
        // El bit 1 marca las miniaturas, que no son páginas.
        let miniatura = entero(&mut tif, Tag::NewSubfileType).unwrap_or(0) & 1 == 1;
        if !miniatura {
            hojas.push(pagina(&mut tif, datos)?);
        }
        if !tif.more_images() || hojas.len() >= PAGINAS {
            break;
        }
        tif.next_image().map_err(error)?;
    }
    if hojas.is_empty() { Err(ErrorEntrada::Imagen("el TIFF no tiene páginas".into())) } else { Ok(hojas) }
}

fn entero(tif: &mut Lector, tag: Tag) -> Option<u32> {
    tif.find_tag_unsigned(tag).ok().flatten()
}

fn pagina(tif: &mut Lector, datos: &[u8]) -> Result<Hoja, ErrorEntrada> {
    let (ancho, alto) = tif.dimensions().map_err(error)?;
    if ancho == 0 || alto == 0 {
        return Err(ErrorEntrada::Imagen("la página está vacía".into()));
    }
    let unidad = if entero(tif, Tag::ResolutionUnit) == Some(3) { 2.54 } else { 1.0 };
    let mut medida = |tag| tif.get_tag_f32(tag).ok().map(|v| v * unidad);
    let ppp = medida(Tag::XResolution).zip(medida(Tag::YResolution));
    let giro = entero(tif, Tag::Orientation).and_then(|o| Orientation::from_exif(o.min(255) as u8)).unwrap_or(Orientation::NoTransforms);
    let tiras = match (entero(tif, Tag::Compression), entero(tif, Tag::PhotometricInterpretation)) {
        (Some(2 | 3), _) => fax(tif, datos, ancho, alto)?,
        (Some(6), _) => return Err(no_admitido("un TIFF con JPEG antiguo")),
        (_, Some(3)) => vec![(alto, codificar(con_paleta(tif, datos, ancho, alto)?))],
        _ => vec![(alto, codificar(decodificar(tif, ancho, alto)?))],
    };
    Ok(Hoja { ancho, alto, ppp, giro, tiras, perfil: None })
}

/// Las compresiones de fax del grupo 3 las entiende el PDF: se copian sin descomprimir.
fn fax(tif: &mut Lector, datos: &[u8], ancho: u32, alto: u32) -> Result<Vec<(u32, Stream)>, ErrorEntrada> {
    let modificado = entero(tif, Tag::Compression) == Some(2);
    let opciones = if modificado { 0 } else { entero(tif, Tag::Unknown(292)).unwrap_or(0) };
    let del_reves = entero(tif, Tag::FillOrder) == Some(2);
    // En un fax lo normal es que el cero sea blanco.
    let cero_negro = entero(tif, Tag::PhotometricInterpretation) == Some(1);
    let filas = entero(tif, Tag::RowsPerStrip).unwrap_or(alto).clamp(1, alto);
    let inicios = tif.get_tag_u64_vec(Tag::StripOffsets).map_err(error)?;
    let largos = tif.get_tag_u64_vec(Tag::StripByteCounts).map_err(error)?;
    let mut tiras = Vec::new();
    let mut faltan = alto;
    for (inicio, largo) in inicios.into_iter().zip(largos) {
        if faltan == 0 {
            break;
        }
        let (inicio, fin) = (inicio as usize, inicio.saturating_add(largo).min(datos.len() as u64) as usize);
        let trozo = datos.get(inicio..fin).ok_or_else(|| ErrorEntrada::Imagen("el TIFF está incompleto".into()))?;
        let trozo = if del_reves { trozo.iter().map(|b| b.reverse_bits()).collect() } else { trozo.to_vec() };
        let tira = filas.min(faltan);
        faltan -= tira;
        let mut dic = diccionario(ancho, tira, "DeviceGray", 1);
        dic.set("Filter", "CCITTFaxDecode");
        dic.set(
            "DecodeParms",
            dictionary! {
                // Mayor que cero: cada renglón puede ir en una dimensión o en dos.
                "K" => i64::from(opciones & 1),
                "Columns" => i64::from(ancho),
                "Rows" => i64::from(tira),
                "EncodedByteAlign" => modificado || opciones & 4 != 0,
                "EndOfBlock" => false,
                "BlackIs1" => cero_negro,
            },
        );
        tiras.push((tira, Stream::new(dic, trozo).with_compression(false)));
    }
    if tiras.is_empty() { Err(ErrorEntrada::Imagen("el TIFF está incompleto".into())) } else { Ok(tiras) }
}

/// Muestras de la página en 8 bits, sin separar por planos, y cuántas lleva cada punto.
fn muestras(tif: &mut Lector, ancho: u32, alto: u32) -> Result<(Vec<u8>, usize, u8), ErrorEntrada> {
    let color = tif.colortype().map_err(error)?;
    let (bits, canales) = (color.bit_depth(), usize::from(color.num_samples()));
    let mut leido = DecodingResult::U8(Vec::new());
    let orden = tif.read_image_to_buffer(&mut leido).map_err(error)?;
    if leido.as_buffer(0).byte_len() < orden.complete_len {
        return Err(ErrorEntrada::Imagen("es demasiado grande".into()));
    }
    let puntos = ancho as usize * alto as usize;
    let valores = match leido {
        DecodingResult::U8(v) if bits == 8 => v,
        DecodingResult::U8(v) if bits < 8 => {
            // Varias muestras por byte, y cada fila empieza en un byte nuevo.
            let por_fila = ancho as usize * if orden.planes > 1 { 1 } else { canales };
            let (bits, mascara) = (usize::from(bits), (1u8 << bits) - 1);
            v.chunks((por_fila * bits).div_ceil(8))
                .flat_map(|fila| (0..por_fila).map(move |i| fila.get(i * bits / 8).map_or(0, |b| b >> (8 - bits - i * bits % 8)) & mascara))
                .collect()
        }
        DecodingResult::U16(v) if bits == 16 => v.into_iter().map(|n| (n >> 8) as u8).collect(),
        _ => return Err(no_admitido("un TIFF con este tipo de color")),
    };
    if valores.len() < puntos * canales {
        return Err(ErrorEntrada::Imagen("el TIFF está incompleto".into()));
    }
    let valores = if orden.planes > 1 {
        (0..puntos * canales).map(|i| valores[i % canales * puntos + i / canales]).collect()
    } else {
        valores
    };
    Ok((valores, canales, bits))
}

fn decodificar(tif: &mut Lector, ancho: u32, alto: u32) -> Result<DynamicImage, ErrorEntrada> {
    let color = tif.colortype().map_err(error)?;
    let (v, canales, bits) = muestras(tif, ancho, alto)?;
    let v: Vec<u8> = if bits < 8 {
        let maximo = (1u16 << bits) - 1;
        v.into_iter().map(|n| (u16::from(n) * 255 / maximo) as u8).collect()
    } else {
        v
    };
    let puntos = v.chunks_exact(canales);
    let papel = |c: u8, a: u8| ((u32::from(c) * u32::from(a) + 255 * (255 - u32::from(a)) + 127) / 255) as u8;
    let tinta = |c: u8, k: u8| (u32::from(255 - c) * u32::from(255 - k) / 255) as u8;
    let gris = |v: Vec<u8>| GrayImage::from_raw(ancho, alto, v).map(DynamicImage::ImageLuma8);
    let rgb = |v: Vec<u8>| RgbImage::from_raw(ancho, alto, v).map(DynamicImage::ImageRgb8);
    match color {
        ColorType::Gray(_) => gris(v),
        ColorType::GrayA(_) => gris(puntos.map(|p| papel(p[0], p[1])).collect()),
        // Gris con canales de más: solo el primero es la imagen.
        ColorType::Multiband { .. } if matches!(entero(tif, Tag::PhotometricInterpretation), Some(0 | 1)) => gris(puntos.map(|p| p[0]).collect()),
        // El JPEG de dentro del TIFF ya sale en RGB.
        ColorType::RGB(_) => rgb(v),
        ColorType::YCbCr(_) if entero(tif, Tag::Compression) == Some(7) => rgb(v),
        ColorType::RGBA(_) => rgb(puntos.flat_map(|p| [papel(p[0], p[3]), papel(p[1], p[3]), papel(p[2], p[3])]).collect()),
        ColorType::CMYK(_) | ColorType::CMYKA(_) => rgb(puntos.flat_map(|p| [tinta(p[0], p[3]), tinta(p[1], p[3]), tinta(p[2], p[3])]).collect()),
        _ => None,
    }
    .ok_or_else(|| no_admitido("un TIFF con este tipo de color"))
}

/// Imagen con una tabla de colores.
///
/// La librería no las lee, así que se le presenta como si fuera gris: los
/// valores que devuelve son las posiciones en la tabla.
fn con_paleta(tif: &mut Lector, datos: &[u8], ancho: u32, alto: u32) -> Result<DynamicImage, ErrorEntrada> {
    let paleta = tif.get_tag_u16_vec(Tag::ColorMap).map_err(error)?;
    let ifd = tif.ifd_pointer().ok_or_else(|| no_admitido("este TIFF"))?.0 as usize;
    let otro_orden = datos.starts_with(b"MM");
    let numero = |b: &[u8]| {
        let b = [b[0], b[1]];
        if otro_orden { u16::from_be_bytes(b) } else { u16::from_le_bytes(b) }
    };
    let mut copia = datos.to_vec();
    let entradas = datos.get(ifd..ifd + 2).map_or(0, |b| usize::from(numero(b)));
    let color = (0..entradas).map(|i| ifd + 2 + 12 * i).find(|&p| datos.get(p..p + 12).is_some_and(|e| numero(e) == 262));
    // Las variantes de más de 4 GB (BigTIFF) tienen otra forma.
    let Some(p) = color.filter(|_| datos[2] == 42 || datos[3] == 42) else { return Err(no_admitido("este TIFF")) };
    copia[p + 8..p + 10].copy_from_slice(&if otro_orden { 1u16.to_be_bytes() } else { 1u16.to_le_bytes() });
    let mut gris = abrir(&copia)?;
    // `abrir` se coloca en la primera página; se avanza hasta la que toca.
    while gris.ifd_pointer().is_none_or(|i| i.0 as usize != ifd) {
        gris.next_image().map_err(error)?;
    }
    let (v, canales, _) = muestras(&mut gris, ancho, alto)?;
    let colores = paleta.len() / 3;
    // Algunos programas guardan la tabla con valores de 0 a 255 en vez de hasta 65535.
    let salto = if paleta.iter().all(|&c| c < 256) { 0 } else { 8 };
    let rgb = v.chunks_exact(canales).flat_map(|p| [0, 1, 2].map(|c| paleta.get(c * colores + usize::from(p[0])).map_or(0, |v| (v >> salto) as u8)));
    Ok(DynamicImage::ImageRgb8(RgbImage::from_raw(ancho, alto, rgb.collect()).ok_or_else(|| no_admitido("este TIFF"))?))
}

