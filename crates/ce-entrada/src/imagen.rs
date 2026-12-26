//! Imágenes de una sola página: JPEG, PNG, BMP, GIF y WebP.

use crate::pdf::{Hoja, comprimido, diccionario};
use crate::{ErrorEntrada, MAXIMO};
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use lopdf::Stream;
use std::io::Cursor;

fn error(e: image::ImageError) -> ErrorEntrada {
    ErrorEntrada::Imagen(e.to_string())
}

pub fn leer(datos: &[u8], formato: ImageFormat) -> Result<Hoja, ErrorEntrada> {
    let mut lector = ImageReader::with_format(Cursor::new(datos), formato);
    let mut limites = Limits::default();
    limites.max_alloc = Some(MAXIMO as u64);
    lector.limits(limites);
    let mut decodificador = lector.into_decoder().map_err(error)?;
    let (ancho, alto) = decodificador.dimensions();
    let giro = decodificador.orientation().unwrap_or(Orientation::NoTransforms);
    let mut perfil = decodificador.icc_profile().ok().flatten();
    let ppp = match formato {
        ImageFormat::Jpeg => ppp_jpeg(datos),
        ImageFormat::Png => ppp_png(datos),
        ImageFormat::Bmp => ppp_bmp(datos),
        _ => None,
    };
    let componentes = if formato == ImageFormat::Jpeg { componentes_jpeg(datos) } else { None };
    let imagen = match componentes {
        // El JPEG va tal cual: sin perder calidad ni ocupar más.
        Some(n @ (1 | 3)) => {
            let mut dic = diccionario(ancho, alto, if n == 1 { "DeviceGray" } else { "DeviceRGB" }, 8);
            dic.set("Filter", "DCTDecode");
            Stream::new(dic, datos.to_vec()).with_compression(false)
        }
        _ => {
            let imagen = DynamicImage::from_decoder(decodificador).map_err(error)?;
            if componentes == Some(4) {
                // El perfil es para CMYK y la imagen ya está en RGB.
                perfil = None;
            }
            codificar(sobre_blanco(imagen))
        }
    };
    // El perfil tiene que ser para el mismo tipo de color que la imagen.
    let gris = imagen.dict.get(b"ColorSpace").and_then(|c| c.as_name()).is_ok_and(|c| c == b"DeviceGray");
    let perfil = perfil.filter(|p| p.get(16..20) == Some(if gris { b"GRAY" } else { b"RGB " }));
    Ok(Hoja { ancho, alto, ppp, giro, tiras: vec![(alto, imagen)], perfil })
}

/// Quita la transparencia y deja 8 bits por color.
fn sobre_blanco(imagen: DynamicImage) -> DynamicImage {
    if !imagen.color().has_alpha() {
        return imagen;
    }
    let mut rgba = imagen.into_rgba8();
    for p in rgba.pixels_mut() {
        let a = u32::from(p[3]);
        for c in 0..3 {
            p[c] = ((u32::from(p[c]) * a + 255 * (255 - a) + 127) / 255) as u8;
        }
    }
    // Una captura con transparencia suele ser opaca y gris: se detecta al codificar.
    DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(rgba).into_rgb8())
}

/// Comprime una imagen sin pérdida, con los bits justos: 1 si es en blanco y negro.
pub fn codificar(imagen: DynamicImage) -> Stream {
    let (ancho, alto) = (imagen.width(), imagen.height());
    let gris = match imagen {
        DynamicImage::ImageLuma8(g) => g,
        i if !i.color().has_color() => i.into_luma8(),
        i => {
            let rgb = i.into_rgb8();
            if rgb.pixels().any(|p| p[0] != p[1] || p[1] != p[2]) {
                return comprimido(diccionario(ancho, alto, "DeviceRGB", 8), rgb.into_raw());
            }
            image::GrayImage::from_raw(ancho, alto, rgb.pixels().map(|p| p[0]).collect()).expect("mismo tamaño")
        }
    };
    if gris.as_raw().iter().any(|&v| v != 0 && v != 255) {
        return comprimido(diccionario(ancho, alto, "DeviceGray", 8), gris.into_raw());
    }
    let bits: Vec<u8> = gris
        .as_raw()
        .chunks(ancho.max(1) as usize)
        .flat_map(|fila| fila.chunks(8).map(|ocho| ocho.iter().enumerate().fold(0, |b, (i, v)| b | (v & 0x80) >> i)))
        .collect();
    comprimido(diccionario(ancho, alto, "DeviceGray", 1), bits)
}

/// Segmentos de un JPEG hasta que empieza la imagen: su marca y su contenido.
fn segmentos(datos: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    let mut resto = datos.get(2..).unwrap_or_default();
    std::iter::from_fn(move || {
        // Entre segmentos puede haber relleno.
        while let [0xff, 0xff, ..] = resto {
            resto = &resto[1..];
        }
        let [0xff, marca, a, b, ..] = *resto else { return None };
        if marca == 0xda {
            return None;
        }
        let largo = usize::from(u16::from_be_bytes([a, b]));
        let contenido = resto.get(4..2 + largo)?;
        resto = &resto[2 + largo..];
        Some((marca, contenido))
    })
}

fn componentes_jpeg(datos: &[u8]) -> Option<u8> {
    let (_, s) = segmentos(datos).find(|(m, _)| matches!(m, 0xc0..=0xcf) && !matches!(m, 0xc4 | 0xc8 | 0xcc))?;
    // Con 12 bits por color no se puede poner tal cual.
    (s.first() == Some(&8)).then(|| s.get(5).copied()).flatten()
}

fn ppp_jpeg(datos: &[u8]) -> Option<(f32, f32)> {
    let (_, s) = segmentos(datos).find(|(m, s)| *m == 0xe0 && s.starts_with(b"JFIF\0"))?;
    let medida = |i: usize| Some(f32::from(u16::from_be_bytes([*s.get(i)?, *s.get(i + 1)?])));
    let unidad = match s.get(7)? {
        1 => 1.0,
        2 => 2.54,
        _ => return None,
    };
    Some((medida(8)? * unidad, medida(10)? * unidad))
}

fn ppp_png(datos: &[u8]) -> Option<(f32, f32)> {
    let mut resto = datos.get(8..)?;
    loop {
        let largo = u32::from_be_bytes(resto.get(..4)?.try_into().ok()?) as usize;
        match resto.get(4..8)? {
            b"pHYs" => {
                let c = resto.get(8..17)?;
                let por_metro = |i: usize| u32::from_be_bytes([c[i], c[i + 1], c[i + 2], c[i + 3]]) as f32 * 0.0254;
                return (c[8] == 1).then(|| (por_metro(0), por_metro(4)));
            }
            b"IDAT" => return None,
            _ => resto = resto.get(largo.checked_add(12)?..)?,
        }
    }
}

fn ppp_bmp(datos: &[u8]) -> Option<(f32, f32)> {
    // La cabecera antigua, de 12 bytes, no lleva resolución.
    if datos.get(14)? < &40 {
        return None;
    }
    let por_metro = |i: usize| Some(u32::from_le_bytes(datos.get(i..i + 4)?.try_into().ok()?) as f32 * 0.0254);
    Some((por_metro(38)?, por_metro(42)?))
}
