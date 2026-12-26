use super::*;
use ce_modelo::{Bloque, Control, Documento, Enderezado, Linea, OrigenTexto, Pagina, Palabra, Rect, TipoBloque, TipoControl, VERSION_FORMATO};

/// Página escrita con renglones en (x, y); cada letra mide 5 × 10 puntos.
fn pagina(numero: u32, textos: &[(f32, f32, &str)]) -> Pagina {
    let bloque = |(i, &(x, y, texto)): (usize, &(f32, f32, &str))| {
        let mut izquierda = x;
        let palabras: Vec<Palabra> = texto
            .split(' ')
            .map(|t| {
                let ancho = 5.0 * t.chars().count() as f32;
                let caja = Rect { x: izquierda, y, ancho, alto: 10.0 };
                izquierda += ancho + 3.0;
                Palabra { texto: t.into(), caja, confianza: 1.0, estilo: None, texto_ocr: None, lecturas: vec![] }
            })
            .collect();
        let caja = Rect::envolver(palabras.iter().map(|p| &p.caja)).unwrap();
        Bloque {
            id: format!("p{numero}-b{i}"),
            tipo: TipoBloque::Parrafo,
            tipo_detectado: None,
            caja,
            confianza: 1.0,
            nivel: None,
            alineacion: Default::default(),
            lineas: vec![Linea { caja, palabras }],
            tabla: None,
            archivo_imagen: None,
        }
    };
    Pagina {
        numero,
        ancho: 595.0,
        alto: 842.0,
        origen: OrigenTexto::Ocr,
        enderezado: Enderezado::default(),
        columnas: 1,
        bloques: textos.iter().enumerate().map(bloque).collect(),
        controles: vec![],
        error: None,
    }
}

fn documento(archivo: &str, paginas: Vec<Pagina>) -> Documento {
    Documento { version_formato: VERSION_FORMATO, archivo: archivo.into(), idioma: "es".into(), paginas }
}

fn factura(numero: u32, cliente: &str, fecha: &str, total: &str, y_total: f32) -> Pagina {
    pagina(numero, &[
        (50.0, 50.0, "Suministros Peñalara Sociedad Limitada"),
        (50.0, 70.0, "Calle Alcalá Madrid"),
        (300.0, 70.0, "Factura"),
        (50.0, 120.0, &format!("Cliente: {cliente}")),
        (300.0, 120.0, &format!("Fecha: {fecha}")),
        (50.0, 200.0, "Descripción"),
        (300.0, 200.0, "Cantidad"),
        (400.0, 200.0, "Importe"),
        (300.0, y_total, "Total factura"),
        (400.0, y_total, total),
        (50.0, 700.0, "Inscrita en el Registro Mercantil con garantía de devolución"),
    ])
}

fn muestra() -> (Documento, Plantilla) {
    let doc = documento("muestra.pdf", vec![factura(1, "Ana Pérez", "14/03/2026", "1.054,76 €", 300.0)]);
    let zonas = [Rect { x: 92.0, y: 118.0, ancho: 50.0, alto: 14.0 }, Rect { x: 333.0, y: 118.0, ancho: 60.0, alto: 14.0 },
        Rect { x: 398.0, y: 298.0, ancho: 60.0, alto: 14.0 }];
    let campos = zonas.into_iter().map(|z| sugerir(&doc, 1, z)).collect();
    let plantilla = Plantilla::crear("Facturas", &doc, campos);
    (doc, plantilla)
}

/// Gira, escala y desplaza todas las palabras, como hace un escáner.
fn mover(p: &mut Pagina, escala: f32, grados: f32, dx: f32, dy: f32) {
    let (s, c) = grados.to_radians().sin_cos();
    let caja = |r: &Rect| {
        let (x, y) = r.centro();
        let (x, y) = (escala * (x * c - y * s) + dx, escala * (x * s + y * c) + dy);
        let (ancho, alto) = (r.ancho * escala, r.alto * escala);
        Rect { x: x - ancho / 2.0, y: y - alto / 2.0, ancho, alto }
    };
    for b in &mut p.bloques {
        b.caja = caja(&b.caja);
        for l in &mut b.lineas {
            l.caja = caja(&l.caja);
            l.palabras.iter_mut().for_each(|p| p.caja = caja(&p.caja));
        }
    }
}

