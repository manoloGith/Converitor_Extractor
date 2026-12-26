use super::*;
use ce_modelo::{Alineacion, Enderezado, Linea, Rect, VERSION_FORMATO};

fn bloque(id: &str, tipo: TipoBloque, texto: &str, y: f32, alto: f32) -> Bloque {
    let caja = Rect { x: 50.0, y, ancho: 6.0 * texto.len() as f32, alto };
    let palabras = texto
        .split(' ')
        .map(|t| Palabra { texto: t.into(), caja, confianza: 0.9, estilo: None, texto_ocr: None })
        .collect();
    Bloque {
        id: id.into(), tipo, tipo_detectado: None, caja, confianza: 0.9, nivel: None,
        alineacion: Alineacion::Izquierda, lineas: vec![Linea { caja, palabras }],
        tabla: None, archivo_imagen: None,
    }
}

fn documento(bloques: Vec<Bloque>) -> Documento {
    let pagina = Pagina {
        numero: 1, ancho: 595.0, alto: 842.0, origen: OrigenTexto::Ocr,
        enderezado: Enderezado::default(), columnas: 1, bloques, controles: vec![], error: None,
    };
    Documento { version_formato: VERSION_FORMATO, archivo: "a.pdf".into(), idioma: "es".into(), paginas: vec![pagina] }
}

fn parrafo(texto: &str) -> Documento {
    documento(vec![bloque("p1-b1", TipoBloque::Parrafo, texto, 300.0, 12.0)])
}

#[test]
fn recuerda_una_palabra_y_conserva_los_signos() {
    let mut p = Perfil::default();
    let r = p.aprender(&parrafo("La Ecologia, hoy"), &parrafo("La Ecología, hoy"));
    assert_eq!(r, Aprendido { palabras: 1, ..Default::default() });
    let mut doc = parrafo("una (Ecologia) nueva");
    p.aplicar(&mut doc);
    assert_eq!(doc.texto(), "una (Ecología) nueva");
    let cambiada = doc.paginas[0].bloques[0].palabras().nth(1).unwrap();
    assert_eq!(cambiada.texto_ocr.as_deref(), Some("(Ecologia)"));
}

#[test]
fn la_base_corrige_palabras_que_nadie_ha_corregido() {
    let p = Perfil::con_base();
    assert_eq!(p.corregir("gobiemo", 0.9).as_deref(), Some("gobierno"));
    assert_eq!(p.corregir("Gobiemo.", 0.9).as_deref(), Some("Gobierno."));
    assert_eq!(p.corregir("caracterIsticas", 0.9).as_deref(), Some("características"));
    for bien in ["extremo", "Administracion", "Yáñez", "casa", "RESOLUCION"] {
        assert_eq!(p.corregir(bien, 0.95), None, "{bien}");
    }
}

#[test]
fn no_quita_una_tilde_leida_si_la_palabra_existe() {
    let p = Perfil::con_base();
    for bien in ["Secretaría", "íntegra", "Rodríguez,"] {
        assert_eq!(p.corregir(bien, 0.5), None, "{bien}");
    }
    assert_eq!(p.corregir("Éscuela", 0.5).as_deref(), Some("Escuela"));
}

#[test]
fn desconfia_de_las_palabras_que_no_conoce() {
    let mut doc = parrafo("la gorbatusa de kwxz 1.234,50 € y recor- tada");
    Perfil::con_base().aplicar(&mut doc);
    let dudosas: Vec<&str> = doc.paginas[0].bloques[0].palabras().filter(|p| p.es_dudosa()).map(|p| p.texto.as_str()).collect();
    assert_eq!(dudosas, ["gorbatusa", "kwxz"]);
}

#[test]
fn el_usuario_le_ensena_una_confusion_nueva() {
    let mut p = Perfil::con_base();
    let corrige = |p: &Perfil| p.corregir("wesa", 0.95);
    assert_eq!(corrige(&p), None);
    for (leida, correcta) in [("wano", "mano"), ("wadre", "madre"), ("wayor", "mayor"), ("wundo", "mundo")] {
        p.aprender_palabra(leida, correcta, 0.95);
    }
    assert_eq!(corrige(&p).as_deref(), Some("mesa"));
}

#[test]
fn nunca_cambia_cifras_ni_palabras_que_existen() {
    let mut p = Perfil::default();
    assert!(!p.aprender_palabra("8028", "28028", 0.9));
    assert_eq!(p.corregir("8028", 0.5), None);
    p.observar(["casa"]);
    p.aprender_palabra("casa", "caza", 0.9);
    assert_eq!(p.corregir("casa", 0.5), None);
}

#[test]
fn deshacer_una_correccion_la_desactiva() {
    let mut p = Perfil::default();
    p.aprender_palabra("Yanez", "Yáñez", 0.9);
    let mut leido = parrafo("señor Yanez aquí");
    p.aplicar(&mut leido);
    assert_eq!(leido.texto(), "señor Yáñez aquí");
    p.aprender(&leido, &parrafo("señor Yanez aquí"));
    assert_eq!(p.corregir("Yanez", 0.5), None);
}

