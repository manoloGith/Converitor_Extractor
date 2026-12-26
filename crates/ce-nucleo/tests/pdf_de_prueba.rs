//! Pasa por el núcleo los PDF de `pruebas/pdf`: el digital, uno bien escaneado
//! y otro malo de cada documento, que deben dar el mismo resultado.
//!
//! Necesita las bibliotecas y los modelos (`converitor preparar`), así que se
//! lanza aparte: `cargo test --release -p ce-nucleo -- --ignored`.
//! Se buscan en `CE_RUNTIME` o en la carpeta `runtime` del repositorio.

use ce_edicion::{CambioTabla, Editor, Eje};
use ce_nucleo::modelo::{Bloque, Documento, OrigenTexto, Rect, TipoBloque};
use ce_nucleo::{ClaseZona, Config, Consumo, Nucleo, Opciones};
use std::path::{Path, PathBuf};

fn raiz() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn nucleo(consumo: Consumo) -> Nucleo {
    let carpeta = std::env::var_os("CE_RUNTIME").map_or_else(|| raiz().join("runtime"), PathBuf::from);
    Nucleo::nuevo(Config { consumo, ..Config::en(carpeta) }).expect("faltan las bibliotecas; usa «converitor preparar»")
}

/// Analiza las tres versiones de un documento y las comprueba igual.
fn comprobar(nombre: &str, comprobacion: impl Fn(&Documento)) {
    let nucleo = nucleo(Consumo::Normal);
    for (version, origen) in [("", OrigenTexto::Digital), ("_escaneado", OrigenTexto::Ocr), ("_malo", OrigenTexto::Ocr)] {
        let ruta = raiz().join(format!("pruebas/pdf/{nombre}{version}.pdf"));
        println!("{}", ruta.display());
        let doc = nucleo.analizar(&ruta, &Opciones::default()).expect("se analiza");
        assert!(doc.paginas.iter().all(|p| p.error.is_none() && p.origen == origen));
        comprobacion(&doc);
    }
}

fn bloques(doc: &Documento, tipo: TipoBloque) -> Vec<&Bloque> {
    doc.paginas.iter().flat_map(|p| &p.bloques).filter(|b| b.tipo == tipo).collect()
}

fn contiene(doc: &Documento, frases: &[&str]) {
    let texto = doc.texto();
    for f in frases {
        assert!(texto.contains(f), "falta «{f}» en:\n{texto}");
    }
}

#[test]
#[ignore = "necesita los modelos"]
fn articulo_a_dos_columnas() {
    comprobar("articulo", |doc| {
        assert_eq!(doc.paginas[0].columnas, 2);
        assert_eq!(bloques(doc, TipoBloque::Titulo).len(), 5);
        assert_eq!(bloques(doc, TipoBloque::Imagen).len(), 1);
        let tabla = bloques(doc, TipoBloque::Tabla)[0].tabla.as_ref().unwrap();
        assert_eq!((tabla.filas, tabla.columnas, tabla.con_bordes), (5, 4, false));
        contiene(doc, &["José Ángel Güemes", "drenaje agrícola", "Tabla 1.", "Agradecemos la colaboración"]);
        // La primera columna se lee entera antes que la segunda.
        let t = doc.texto();
        assert!(t.find("2. Área de estudio") < t.find("3. Resultados"));
    });
}

#[test]
#[ignore = "necesita los modelos"]
fn contrato_de_varias_paginas() {
    comprobar("contrato", |doc| {
        assert_eq!(doc.paginas.len(), 2);
        assert_eq!(bloques(doc, TipoBloque::Titulo).len(), 6);
        contiene(doc, &["Begoña Íñiguez Peña", "calle Cigüeña", "1.490,00 €", "firman el presente contrato por duplicado"]);
    });
}

#[test]
#[ignore = "necesita los modelos"]
fn factura_con_tabla_de_bordes() {
    comprobar("factura", |doc| {
        let tabla = bloques(doc, TipoBloque::Tabla)[0].tabla.as_ref().unwrap();
        assert!(tabla.con_bordes);
        assert_eq!((tabla.filas, tabla.columnas), (8, 5));
        contiene(doc, &["FACTURA Nº 2026/0147", "NIF: B12345674", "Señalización de emergencia", "1.054,76 €"]);
    });
}