fn valores(r: &Registro) -> Vec<&str> {
    r.campos.iter().map(|c| c.valor.as_str()).collect()
}

#[test]
fn sugiere_nombre_y_tipo() {
    let (_, p) = muestra();
    let vistos: Vec<_> = p.campos.iter().map(|c| (c.nombre.as_str(), c.tipo)).collect();
    assert_eq!(vistos, [("Cliente", TipoCampo::Texto), ("Fecha", TipoCampo::Fecha), ("Total factura", TipoCampo::Importe)]);
}

#[test]
fn recoloca_las_zonas_en_otro_escaneado() {
    let (_, p) = muestra();
    for (escala, grados, dx, dy) in [(1.0, 0.0, 0.0, 0.0), (1.0, 0.0, 25.0, -30.0), (0.9, 1.0, 40.0, 10.0), (1.4, -1.5, 0.0, 20.0)] {
        let mut pagina = factura(1, "Luis Gil", "02/01/2025", "99,90 €", 300.0);
        mover(&mut pagina, escala, grados, dx, dy);
        let r = p.extraer(&documento("otra.pdf", vec![pagina]));
        assert_eq!(valores(&r), ["Luis Gil", "2025-01-02", "99.90"], "{escala} {grados} {dx} {dy}");
        assert!(!r.hay_que_revisar() && r.ajuste > 0.8, "{r:?}");
    }
}

#[test]
fn sigue_a_la_etiqueta_y_coge_datos_mas_largos() {
    let (_, p) = muestra();
    let otra = documento("otra.pdf", vec![factura(1, "María del Carmen Ordóñez", "02/01/2025", "12.054,76 €", 480.0)]);
    assert_eq!(valores(&p.extraer(&otra)), ["María del Carmen Ordóñez", "2025-01-02", "12054.76"]);
    // Al abrir la plantilla sobre otro documento, los recuadros aparecen ya movidos.
    assert!((p.campos_en(&otra)[2].zona.y - 478.0).abs() < 2.0);
}

#[test]
fn recupera_el_dia_que_queda_fuera_del_recuadro() {
    let doc = |fecha: &str| documento("f.pdf", vec![factura(1, "Ana Pérez", fecha, "1.054,76 €", 300.0)]);
    let muestra = doc("14 de marzo de 2026");
    let zona = Rect { x: 336.0, y: 118.0, ancho: 100.0, alto: 14.0 };
    let campo = Campo::nuevo("fecha", TipoCampo::Fecha, 1, zona);
    let plantilla = Plantilla::crear("Facturas", &muestra, vec![campo]);
    assert_eq!(valores(&plantilla.extraer(&muestra)), ["2026-03-14"]);
    assert_eq!(valores(&plantilla.extraer(&doc("6 de abril de 2026"))), ["2026-04-06"]);
}

#[test]
fn separa_la_etiqueta_metida_en_el_recuadro() {
    let (doc, _) = muestra();
    let campo = sugerir(&doc, 1, Rect { x: 48.0, y: 118.0, ancho: 100.0, alto: 14.0 });
    assert_eq!((campo.nombre.as_str(), leer(&doc, &campo).valor.as_str()), ("Cliente", "Ana Pérez"));
}