#[test]
fn aprende_el_tipo_de_bloques_parecidos() {
    let pagina = |t1, texto: &str| {
        documento(vec![
            bloque("p1-b1", t1, texto, 100.0, 12.0),
            bloque("p1-b2", TipoBloque::Parrafo, "Un párrafo normal con su punto final y más texto que ocupa la línea.", 400.0, 12.0),
        ])
    };
    let mut p = Perfil::default();
    let r = p.aprender(&pagina(TipoBloque::Parrafo, "CLÁUSULA PRIMERA"), &pagina(TipoBloque::Titulo, "CLÁUSULA PRIMERA"));
    assert_eq!(r.tipos, 1);
    let mut otra = pagina(TipoBloque::Parrafo, "CLÁUSULA SEGUNDA");
    assert!(p.aplicar(&mut otra));
    let b = &otra.paginas[0].bloques;
    assert_eq!((b[0].tipo, b[0].tipo_detectado), (TipoBloque::Titulo, Some(TipoBloque::Parrafo)));
    assert_eq!(b[1].tipo, TipoBloque::Parrafo);
}

#[test]
fn sin_cambios_no_aprende_y_el_archivo_se_recupera() {
    let mut p = Perfil::default();
    p.aprender(&parrafo("texto sin revisar"), &parrafo("texto sin revisar"));
    assert_eq!(p, Perfil::default());

    p.aprender_palabra("Ecologia", "Ecología", 0.9);
    let carpeta = std::env::temp_dir().join(format!("ce-perfil-{}", std::process::id()));
    let ruta = carpeta.join("a.perfil.json");
    assert_eq!(Perfil::cargar(&ruta).unwrap(), Perfil::con_base());
    p.guardar(&ruta).unwrap();
    assert_eq!(Perfil::cargar(&ruta).unwrap().corregir("Ecologia", 1.0).as_deref(), Some("Ecología"));
    fs::remove_dir_all(carpeta).unwrap();
}

/// Un impreso de doce renglones con palabras fijas, desplazado `dy`.
fn impreso(dy: f32) -> Vec<Bloque> {
    let palabras = ["Solicitud", "Ayuntamiento", "Expediente", "Titular", "Domicilio", "Municipio", "Provincia", "Concepto", "Cantidad", "Importe", "Observaciones", "Registro"];
    let renglon = |(i, t): (usize, &&str)| bloque(&format!("p1-b{i}"), TipoBloque::Parrafo, t, 60.0 + dy + 50.0 * i as f32, 12.0);
    palabras.iter().enumerate().map(renglon).collect()
}

#[test]
fn recuerda_las_zonas_marcadas_en_un_impreso() {
    let foto = |dy: f32| Bloque { caja: Rect { x: 200.0, y: 400.0 + dy, ancho: 300.0, alto: 100.0 }, ..bloque("p1-n1", TipoBloque::Imagen, "", 0.0, 1.0) };
    let antes = documento(impreso(0.0));
    let mut marcado = antes.clone();
    marcado.paginas[0].bloques.push(foto(0.0));
    let mut p = Perfil::default();
    assert_eq!(p.aprender(&antes, &marcado).zonas, 1);

    // En otro igual, movido 20 puntos.
    let otro = documento(impreso(20.0));
    let zonas = p.zonas_para(&otro.paginas[0]);
    assert_eq!((zonas.len(), zonas[0].clase), (1, ClaseZona::Bloque(TipoBloque::Imagen)));
    assert!((zonas[0].caja.y - 420.0).abs() < 1.0 && (zonas[0].caja.ancho - 300.0).abs() < 2.0);
    // En uno distinto, nada.
    assert!(p.zonas_para(&parrafo("Solicitud de otra cosa").paginas[0]).is_empty());

    // Si después se dice que era texto, manda lo último y no quedan las dos.
    let mut con_foto = otro.clone();
    con_foto.paginas[0].bloques.push(foto(20.0));
    let mut corregido = otro.clone();
    corregido.paginas[0].bloques.push(Bloque { id: "p1-n2".into(), caja: foto(20.0).caja, ..bloque("", TipoBloque::Parrafo, "Era texto normal", 440.0, 12.0) });
    corregido.paginas[0].bloques.last_mut().unwrap().palabras_mut().for_each(|w| w.caja.x = 210.0);
    assert_eq!(p.aprender(&con_foto, &corregido).zonas, 1);
    let zonas = p.zonas_para(&antes.paginas[0]);
    assert_eq!(zonas.iter().map(|z| z.clase).collect::<Vec<_>>(), [ClaseZona::Texto]);
}

#[test]
fn una_zona_nueva_ensena_el_tipo_de_lo_que_habia() {
    let antes = documento(impreso(0.0));
    let mut despues = antes.clone();
    let b = &mut despues.paginas[0].bloques[3];
    (b.id, b.tipo) = ("p1-n1".into(), TipoBloque::Titulo);
    let r = Perfil::default().aprender(&antes, &despues);
    assert_eq!((r.tipos, r.zonas), (1, 0));
}

#[test]
fn el_texto_digital_no_ensena_palabras() {
    let (mut antes, mut despues) = (parrafo("La Ecologia, hoy"), parrafo("La Ecología, hoy"));
    for d in [&mut antes, &mut despues] {
        d.paginas[0].origen = OrigenTexto::Digital;
    }
    let mut p = Perfil::default();
    assert_eq!(p.aprender(&antes, &despues), Aprendido::default());
    // Al corregir un tipo, tampoco.
    despues.paginas[0].bloques[0].tipo = TipoBloque::Titulo;
    assert_eq!(p.aprender(&antes, &despues), Aprendido { tipos: 1, ..Default::default() });
    let mut doc = parrafo("una Ecologia nueva");
    p.aplicar(&mut doc);
    assert_eq!(doc.texto(), "una Ecologia nueva");
}