/// Un formulario relleno con párrafos entre los recuadros: el texto no es una imagen,
/// los recuadros no son una tabla y se lee por filas.
#[test]
#[ignore = "necesita los modelos"]
fn formulario_relleno_con_parrafos() {
    comprobar("ayuda", |doc| {
        assert!(bloques(doc, TipoBloque::Imagen).is_empty());
        assert!(bloques(doc, TipoBloque::Tabla).is_empty());
        // «Íñiguez» pierde las tildes en el escaneado: la etiqueta de encima las toca.
        contiene(doc, &["Begoña", "guez", "12345678Z", "600000222", "Zaragoza", "11223344B"]);
        contiene(doc, &["divorciada o separada legalmente", "excluidas las exentas", "DECLARO", "14 de octubre de 2026", "Firma del interesado"]);
        let t = doc.texto();
        let orden = ["Begoña", "guez", "Peña", "12345678Z", "600000222", "Zaragoza", "La persona solicitante", "11223344B", "DECLARO"].map(|x| t.find(x));
        assert!(orden.is_sorted(), "{t}");
    });
}

#[test]
#[ignore = "necesita los modelos"]
fn formulario_con_celdas_unidas() {
    comprobar("formulario", |doc| {
        let tablas = bloques(doc, TipoBloque::Tabla);
        assert_eq!(tablas.len(), 2);
        let horario = tablas[1].tabla.as_ref().unwrap();
        assert!(horario.celdas.iter().any(|c| c.filas_unidas == 2));
        assert!(horario.celdas.iter().any(|c| c.columnas_unidas == 2));
        contiene(doc, &["Lucía", "12345678Z", "Lengua española", "Miércoles"]);
    });
}

#[test]
#[ignore = "necesita los modelos"]
fn imagenes_y_postscript() {
    let nucleo = nucleo(Consumo::Normal);
    for (archivo, paginas, tablas, frases) in [
        ("factura_foto.jpg", 1, 1, ["B12345674", "Señalización de emergencia"]),
        ("factura.eps", 1, 1, ["B12345674", "Señalización de emergencia"]),
        ("articulo_captura.png", 1, 1, ["José Ángel Güemes", "drenaje agrícola"]),
        ("contrato_varias_paginas.tif", 2, 0, ["calle Cigüeña", "firman el presente contrato por duplicado"]),
        ("contrato.ps", 2, 0, ["calle Cigüeña", "firman el presente contrato por duplicado"]),
    ] {
        let doc = nucleo.analizar(raiz().join("pruebas/entradas").join(archivo), &Opciones::default()).expect(archivo);
        assert_eq!((doc.archivo.as_str(), doc.paginas.len()), (archivo, paginas));
        assert_eq!(bloques(&doc, TipoBloque::Tabla).len(), tablas, "{archivo}");
        contiene(&doc, &frases);
    }
}

#[test]
#[ignore = "necesita los modelos"]
fn con_poco_consumo_no_se_pierde_texto() {
    for consumo in [Consumo::Ligero, Consumo::Minimo] {
        let doc = nucleo(consumo).analizar(raiz().join("pruebas/pdf/factura_escaneado.pdf"), &Opciones::default()).unwrap();
        assert_eq!(bloques(&doc, TipoBloque::Tabla).len(), 1, "{consumo:?}");
        contiene(&doc, &["B12345674", "Señalización de emergencia", "1.054,76 €"]);
    }
}

#[test]
#[ignore = "necesita los modelos"]
fn releer_una_zona() {
    let nucleo = nucleo(Consumo::Minimo);
    for version in ["", "_escaneado", "_malo"] {
        let ruta = raiz().join(format!("pruebas/pdf/factura{version}.pdf"));
        let opciones = Opciones::default();
        let doc = nucleo.analizar(&ruta, &opciones).unwrap();
        let pagina = &doc.paginas[0];
        let preparada = nucleo.preparar_pagina(&ruta, 1, pagina.enderezado, &opciones).unwrap();

        let tabla = bloques(&doc, TipoBloque::Tabla)[0];
        let otra = nucleo.leer_zona(&preparada, tabla.caja.ampliar(3.0), TipoBloque::Tabla).unwrap();
        let (a, b) = (tabla.tabla.as_ref().unwrap(), otra.tabla.as_ref().unwrap());
        assert_eq!((a.filas, a.columnas), (b.filas, b.columnas), "{version}");
        assert!(otra.texto().contains("Señalización de emergencia"), "{}", otra.texto());

        // Un dato suelto: el NIF.
        let nif = doc.paginas[0].bloques.iter().flat_map(Bloque::palabras).find(|p| p.texto.contains("B12345674")).unwrap();
        let leido = nucleo.leer_zona(&preparada, nif.caja.ampliar(2.0), TipoBloque::Parrafo).unwrap();
        assert!(leido.texto().contains("B12345674"), "{version}: {}", leido.texto());
    }
}

