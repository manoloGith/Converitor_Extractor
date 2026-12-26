//! Exporta los PDF de `pruebas/pdf` y comprueba lo que contienen los archivos.
//!
//! La que analiza los documentos necesita las bibliotecas y los modelos
//! (`converitor preparar`): `cargo test --release -p ce-exportar -- --ignored`.

use ce_exportar::{ErrorExportar, Imagenes, ImagenesPdf, SinImagenes, excel, pdf, word};
use ce_modelo::{
    Alineacion, Bloque, Celda, Documento, Enderezado, Linea, OrigenTexto, Pagina, Palabra, Rect, Tabla, TipoBloque,
};
use std::io::Read;
use std::path::{Path, PathBuf};

fn raiz() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn carpeta(nombre: &str) -> PathBuf {
    let c = Path::new(env!("CARGO_TARGET_TMPDIR")).join(nombre);
    std::fs::create_dir_all(&c).unwrap();
    c
}

/// Un archivo de dentro de un `.docx` o un `.xlsx`.
fn parte(archivo: &Path, nombre: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(archivo).unwrap()).unwrap();
    let mut texto = String::new();
    zip.by_name(nombre).unwrap().read_to_string(&mut texto).unwrap();
    texto
}

/// Texto de un documento de Word, sin las etiquetas.
fn texto_word(xml: &str) -> String {
    let trozos = xml.split("<w:t ").skip(1);
    trozos.filter_map(|t| t.split_once('>')?.1.split_once("</w:t>").map(|(t, _)| t)).collect()
}

fn texto_pdf(archivo: &Path) -> String {
    let pdf = lopdf::Document::load(archivo).unwrap();
    let paginas: Vec<u32> = pdf.get_pages().into_keys().collect();
    pdf.extract_text(&paginas).unwrap()
}

fn linea(texto: &str, x: f32, y: f32) -> Linea {
    let mut inicio = x;
    let palabras: Vec<Palabra> = texto
        .split(' ')
        .map(|t| {
            let ancho = 6.0 * t.chars().count() as f32;
            let caja = Rect { x: inicio, y, ancho, alto: 12.0 };
            inicio += ancho + 3.0;
            Palabra { texto: t.into(), caja, confianza: 0.9, estilo: None, texto_ocr: None, lecturas: vec![] }
        })
        .collect();
    Linea { caja: Rect::envolver(palabras.iter().map(|p| &p.caja)).unwrap(), palabras }
}

fn bloque(tipo: TipoBloque, lineas: Vec<Linea>) -> Bloque {
    Bloque {
        id: "p1-b1".into(),
        tipo,
        tipo_detectado: None,
        caja: Rect::envolver(lineas.iter().map(|l| &l.caja)).unwrap_or_default(),
        confianza: 1.0,
        nivel: None,
        alineacion: Alineacion::Izquierda,
        lineas,
        tabla: None,
        archivo_imagen: None,
    }
}

fn documento() -> Documento {
    let celda = |fila, columna, texto: &str| {
        let caja = Rect { x: 60.0 + 100.0 * columna as f32, y: 200.0 + 20.0 * fila as f32, ancho: 100.0, alto: 20.0 };
        Celda {
            fila,
            columna,
            filas_unidas: 1,
            columnas_unidas: 1,
            caja,
            alineacion: Alineacion::Izquierda,
            lineas: vec![linea(texto, caja.x + 4.0, caja.y + 4.0)],
        }
    };
    let mut tabla = bloque(TipoBloque::Tabla, vec![]);
    tabla.caja = Rect { x: 60.0, y: 200.0, ancho: 200.0, alto: 60.0 };
    tabla.tabla = Some(Tabla {
        filas: 3,
        columnas: 2,
        con_bordes: true,
        anchos: vec![100.0; 2],
        altos: vec![20.0; 3],
        celdas: vec![
            celda(0, 0, "Fecha"),
            celda(0, 1, "Importe"),
            celda(1, 0, "14/03/2026"),
            celda(1, 1, "1.054,76 €"),
            celda(2, 0, "15/03/2026"),
            celda(2, 1, "20,00 €"),
        ],
    });
    let pagina = Pagina {
        numero: 1,
        ancho: 595.0,
        alto: 842.0,
        origen: OrigenTexto::Ocr,
        enderezado: Enderezado::default(),
        columnas: 1,
        bloques: vec![
            bloque(TipoBloque::Titulo, vec![linea("Año & señal", 60.0, 60.0)]),
            bloque(TipoBloque::Parrafo, vec![linea("El niño <come> una co-", 60.0, 100.0), linea("liflor muy grande", 60.0, 114.0)]),
            tabla,
        ],
        controles: vec![], error: None,
    };
    Documento {
        version_formato: ce_modelo::VERSION_FORMATO,
        archivo: "prueba.pdf".into(),
        idioma: "es".into(),
        paginas: vec![pagina],
    }
}

#[test]
fn word_con_y_sin_maqueta() {
    let c = carpeta("word");
    for (modo, nombre) in [(word::ModoWord::Parecido, "parecido.docx"), (word::ModoWord::Continuo, "continuo.docx")] {
        let opciones = word::OpcionesWord { modo, resaltar_dudosas: false };
        word::exportar(&documento(), &c.join(nombre), &opciones, &SinImagenes).unwrap();
        let xml = parte(&c.join(nombre), "word/document.xml");
        let texto = texto_word(&xml);
        assert!(texto.contains("Año &amp; señal") && texto.contains("El niño &lt;come&gt; una coliflor muy grande"), "{texto}");
        assert!(xml.contains("<w:pStyle w:val=\"Titulo1\"/>"));
        assert_eq!((xml.matches("<w:tr>").count(), xml.matches("<w:tc>").count()), (3, 6));
    }
}