#[test]
fn reconoce_el_impreso_y_separa_varios() {
    let (_, p) = muestra();
    let otro = documento("carta.pdf", vec![pagina(1, &[(50.0, 50.0, "Estimado señor"), (50.0, 90.0, "Le escribo para confirmar nuestra reunión del martes")])]);
    assert!(elegir(std::slice::from_ref(&p), &otro).is_none());
    let avisos = p.extraer(&otro);
    assert!(avisos.campos.iter().all(|c| c.estado != Estado::Correcto) && avisos.hay_que_revisar());

    let lote = documento("lote.pdf", vec![
        factura(1, "Ana", "01/01/2025", "1,00 €", 300.0),
        pagina(2, &[(50.0, 50.0, "Suministros Peñalara Sociedad Limitada"), (50.0, 70.0, "Calle Alcalá Madrid"),
            (50.0, 700.0, "Inscrita en el Registro Mercantil con garantía de devolución")]),
        factura(3, "Luis", "02/01/2025", "2,00 €", 300.0),
    ]);
    let r = p.extraer_varios(&lote, &mut |_, _| None);
    assert_eq!(r.iter().map(|r| r.paginas.clone()).collect::<Vec<_>>(), [vec![1, 2], vec![3]]);
    assert_eq!(valores(&r[1]), ["Luis", "2025-01-02", "2.00"]);
}

#[test]
fn coge_todos_los_renglones_del_dato() {
    let hoja = |lineas: &[&str]| {
        let mut y = 100.0;
        let mut textos = vec![(50.0, 50.0, "Ayuntamiento de Villanueva"), (50.0, 300.0, "Firma del solicitante y sello del registro")];
        for l in lineas {
            textos.push((50.0, y, *l));
            y += 12.0;
        }
        documento("a.pdf", vec![pagina(1, &textos)])
    };
    let muestra = hoja(&["Nombre: Ana Gil", "Domicilio: Calle Mayor"]);
    let campo = sugerir(&muestra, 1, Rect { x: 91.0, y: 99.0, ancho: 38.0, alto: 12.0 });
    let p = Plantilla::crear("Alta", &muestra, vec![campo]);
    let otra = hoja(&["Nombre: Construcciones Hermanos Muñoz e", "Hijos, S.L.", "Domicilio: Calle Mayor"]);
    assert_eq!(p.extraer(&otra).campos[0].valor, "Construcciones Hermanos Muñoz e\nHijos, S.L.");
}

#[test]
fn vuelve_a_leer_solo_lo_dudoso() {
    let (_, p) = muestra();
    let doc = documento("mala.pdf", vec![factura(1, "Ana", "l4/#3/2O2", "1,00 €", 300.0)]);
    let mut zonas = Vec::new();
    let r = p.extraer_con(&doc, &mut |_, zona| {
        zonas.push(zona);
        let mut l = pagina(1, &[(333.0, 120.0, "14/03/2026")]).bloques.remove(0).lineas;
        l[0].palabras[0].confianza = 0.95;
        Some(l)
    });
    assert_eq!(zonas.len(), 1);
    assert_eq!((r.campos[1].valor.as_str(), r.campos[1].estado), ("2026-03-14", Estado::Correcto));
}

/// Al releer un dato más largo que el de la muestra, el recorte lo abarca entero.
#[test]
fn releer_no_corta_un_dato_largo() {
    let (_, p) = muestra();
    let mut otra = factura(1, "María del Carmen Ordóñez", "02/01/2025", "1,00 €", 300.0);
    let palabras = |p: &mut Pagina, f: &dyn Fn(&mut Palabra)| p.bloques.iter_mut().flat_map(|b| &mut b.lineas).flat_map(|l| &mut l.palabras).for_each(f);
    palabras(&mut otra, &|w| if w.texto == "María" { w.confianza = 0.6 });
    let mut buena = otra.clone();
    palabras(&mut buena, &|w| w.confianza = 0.95);
    let r = p.extraer_con(&documento("mala.pdf", vec![otra]), &mut |_, zona| {
        let lineas = buena.bloques.iter().flat_map(|b| b.lineas.clone()).filter_map(|mut l| {
            l.palabras.retain(|w| zona.contiene(w.caja.centro()));
            (!l.palabras.is_empty()).then_some(l)
        });
        Some(lineas.collect())
    });
    assert_eq!((r.campos[0].valor.as_str(), r.campos[0].estado), ("María del Carmen Ordóñez", Estado::Correcto));
}

