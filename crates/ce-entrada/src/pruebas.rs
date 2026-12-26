use super::*;
use image::{DynamicImage, GrayImage, ImageFormat, Luma, RgbaImage};
use lopdf::{Document, Object};
use std::io::Cursor;

const TEXTO: &str = "%!PS-Adobe-3.0\n/Helvetica findfont 12 scalefont setfont 72 700 moveto (Hola) show\n";

fn guardar(imagen: &DynamicImage, formato: ImageFormat) -> Vec<u8> {
    let mut salida = Cursor::new(Vec::new());
    imagen.write_to(&mut salida, formato).unwrap();
    salida.into_inner()
}

fn convertir(datos: &[u8]) -> Document {
    Document::load_mem(&a_pdf(datos).unwrap().expect("se reconoce")).unwrap()
}

/// Ancho y alto de cada página, en puntos enteros.
fn paginas(pdf: &Document) -> Vec<(i32, i32)> {
    let lado = |o: &Object| o.as_float().unwrap().round() as i32;
    let caja = |id| pdf.get_dictionary(id).unwrap().get(b"MediaBox").unwrap().as_array().unwrap().clone();
    pdf.get_pages().into_values().map(caja).map(|c| (lado(&c[2]), lado(&c[3]))).collect()
}

/// Diccionario de la única imagen del PDF.
fn imagen(pdf: &Document) -> lopdf::Dictionary {
    let es = |o: &&lopdf::Stream| o.dict.get(b"Subtype").and_then(|s| s.as_name()).is_ok_and(|s| s == b"Image");
    pdf.objects.values().filter_map(|o| o.as_stream().ok()).find(es).unwrap().dict.clone()
}

#[test]
fn se_reconoce_por_el_contenido() {
    assert!(admitido(Path::new("a/FOTO.Jpeg")) && admitido(Path::new("x.eps")) && admitido(Path::new("x.pdf")));
    assert!(!admitido(Path::new("x.docx")) && !admitido(Path::new("png")));
    assert!(a_pdf(b"%PDF-1.7\n").unwrap().is_none());
    assert!(a_pdf(b"hola").unwrap().is_none() && a_pdf(b"").unwrap().is_none());
    assert!(matches!(a_pdf(b"\0\0\0\x18ftypheic\0\0\0\0"), Err(ErrorEntrada::Heic)));
}

#[test]
fn formatos_de_imagen() {
    let gris = DynamicImage::ImageLuma8(GrayImage::from_fn(400, 200, |x, _| Luma([x as u8])));
    for f in [ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::Bmp, ImageFormat::Gif, ImageFormat::WebP] {
        let origen = if f == ImageFormat::Gif { gris.to_rgba8().into() } else { gris.clone() };
        assert_eq!(paginas(&convertir(&guardar(&origen, f))), [(300, 150)], "{f:?}");
    }
    // El JPEG no se vuelve a comprimir.
    assert_eq!(imagen(&convertir(&guardar(&gris, ImageFormat::Jpeg))).get(b"Filter").unwrap().as_name().unwrap(), b"DCTDecode");
}

#[test]
fn lo_transparente_es_papel_y_el_blanco_y_negro_ocupa_un_bit() {
    let transparente = DynamicImage::ImageRgba8(RgbaImage::new(16, 16));
    let pdf = convertir(&guardar(&transparente, ImageFormat::Png));
    assert_eq!(imagen(&pdf).get(b"BitsPerComponent").unwrap().as_i64().unwrap(), 1);
    let hoja = imagen::leer(&guardar(&transparente, ImageFormat::Png), ImageFormat::Png).unwrap();
    let datos = hoja.tiras[0].1.decompressed_content().unwrap_or_else(|_| hoja.tiras[0].1.content.clone());
    assert_eq!(datos, [0xff; 32]);
}

#[test]
fn imagen_cortada() {
    let png = guardar(&DynamicImage::ImageLuma8(GrayImage::from_fn(400, 200, |x, y| Luma([(x * y) as u8]))), ImageFormat::Png);
    assert!(matches!(a_pdf(&png[..png.len() / 2]), Err(ErrorEntrada::Imagen(_))));
}

#[test]
fn postscript_con_y_sin_envoltorio() {
    let entero = format!("{TEXTO}showpage\n");
    assert_eq!(paginas(&convertir(entero.as_bytes())), [(595, 842)]);
    // Sin `showpage` una impresora no sacaría la página, pero aquí interesa verla.
    assert_eq!(paginas(&convertir(TEXTO.as_bytes())).len(), 1);
    let impresora = format!("\x1b%-12345X@PJL ENTER LANGUAGE=POSTSCRIPT\r\n{entero}\x04\x1b%-12345X@PJL EOJ\r\n\x1b%-12345X");
    assert_eq!(paginas(&convertir(impresora.as_bytes())).len(), 1);
    let tumbado = entero.replacen('\n', "\n%%BoundingBox: 0 0 842 595\n", 1);
    assert_eq!(paginas(&convertir(tumbado.as_bytes())), [(842, 595)]);
    let eps = entero.replacen("3.0\n", "3.0 EPSF-3.0\n%%BoundingBox: 60 650 360 720\n", 1);
    assert_eq!(paginas(&convertir(eps.as_bytes())), [(300, 70)]);
}

#[test]
fn un_postscript_no_toca_el_equipo() {
    let archivo = std::env::temp_dir().join(format!("ce-entrada-{}.txt", std::process::id()));
    std::fs::write(&archivo, "secreto").unwrap();
    let ruta = archivo.display().to_string().replace('\\', "/");
    for orden in [format!("({ruta}) (r) file pop"), format!("({ruta}) (w) file pop"), format!("({ruta}) deletefile")] {
        let r = a_pdf(format!("%!PS\n{orden} showpage\n").as_bytes());
        assert!(matches!(r, Err(ErrorEntrada::PostScript(_))), "{orden}");
    }
    assert_eq!(std::fs::read_to_string(&archivo).unwrap(), "secreto");
    std::fs::remove_file(archivo).unwrap();
}

#[test]
fn postscript_con_errores() {
    assert!(matches!(a_pdf(b"%!PS\n72 72 moveto nada showpage"), Err(ErrorEntrada::PostScript(_))));
    assert!(matches!(a_pdf(b"%!PS\n{ 60000 string } loop"), Err(ErrorEntrada::PostScript(_))));
    assert!(matches!(a_pdf(b"%!PS\n"), Err(ErrorEntrada::SinPaginas)));
}

#[test]
fn se_vuelve_a_convertir_si_el_archivo_cambia() {
    let ruta = std::env::temp_dir().join(format!("ce-entrada-{}.png", std::process::id()));
    let foto = |ancho| guardar(&DynamicImage::ImageLuma8(GrayImage::new(ancho, 200)), ImageFormat::Png);
    std::fs::write(&ruta, foto(200)).unwrap();
    let uno = abrir(&ruta).unwrap().unwrap();
    assert_eq!(uno, abrir(&ruta).unwrap().unwrap());
    std::fs::write(&ruta, foto(4000)).unwrap();
    assert_ne!(uno, abrir(&ruta).unwrap().unwrap());
    std::fs::remove_file(&ruta).unwrap();
    assert!(matches!(abrir(&ruta), Err(ErrorEntrada::Archivo(_))));
}