#[test]
fn los_parrafos_van_seguidos() {
    let destino = carpeta("seguidos").join("a.docx");
    word::exportar(&documento(), &destino, &Default::default(), &SinImagenes).unwrap();
    let xml = parte(&destino, "word/document.xml");
    assert!(!xml.contains("<w:txbxContent>") && !xml.contains("<w:br/>") && !xml.contains("<w:drawing>"));
}

#[test]
fn una_pagina_enorme_se_reduce_para_word() {
    let mut doc = documento();
    doc.paginas[0].escalar(4.0);
    let destino = carpeta("enorme").join("plano.docx");
    let avisos = word::exportar(&doc, &destino, &Default::default(), &SinImagenes).unwrap();
    assert_eq!(avisos.len(), 1);
    assert!(parte(&destino, "word/document.xml").contains("w:h=\"31680\""));
}

#[test]
fn excel_con_numeros_y_fechas() {
    let destino = carpeta("excel").join("tabla.xlsx");
    assert_eq!(excel::exportar(&documento(), &destino, &Default::default()).unwrap(), 1);
    let hoja = parte(&destino, "xl/worksheets/sheet1.xml");
    // 14 de marzo de 2026 es el día 46095 de Excel.
    assert!(hoja.contains("<v>1054.76</v>") && hoja.contains("<v>46095</v>"), "{hoja}");

    let mut doc = documento();
    doc.paginas[0].bloques.pop();
    assert!(matches!(excel::exportar(&doc, &destino, &Default::default()), Err(ErrorExportar::SinTablas)));
}

#[test]
fn pdf_con_el_texto_encima_del_original() {
    let original = raiz().join("pruebas/pdf/factura_escaneado.pdf");
    let destino = carpeta("pdf").join("con-texto.pdf");
    pdf::exportar(&documento(), &original, &destino, &Default::default(), &SinImagenes).unwrap();
    let texto = texto_pdf(&destino);
    assert!(texto.contains("señal") && texto.contains("1.054,76"), "{texto}");
}

#[test]
fn pdf_con_texto_desde_una_imagen_y_un_postscript() {
    for (archivo, paginas) in [("factura_foto.jpg", 1), ("contrato_varias_paginas.tif", 2), ("contrato.ps", 2)] {
        let original = raiz().join("pruebas/entradas").join(archivo);
        let destino = carpeta("entradas").join(format!("{archivo}.pdf"));
        pdf::exportar(&documento(), &original, &destino, &Default::default(), &SinImagenes).unwrap();
        assert_eq!(lopdf::Document::load(&destino).unwrap().get_pages().len(), paginas);
        assert!(texto_pdf(&destino).contains("señal"), "{archivo}");
    }
}

/// Cada documento, del PDF a todos los formatos.
#[test]
#[ignore = "necesita los modelos"]
fn de_principio_a_fin() {
    let runtime = std::env::var_os("CE_RUNTIME").map_or_else(|| raiz().join("runtime"), PathBuf::from);
    let nucleo = ce_nucleo::Nucleo::nuevo(ce_nucleo::Config::en(&runtime)).expect("falta «converitor preparar»");
    let lector = ce_pdf::LectorPdf::nuevo(&runtime).unwrap();
    let c = carpeta("completo");
    for (nombre, frases, tablas) in [
        ("articulo_malo", ["José Ángel Güemes", "drenaje agrícola"], 1),
        ("contrato_escaneado", ["Begoña Íñiguez Peña", "calle Cigüeña"], 0),
        ("factura", ["Señalización de emergencia", "NIF: B12345674"], 1),
        ("formulario_malo", ["Lengua española", "12345678Z"], 2),
    ] {
        let original = raiz().join(format!("pruebas/pdf/{nombre}.pdf"));
        let doc = nucleo.analizar(&original, &Default::default()).unwrap();
        let imagenes = ImagenesPdf::abrir(&lector, &original, None).unwrap();
        assert!(imagenes.pagina(&doc.paginas[0]).unwrap().is_some());

        let destino = c.join(format!("{nombre}.docx"));
        word::exportar(&doc, &destino, &Default::default(), &imagenes).unwrap();
        let texto = texto_word(&parte(&destino, "word/document.xml"));
        for f in frases {
            assert!(texto.contains(f), "{nombre}: falta «{f}» en el Word:\n{texto}");
        }

        for modo in [pdf::ModoPdf::Original, pdf::ModoPdf::PdfA] {
            let destino = c.join(format!("{nombre}-{modo:?}.pdf"));
            let opciones = pdf::OpcionesPdf { modo, contrasena: None };
            pdf::exportar(&doc, &original, &destino, &opciones, &imagenes).unwrap();
            let copia = lector.abrir(&destino, None).unwrap();
            assert_eq!(copia.numero_paginas() as usize, doc.paginas.len());
        }

        match excel::exportar(&doc, &c.join(format!("{nombre}.xlsx")), &Default::default()) {
            Ok(n) => assert_eq!(n, tablas, "{nombre}"),
            Err(ErrorExportar::SinTablas) => assert_eq!(tablas, 0, "{nombre}"),
            Err(e) => panic!("{nombre}: {e}"),
        }
    }
}