#[test]
fn releer_una_tabla_no_le_quita_columnas() {
    let tabla = |filas: &[&[&str]], confianza, estado| Valor {
        nombre: "Tabla".into(),
        tipo: TipoCampo::Tabla,
        texto: "algo".into(),
        valor: "algo".into(),
        confianza,
        estado,
        motivo: None,
        pagina: 1,
        caja: Rect::default(),
        filas: filas.iter().map(|f| f.iter().map(|c| c.to_string()).collect()).collect(),
    };
    let vieja = tabla(&[&["Mesa", "2", "10,00"]], 0.5, Estado::Dudoso);
    assert!(!extraer::mejor(&tabla(&[&["Mesa 2 10,00"]], 0.9, Estado::Correcto), &vieja));
    assert!(extraer::mejor(&tabla(&[&["Mesa", "2", "10,00"]], 0.9, Estado::Correcto), &vieja));
}

#[test]
fn afinar_quita_los_datos_de_la_muestra() {
    let (_, mut p) = muestra();
    p.paginas[0].anclas.push(Ancla { texto: "zaragoza".into(), x: 500.0, y: 500.0 });
    assert!(p.afinar(&documento("otra.pdf", vec![factura(1, "Luis Gil", "02/01/2025", "99,90 €", 300.0)])));
    assert!(p.paginas[0].anclas.iter().all(|a| a.texto != "zaragoza"));
}

#[test]
fn guarda_la_plantilla_y_los_datos() {
    let (doc, p) = muestra();
    assert_eq!(Plantilla::desde_json(&p.a_json()).unwrap(), p);
    assert!(Plantilla::desde_json(&p.a_json().replace("\"version_plantilla\": 1", "\"version_plantilla\": 9")).is_err());

    let mut r = p.extraer(&doc);
    r.campos[0].valor = "=1+1; \"x\"".into();
    let csv = a_csv(&[r.clone()]);
    assert_eq!(csv, "\u{feff}Archivo;Páginas;Cliente;Fecha;Total factura;Revisar\r\nmuestra.pdf;1;\"'=1+1; \"\"x\"\"\";14/03/2026;1054,76;\r\n");
    #[cfg(feature = "excel")]
    assert!(a_xlsx(&[r]).unwrap().starts_with(b"PK"));
}

#[test]
fn encuentra_datos_habituales() {
    let doc = documento("f.pdf", vec![pagina(1, &[
        (50.0, 50.0, "FACTURA Nº 2026/0147"),
        (50.0, 80.0, "NIF: B12345674"),
        (50.0, 100.0, "Fecha de emisión: 14 de marzo de 2026"),
        (50.0, 120.0, "Total: 1.054,76 €"),
        (50.0, 140.0, "Referencia B12345675"),
    ])]);
    let h: Vec<_> = buscar_habituales(&doc).into_iter().map(|h| (h.nombre, h.valor)).collect();
    let esperado = [("FACTURA Nº", "2026/0147"), ("NIF", "B12345674"), ("Fecha de emisión", "2026-03-14"), ("Total", "1054.76")];
    assert_eq!(h, esperado.map(|(a, b)| (a.to_string(), b.to_string())));
}

fn control(tipo: TipoControl, x: f32, y: f32, ancho: f32, nombre: &str, valor: &str, marcado: bool) -> Control {
    let caja = Rect { x, y, ancho, alto: 10.0 };
    Control { tipo, caja, nombre: nombre.into(), valor: valor.into(), marcado, confianza: 1.0 }
}