#[test]
#[ignore = "necesita los modelos"]
fn releer_una_zona_sabiendo_que_es() {
    let nucleo = nucleo(Consumo::Normal);
    let opciones = Opciones::default();
    let preparar = |archivo: &str| {
        let ruta = raiz().join("pruebas/pdf").join(archivo);
        let doc = nucleo.analizar(&ruta, &opciones).unwrap();
        let preparada = nucleo.preparar_pagina(&ruta, 1, doc.paginas[0].enderezado, &opciones).unwrap();
        (doc, preparada)
    };
    // La página entera como texto: con sus títulos y sin tablas ni imágenes.
    for archivo in ["articulo.pdf", "articulo_escaneado.pdf"] {
        let (doc, preparada) = preparar(archivo);
        let p = &doc.paginas[0];
        let leida = nucleo.leer_zona_como(&preparada, Rect { x: 0.0, y: 0.0, ancho: p.ancho, alto: p.alto }, ClaseZona::Texto).unwrap();
        let cuantos = |t| leida.bloques.iter().filter(|b| b.tipo == t).count();
        assert!(cuantos(TipoBloque::Titulo) >= 4, "{archivo}");
        assert_eq!(cuantos(TipoBloque::Tabla) + cuantos(TipoBloque::Imagen), 0, "{archivo}");
        assert!(leida.controles.is_none());
    }
    // Como formulario: con sus huecos y casillas.
    for archivo in ["solicitud.pdf", "solicitud_escaneado.pdf"] {
        let (doc, preparada) = preparar(archivo);
        let p = &doc.paginas[0];
        let leida = nucleo.leer_zona_como(&preparada, Rect { x: 0.0, y: 0.0, ancho: p.ancho, alto: p.alto }, ClaseZona::Formulario).unwrap();
        let (hallados, antes) = (leida.controles.unwrap().len(), p.controles.len());
        assert!(antes > 3 && hallados * 10 >= antes * 8, "{archivo}: {hallados} de {antes}");
    }
}

/// Se corrige una factura digital y lo mismo sale solo en las escaneadas.
#[test]
#[ignore = "necesita los modelos"]
fn repite_lo_marcado_en_documentos_iguales() {
    let nucleo = nucleo(Consumo::Normal);
    let ruta = |v: &str| raiz().join(format!("pruebas/pdf/factura{v}.pdf"));
    let opciones = Opciones::default();
    let antes = nucleo.analizar(ruta(""), &opciones).unwrap();
    let tabla = bloques(&antes, TipoBloque::Tabla)[0];
    let (id, caja) = (tabla.id.clone(), tabla.caja);
    let t = tabla.tabla.as_ref().unwrap();
    let (filas, columnas, primera) = (t.filas, t.columnas, t.anchos[0]);

    // Una línea más, por el medio de la primera columna, y dos celdas de la cabecera unidas.
    let mut editor = Editor::nuevo(antes);
    editor.cambiar_tabla(1, &id, CambioTabla::Trazar { eje: Eje::Columnas, en: caja.x + primera / 2.0, desde: 0.0, hasta: 1000.0 }).unwrap();
    editor.cambiar_tabla(1, &id, CambioTabla::Combinar { desde: (0, 0), hasta: (0, 1) }).unwrap();
    let (original, corregido) = editor.correcciones().unwrap();
    assert_eq!(nucleo.aprender(&original, &corregido).unwrap().zonas, 1);

    for version in ["_escaneado", "_malo"] {
        let ruta = ruta(version);
        let doc = nucleo.analizar(&ruta, &opciones).unwrap();
        let tablas = bloques(&doc, TipoBloque::Tabla);
        assert_eq!(tablas.len(), 1, "{version}");
        let t = tablas[0].tabla.as_ref().unwrap();
        assert_eq!((t.filas, t.columnas), (filas, columnas + 1), "{version}");
        assert_eq!(t.celda(0, 0).unwrap().columnas_unidas, 2, "{version}");
        assert!((t.anchos[0] - primera / 2.0).abs() < 3.0, "{version}: {:?}", t.anchos);
        contiene(&doc, &["Señalización de emergencia", "1.054,76 €"]);

        // Al leerla otra vez se respetan sus líneas.
        let preparada = nucleo.preparar_pagina(&ruta, 1, doc.paginas[0].enderezado, &opciones).unwrap();
        let otra = nucleo.releer_tabla(&preparada, tablas[0].caja, t).unwrap();
        assert_eq!((otra.filas, &otra.anchos), (t.filas, &t.anchos));
        assert!(otra.celdas.iter().any(|c| c.texto().contains("emergencia")), "{version}");
    }
    // Un documento distinto no cambia.
    let otro = nucleo.analizar(raiz().join("pruebas/pdf/formulario_escaneado.pdf"), &opciones).unwrap();
    assert_eq!(bloques(&otro, TipoBloque::Tabla).len(), 2);
}