/// Formulario impreso, relleno o en blanco.
fn solicitud(nombre: &str, marcada: bool) -> Documento {
    let mut p = pagina(1, &[
        (50.0, 50.0, "Solicitud de empadronamiento municipal"),
        (50.0, 100.0, "Nombre:"),
        (92.0, 100.0, nombre),
        (65.0, 140.0, "Cambio de residencia"),
        (265.0, 140.0, "Nacimiento"),
        (50.0, 180.0, "Pase por la oficina con la documentación original"),
    ]);
    p.bloques.retain(|b| !b.lineas[0].palabras[0].texto.is_empty());
    p.controles = vec![
        control(TipoControl::Hueco, 90.0, 98.0, 250.0, "", "", false),
        control(TipoControl::Casilla, 50.0, 140.0, 10.0, "", "", marcada),
        control(TipoControl::Casilla, 250.0, 140.0, 10.0, "", "", !marcada),
    ];
    documento("solicitud.pdf", vec![p])
}

#[test]
fn detecta_un_formulario_impreso_y_lo_repite() {
    let blanco = solicitud("", false);
    let f = detectar_formulario(&blanco);
    let vistos: Vec<_> = f.campos.iter().map(|c| (c.nombre.as_str(), c.tipo)).collect();
    use TipoCampo::*;
    assert_eq!(vistos, [("Nombre", Texto), ("Cambio de residencia", Casilla), ("Nacimiento", Casilla)]);
    assert!(f.seguro);

    // Mixta: lo detectado más un recuadro a mano.
    let mut campos = f.campos;
    campos.push(Campo::nuevo("Título", Texto, 1, Rect { x: 48.0, y: 48.0, ancho: 200.0, alto: 14.0 }));
    let plantilla = Plantilla::crear("Solicitud", &blanco, campos);
    let relleno = solicitud("Begoña Peña", true);
    assert_eq!(valores(&plantilla.extraer(&relleno)), ["Begoña Peña", "Sí", "No", "Solicitud de empadronamiento municipal"]);
    // Sin plantilla sale lo mismo, salvo el recuadro.
    let r = extraer_automatico(&[], &relleno, false, &mut |_, _| None);
    assert_eq!(valores(&r[0]), ["Begoña Peña", "Sí", "No"]);
}

#[test]
fn campos_rellenables_del_pdf() {
    let doc = |valor: &str, si: bool| {
        let mut p = pagina(1, &[(50.0, 100.0, "Correo electrónico:"), (65.0, 140.0, "Acepto"), (50.0, 180.0, "Pago:"), (105.0, 180.0, "Tarjeta"), (175.0, 180.0, "Efectivo")]);
        p.controles = vec![
            control(TipoControl::Texto, 160.0, 100.0, 200.0, "f1.correo[0]", valor, false),
            control(TipoControl::Casilla, 50.0, 140.0, 10.0, "acepto", "", si),
            control(TipoControl::Opcion, 90.0, 180.0, 10.0, "pago", "Tarjeta", false),
            control(TipoControl::Opcion, 160.0, 180.0, 10.0, "pago", "Efectivo", si),
        ];
        documento("alta.pdf", vec![p])
    };
    let f = detectar_formulario(&doc("", false));
    let vistos: Vec<_> = f.campos.iter().map(|c| (c.nombre.as_str(), c.tipo, c.control.as_deref())).collect();
    use TipoCampo::*;
    assert_eq!(vistos, [
        ("Correo electrónico", Correo, Some("f1.correo[0]")),
        ("Acepto", Casilla, Some("acepto")),
        ("Pago", Texto, Some("pago")),
    ]);
    let plantilla = Plantilla::crear("Alta", &doc("", false), f.campos);
    assert_eq!(valores(&plantilla.extraer(&doc("ana@ejemplo.es", true))), ["ana@ejemplo.es", "Sí", "Efectivo"]);
}

#[test]
fn hoja_de_respuestas_y_casillas_redondas() {
    let mut p = pagina(1, &[(50.0, 100.0, "01"), (50.0, 130.0, "02"), (50.0, 200.0, "Pago:"), (125.0, 200.0, "Tarjeta"), (215.0, 200.0, "Efectivo")]);
    for (fila, buena) in [(0, "C"), (1, "A")] {
        for (i, letra) in ["A", "B", "C"].into_iter().enumerate() {
            p.controles.push(control(TipoControl::Opcion, 100.0 + 30.0 * i as f32, 100.0 + 30.0 * fila as f32, 10.0, "", letra, letra == buena));
        }
    }
    p.controles.push(control(TipoControl::Opcion, 110.0, 200.0, 10.0, "", "", false));
    p.controles.push(control(TipoControl::Opcion, 200.0, 200.0, 10.0, "", "", true));
    let doc = documento("examen.pdf", vec![p]);
    let r = extraer_automatico(&[], &doc, false, &mut |_, _| None).remove(0);
    let vistos: Vec<_> = r.campos.iter().map(|c| (c.nombre.as_str(), c.valor.as_str())).collect();
    assert_eq!(vistos, [("01", "C"), ("02", "A"), ("Tarjeta", "No"), ("Efectivo", "Sí")]);
    // Un recuadro sobre todas las opciones da la elegida.
    let campo = Campo::nuevo("Pago", TipoCampo::Texto, 1, Rect { x: 100.0, y: 195.0, ancho: 200.0, alto: 20.0 });
    assert_eq!(leer(&doc, &campo).valor, "Efectivo");
}

#[test]
fn firmas_puestas_y_sin_poner() {
    let hoja = |firmada: bool, confianza: f32| {
        let mut p = pagina(1, &[
            (50.0, 50.0, "Autorización de recogida"),
            (50.0, 100.0, "Nombre:"),
            (92.0, 100.0, "Ana"),
            (50.0, 300.0, "Firma del solicitante:"),
            (350.0, 300.0, "Firma del testigo:"),
        ]);
        p.controles = vec![
            control(TipoControl::Hueco, 90.0, 98.0, 250.0, "", "", false),
            control(TipoControl::Casilla, 50.0, 140.0, 10.0, "", "", true),
        ];
        if firmada {
            let caja = Rect { x: 60.0, y: 320.0, ancho: 110.0, alto: 45.0 };
            p.controles.push(Control { caja, confianza, ..control(TipoControl::Firma, 0.0, 0.0, 0.0, "", "", true) });
        }
        documento("autorizacion.pdf", vec![p])
    };
    let firmada = hoja(true, 0.95);
    let campos: Vec<Campo> = detectar_formulario(&firmada).campos.into_iter().filter(|c| c.tipo == TipoCampo::Firma).collect();
    let nombres: Vec<_> = campos.iter().map(|c| c.nombre.as_str()).collect();
    assert_eq!(nombres, ["Firma del testigo", "Firma del solicitante"]);

    let plantilla = Plantilla::crear("Autorización", &firmada, campos);
    assert_eq!(valores(&plantilla.extraer(&firmada)), ["No", "Sí"]);
    assert_eq!(valores(&plantilla.extraer(&hoja(false, 1.0))), ["No", "No"]);
    // Si es dudosa o si hace falta y no está, se avisa.
    assert_eq!(plantilla.extraer(&hoja(true, 0.55)).campos[1].estado, Estado::Dudoso);
    let zona = Rect { x: 40.0, y: 310.0, ancho: 150.0, alto: 60.0 };
    let propuesto = sugerir(&firmada, 1, zona);
    assert_eq!(propuesto.tipo, TipoCampo::Firma);
    let falta = leer(&hoja(false, 1.0), &Campo { obligatorio: true, ..propuesto });
    assert_eq!((falta.valor.as_str(), falta.motivo.as_deref()), ("No", Some("falta la firma")));
}

#[test]
fn una_factura_no_es_un_formulario() {
    let (doc, plantilla) = muestra();
    assert!(!detectar_formulario(&doc).seguro);
    assert!(extraer_automatico(&[], &doc, false, &mut |_, _| None).is_empty());
    assert_eq!(extraer_automatico(&[plantilla], &doc, false, &mut |_, _| None).len(), 1);
}
