//! Añade el texto reconocido al PDF original sin tocar lo que se ve.

use super::capa::{self, Fuente, comprimido};
use super::contenido::{Estado, IDENTIDAD, Orden, Recorte, multiplicar, recorrer, transformar};
use crate::ErrorExportar;
use ce_modelo::{Documento, OrigenTexto, Pagina, Rect};
use ce_pdf::{ErrorPdf, entrada};
use lopdf::xref::XrefEntry;
use lopdf::{Dictionary, Document, LoadOptions, Object, ObjectId, Stream};
use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;

/// Tope al descomprimir el contenido de una página, por si el PDF es malicioso.
const MAXIMO: usize = 128 << 20;
/// Formularios dentro de formularios que se siguen.
const PROFUNDIDAD: usize = 8;

pub fn crear(
    doc: &Documento,
    original: &Path,
    contrasena: Option<&str>,
) -> Result<(Document, Vec<String>), ErrorExportar> {
    // De una imagen o un PostScript se parte del PDF en el que se han convertido.
    let datos = match entrada::abrir(original).map_err(ErrorPdf::from)? {
        Some(pdf) => pdf.to_vec(),
        None => std::fs::read(original).map_err(|error| ErrorExportar::Leer { ruta: original.to_path_buf(), error })?,
    };
    let mut pdf = leer(&datos, contrasena)?;
    let mut avisos = Vec::new();
    if faltan_objetos(&pdf) {
        pdf = leer(&enderezar_finales(datos), contrasena)?;
        if faltan_objetos(&pdf) {
            avisos.push("El PDF original está dañado y alguna parte puede faltar en el nuevo. Compáralos.".to_string());
        }
    }
    if pdf.is_encrypted() {
        return Err(ErrorExportar::Contrasena);
    }
    if pdf.was_encrypted() {
        avisos.push("El PDF original estaba protegido; el nuevo no lleva contraseña.".to_string());
    }

    let ids = pdf.get_pages();
    let mut fuente = Fuente::default();
    let id_fuente = pdf.new_object_id();
    let mut cambiadas = 0;
    for pagina in &doc.paginas {
        let nuevo = match pagina.origen {
            OrigenTexto::Ocr | OrigenTexto::Mixto => true,
            OrigenTexto::Digital | OrigenTexto::SinTexto => false,
        };
        let Some(&id) = ids.get(&pagina.numero).filter(|_| nuevo) else { continue };
        anadir_texto(&mut pdf, id, pagina, &mut fuente, id_fuente)?;
        cambiadas += 1;
    }
    if cambiadas == 0 {
        // Nada que añadir: no queda una referencia a un objeto sin crear.
        return Ok((pdf, avisos));
    }
    fuente.guardar(&mut pdf, id_fuente);
    if let Ok(catalogo) = pdf.catalog_mut()
        && !catalogo.has(b"Lang")
    {
        catalogo.set("Lang", Object::string_literal(doc.idioma.as_str()));
    }
    if esta_firmado(&pdf) {
        avisos.push("El PDF original tenía una firma digital, que deja de ser válida en el nuevo. Conserva el original.".into());
    }
    pdf.prune_objects();
    Ok((pdf, avisos))
}

fn leer(datos: &[u8], contrasena: Option<&str>) -> Result<Document, ErrorExportar> {
    let opciones = LoadOptions { password: contrasena.map(Into::into), ..Default::default() };
    Document::load_mem_with_options(datos, opciones).map_err(|e| match e {
        lopdf::Error::InvalidPassword | lopdf::Error::Unimplemented(_) | lopdf::Error::Decryption(_) => {
            ErrorExportar::Contrasena
        }
        e => e.into(),
    })
}

/// Si no se ha podido leer algún objeto que necesitan las páginas.
///
/// La lectura los omite sin avisar, y sin ellos la página puede quedar en blanco.
fn faltan_objetos(pdf: &Document) -> bool {
    let mut vistos = HashSet::new();
    let mut pendientes: Vec<&Object> = Vec::new();
    for pagina in pdf.get_pages().into_values() {
        pendientes.extend([&b"Resources"[..], b"Contents"].iter().filter_map(|&clave| {
            let propio = pdf.get_dictionary(pagina).ok()?.get(clave).ok();
            propio.or_else(|| heredado(pdf, pagina, clave))
        }));
    }
    while let Some(o) = pendientes.pop() {
        match o {
            Object::Reference(id) => {
                if !vistos.insert(*id) {
                    continue;
                }
                match pdf.objects.get(id) {
                    Some(o) => pendientes.push(o),
                    None => {
                        let uso = pdf.reference_table.get(id.0);
                        if matches!(uso, Some(XrefEntry::Normal { .. } | XrefEntry::Compressed { .. })) {
                            return true;
                        }
                    }
                }
            }
            Object::Array(v) => pendientes.extend(v),
            Object::Dictionary(d) => pendientes.extend(d.iter().map(|(_, o)| o)),
            Object::Stream(s) => pendientes.extend(s.dict.iter().map(|(_, o)| o)),
            _ => {}
        }
    }
    false
}

/// Pasa delante del salto de línea los blancos que separan de él a `endstream`.
///
/// Algunos escáneres los ponen y además escriben mal la longitud, y entonces no
/// se encuentra el final. El tamaño no cambia, así que el índice sigue valiendo.
fn enderezar_finales(mut datos: Vec<u8>) -> Vec<u8> {
    let finales: Vec<usize> =
        datos.windows(9).enumerate().filter(|(_, v)| *v == b"endstream").map(|(i, _)| i).collect();
    for fin in finales {
        let blancos = datos[..fin].iter().rev().take_while(|c| matches!(c, b' ' | b'\t')).count();
        let resto = &datos[..fin - blancos];
        let salto = if resto.ends_with(b"\r\n") { 2 } else { usize::from(resto.ends_with(b"\n") || resto.ends_with(b"\r")) };
        datos[fin - blancos - salto..fin].rotate_left(salto);
    }
    datos
}

fn esta_firmado(pdf: &Document) -> bool {
    pdf.objects.values().any(|o| {
        let Ok(d) = o.as_dict() else { return false };
        d.has(b"ByteRange") && d.has(b"Contents")
    })
}

/// Atributo de página que puede estar en ella o en sus nodos superiores.
fn heredado<'a>(pdf: &'a Document, pagina: ObjectId, clave: &[u8]) -> Option<&'a Object> {
    let mut nodo = pdf.get_dictionary(pagina).ok()?;
    for _ in 0..64 {
        if let Ok(v) = nodo.get_deref(clave, pdf) {
            return Some(v);
        }
        nodo = nodo.get_deref(b"Parent", pdf).ok()?.as_dict().ok()?;
    }
    None
}

fn numeros<const N: usize>(pdf: &Document, o: &Object) -> Option<[f32; N]> {
    let v: Vec<f32> = o.as_array().ok()?.iter().filter_map(|n| pdf.dereference(n).ok()?.1.as_float().ok()).collect();
    v.try_into().ok()
}

fn caja(pdf: &Document, pagina: ObjectId, clave: &[u8]) -> Option<Rect> {
    let [x0, y0, x1, y1] = numeros(pdf, heredado(pdf, pagina, clave)?)?;
    Some(Rect::desde_bordes(x0, y0, x1, y1)).filter(|r| r.area() > 0.0)
}

/// Zona visible de la página, en coordenadas del PDF.
fn zona_visible(pdf: &Document, pagina: ObjectId) -> Rect {
    let papel = caja(pdf, pagina, b"MediaBox").unwrap_or(Rect { x: 0.0, y: 0.0, ancho: 612.0, alto: 792.0 });
    let Some(corte) = caja(pdf, pagina, b"CropBox").filter(|c| c.interseccion(&papel) > 0.0) else { return papel };
    Rect::desde_bordes(
        corte.x.max(papel.x),
        corte.y.max(papel.y),
        corte.derecha().min(papel.derecha()),
        corte.abajo().min(papel.abajo()),
    )
}

/// Pasa de la página como se ve, con el origen arriba, a las coordenadas del PDF.
fn a_pdf(zona: &Rect, giro: i64, (x, y): (f32, f32)) -> (f32, f32) {
    match giro.rem_euclid(360) {
        90 => (zona.x + y, zona.y + x),
        180 => (zona.derecha() - x, zona.y + y),
        270 => (zona.derecha() - y, zona.abajo() - x),
        _ => (zona.x + x, zona.abajo() - y),
    }
}

fn anadir_texto(
    pdf: &mut Document,
    id: ObjectId,
    pagina: &Pagina,
    fuente: &mut Fuente,
    id_fuente: ObjectId,
) -> Result<(), ErrorExportar> {
    let zona = zona_visible(pdf, id);
    let giro = heredado(pdf, id, b"Rotate").and_then(|r| r.as_i64().ok()).unwrap_or(0);
    // Copia propia de la página: la original puede ser común a varias.
    let mut recursos = heredado(pdf, id, b"Resources").and_then(|r| r.as_dict().ok()).cloned().unwrap_or_default();
    let mut fuentes = recursos.get_deref(b"Font", pdf).and_then(Object::as_dict).cloned().unwrap_or_default();
    let nombre = (0..).map(|i| format!("CeTexto{i}")).find(|n| !fuentes.has(n.as_bytes())).unwrap_or_default();

    let solo_nuevas = pagina.origen == OrigenTexto::Mixto;
    let texto = capa::escribir(
        pagina,
        fuente,
        &nombre,
        // En una página mixta, las palabras con estilo ya están en el PDF.
        |p| !solo_nuevas || p.estilo.is_none(),
        |x, y| a_pdf(&zona, giro, pagina.enderezado.a_original((x, y), pagina.ancho, pagina.alto)),
    );
    if texto.is_empty() {
        return Ok(());
    }

    let (previo, sin_cerrar) = match pdf.get_page_content_with_limit(id, MAXIMO) {
        Ok(datos) if solo_nuevas => {
            let abiertas = recorrer(&datos, Estado::inicial(), |_, _| ());
            (None, abiertas)
        }
        Ok(datos) => {
            let (limpio, abiertas) = quitar_texto(pdf, datos, &mut recursos, &zona);
            (limpio, abiertas)
        }
        Err(_) => (None, 0),
    };
    let mut cierre = b"\n".to_vec();
    cierre.extend(b"Q ".repeat(sin_cerrar + 1));
    cierre.push(b'\n');
    cierre.extend(texto);

    let mut partes = vec![Object::Reference(pdf.add_object(Stream::new(Dictionary::new(), b"q\n".to_vec())))];
    match previo {
        Some(datos) => partes.push(pdf.add_object(comprimido(Dictionary::new(), datos)).into()),
        None => partes.extend(pdf.get_page_contents(id).into_iter().map(Object::Reference)),
    }
    partes.push(pdf.add_object(comprimido(Dictionary::new(), cierre)).into());

    fuentes.set(nombre, id_fuente);
    recursos.set("Font", fuentes);
    let dic = pdf.get_dictionary_mut(id)?;
    dic.set("Resources", recursos);
    dic.set("Contents", partes);
    Ok(())
}

/// Contenido de la página o de un formulario incluido en ella.
struct Trozo {
    datos: Vec<u8>,
    /// Trozo que lo dibuja, el nombre que le da y su objeto.
    padre: Option<(usize, Vec<u8>, ObjectId)>,
    recursos: Dictionary,
}

struct Texto {
    trozo: usize,
    rango: Range<usize>,
    /// Lo que ocupa su lugar si se quita: el salto de línea que llevan `'` y `"`.
    resto: Vec<u8>,
    borrar: bool,
    /// Recorta lo que se dibuja después, así que quitarlo cambia la página.
    recorta: bool,
}

/// Retira el texto de un OCR anterior, que se mezclaría con el nuevo al copiar.
///
/// - Se borra el que no se ve: invisible o tapado por la imagen de la página.
/// - El que se ve se deja, marcado para que no se copie: ya está en el nuevo.
///
/// Devuelve `None` si no hay nada que cambiar.
fn quitar_texto(
    pdf: &mut Document,
    datos: Vec<u8>,
    recursos: &mut Dictionary,
    zona: &Rect,
) -> (Option<Vec<u8>>, usize) {
    let mut trozos = vec![Trozo { datos, padre: None, recursos: recursos.clone() }];
    let mut textos = Vec::new();
    let sin_cerrar =
        buscar(pdf, &mut trozos, &mut textos, 0, Estado::inicial(), zona, 0);
    if textos.is_empty() {
        return (None, sin_cerrar);
    }
    // De dentro hacia fuera, porque cada formulario cambiado cambia al que lo contiene.
    let mut cambiados = vec![false; trozos.len()];
    for i in (0..trozos.len()).rev() {
        let propios: Vec<&Texto> = textos.iter().filter(|t| t.trozo == i).collect();
        if propios.is_empty() && !cambiados[i] {
            continue;
        }
        let limpio = reescribir(&trozos[i].datos, &propios);
        let Some((padre, nombre, id)) = trozos[i].padre.take() else {
            trozos[i].datos = limpio;
            continue;
        };
        let Ok(original) = pdf.get_object(id).and_then(Object::as_stream) else { continue };
        let mut dic = original.dict.clone();
        for clave in [&b"Filter"[..], b"DecodeParms", b"Length"] {
            dic.remove(clave);
        }
        dic.set("Resources", std::mem::take(&mut trozos[i].recursos));
        let copia = pdf.add_object(comprimido(dic, limpio));
        let recursos = &mut trozos[padre].recursos;
        let mut objetos = recursos.get_deref(b"XObject", pdf).and_then(Object::as_dict).cloned().unwrap_or_default();
        objetos.set(nombre, copia);
        recursos.set("XObject", objetos);
        cambiados[padre] = true;
    }
    let pagina = trozos.swap_remove(0);
    *recursos = pagina.recursos;
    (Some(pagina.datos), sin_cerrar)
}

fn buscar(
    pdf: &Document,
    trozos: &mut Vec<Trozo>,
    textos: &mut Vec<Texto>,
    actual: usize,
    estado: Estado,
    zona: &Rect,
    nivel: usize,
) -> usize {
    let datos = std::mem::take(&mut trozos[actual].datos);
    let recursos = trozos[actual].recursos.clone();
    let objetos = recursos.get_deref(b"XObject", pdf).and_then(Object::as_dict).ok();
    let sin_cerrar = recorrer(&datos, estado, |orden, estado| match orden {
        Orden::Texto { rango, operador, operandos } => {
            let resto = match (operador, &operandos[..]) {
                (b"'", _) => b"T*".to_vec(),
                (b"\"", [palabra, letra, _]) => [palabra, &b" Tw "[..], letra, b" Tc T*"].concat(),
                _ => Vec::new(),
            };
            textos.push(Texto { trozo: actual, rango, resto, borrar: estado.invisible(), recorta: estado.modo >= 4 });
        }
        Orden::Grafico { nombre } => {
            let grafico = recursos
                .get_deref(b"ExtGState", pdf)
                .and_then(Object::as_dict)
                .and_then(|g| g.get_deref(nombre, pdf))
                .and_then(Object::as_dict);
            if let Ok(g) = grafico {
                estado.transparente |= es_transparente(pdf, g);
            }
        }
        Orden::Objeto { nombre } => {
            let Some(id) = objetos.and_then(|o| o.get(nombre).ok()).and_then(|o| o.as_reference().ok()) else { return };
            let Ok(objeto) = pdf.get_object(id).and_then(Object::as_stream) else { return };
            match objeto.dict.get(b"Subtype").and_then(Object::as_name) {
                Ok(b"Image") => {
                    if es_opaca(pdf, &objeto.dict) && tapa(estado, zona) {
                        textos.iter_mut().for_each(|t| t.borrar |= !t.recorta);
                    }
                }
                Ok(b"Form") => {
                    let repetido =
                        trozos.iter().any(|t| t.padre.as_ref().is_some_and(|(p, n, _)| *p == actual && n == nombre));
                    if nivel >= PROFUNDIDAD || repetido {
                        return;
                    }
                    let datos = if objeto.is_compressed() {
                        objeto.decompressed_content_with_limit(MAXIMO)
                    } else {
                        Ok(objeto.content.clone())
                    };
                    let Ok(datos) = datos else { return };
                    let propia = objeto.dict.get_deref(b"Matrix", pdf).ok().and_then(|m| numeros(pdf, m));
                    let recursos_hijo = objeto.dict.get_deref(b"Resources", pdf).and_then(Object::as_dict);
                    trozos.push(Trozo {
                        datos,
                        padre: Some((actual, nombre.to_vec(), id)),
                        recursos: recursos_hijo.unwrap_or(&recursos).clone(),
                    });
                    let matriz = multiplicar(&propia.unwrap_or(IDENTIDAD), &estado.matriz);
                    let hijo = trozos.len() - 1;
                    buscar(pdf, trozos, textos, hijo, Estado { matriz, ..*estado }, zona, nivel + 1);
                }
                _ => {}
            }
        }
    });
    trozos[actual].datos = datos;
    sin_cerrar
}

fn es_opaca(pdf: &Document, imagen: &Dictionary) -> bool {
    let mascara = imagen.get_deref(b"ImageMask", pdf).and_then(Object::as_bool).unwrap_or(false);
    !mascara && !imagen.has(b"SMask") && !imagen.has(b"Mask")
}

/// Si el estado gráfico deja ver lo que hay debajo o mezcla los colores.
fn es_transparente(pdf: &Document, g: &Dictionary) -> bool {
    let mezcla = g.get_deref(b"BM", pdf).is_ok_and(|m| !matches!(m.as_name(), Ok(b"Normal" | b"Compatible")));
    let mascara = g.get_deref(b"SMask", pdf).is_ok_and(|m| m.as_dict().is_ok());
    let opacidad = g.get_deref(b"ca", pdf).and_then(Object::as_float).unwrap_or(1.0);
    mezcla || mascara || opacidad < 1.0
}

/// Si una imagen dibujada en ese estado cubre casi toda la página.
fn tapa(estado: &Estado, zona: &Rect) -> bool {
    let m = &estado.matriz;
    let recta = (m[1].abs() + m[2].abs()).min(m[0].abs() + m[3].abs()) < 1.0;
    let cubre = |r: &Rect| zona.dentro_de(r) > 0.95;
    let entera = match &estado.recorte {
        Recorte::Ninguno => true,
        Recorte::Rectangulo(r) => cubre(r),
        Recorte::Otro => false,
    };
    recta && entera && !estado.transparente && cubre(&transformar(m, &Rect { x: 0.0, y: 0.0, ancho: 1.0, alto: 1.0 }))
}

fn reescribir(datos: &[u8], textos: &[&Texto]) -> Vec<u8> {
    let mut salida = Vec::with_capacity(datos.len() + 32 * textos.len());
    let mut desde = 0;
    for t in textos {
        salida.extend(&datos[desde..t.rango.start]);
        if t.borrar {
            salida.extend(&t.resto);
        } else {
            // Un espacio y no vacío, porque los navegadores no hacen caso del vacío.
            salida.extend(b"/Span <</ActualText <FEFF0020>>> BDC ");
            salida.extend(&datos[t.rango.clone()]);
            salida.extend(b" EMC");
        }
        desde = t.rango.end;
    }
    salida.extend(&datos[desde..]);
    salida
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn coordenadas_con_giro_y_recorte() {
        let zona = Rect { x: 10.0, y: 20.0, ancho: 200.0, alto: 100.0 };
        // La esquina superior izquierda visible.
        for (giro, esquina) in [(0, (10.0, 120.0)), (90, (10.0, 20.0)), (180, (210.0, 20.0)), (270, (210.0, 120.0)), (-90, (210.0, 120.0))] {
            assert_eq!(a_pdf(&zona, giro, (0.0, 0.0)), esquina, "{giro}");
        }
    }

    /// PDF de una página con ese contenido y una imagen `Im` opaca.
    fn pdf(contenido: &str) -> Vec<u8> {
        let objetos = [
            "<</Type/Catalog/Pages 2 0 R>>".to_string(),
            "<</Type/Pages/Kids[3 0 R]/Count 1>>".into(),
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 100]/Contents 4 0 R/Resources<</XObject<</Im 5 0 R>>>>>>".into(),
            contenido.into(),
            "<</Type/XObject/Subtype/Image/Width 1/Height 1/ColorSpace/DeviceGray/BitsPerComponent 8/Length 1>>stream\nA\nendstream".into(),
        ];
        let mut datos = String::from("%PDF-1.4\n");
        let mut indice = String::from("xref\n0 6\n0000000000 65535 f \n");
        for (i, o) in objetos.iter().enumerate() {
            indice += &format!("{:010} 00000 n \n", datos.len());
            datos += &format!("{} 0 obj\n{o}\nendobj\n", i + 1);
        }
        let inicio = datos.len();
        (datos + &indice + &format!("trailer<</Size 6/Root 1 0 R>>\nstartxref\n{inicio}\n%%EOF")).into_bytes()
    }

    fn limpiar(contenido: &str) -> String {
        let mut pdf = leer(&pdf(&format!("<</Length {}>>stream\n{contenido}\nendstream", contenido.len())), None).unwrap();
        let id = pdf.get_pages()[&1];
        let mut recursos = heredado(&pdf, id, b"Resources").unwrap().as_dict().unwrap().clone();
        let datos = contenido.as_bytes().to_vec();
        let zona = Rect { x: 0.0, y: 0.0, ancho: 100.0, alto: 100.0 };
        quitar_texto(&mut pdf, datos, &mut recursos, &zona).0.map_or(contenido.into(), |d| String::from_utf8(d).unwrap())
    }

    #[test]
    fn solo_borra_el_texto_que_no_se_ve() {
        let imagen = "q 100 0 0 100 0 0 cm /Im Do Q";
        // Tapado por la imagen o invisible.
        assert!(!limpiar(&format!("BT (a) Tj ET {imagen}")).contains("(a)"));
        assert!(!limpiar("BT 3 Tr (a) Tj ET").contains("(a)"));
        // Encima de la imagen, o la imagen no lo cubre, está recortada o el texto la recorta.
        for visible in [
            format!("{imagen} BT (a) Tj ET"),
            "BT (a) Tj ET q 50 0 0 50 0 0 cm /Im Do Q".into(),
            "BT (a) Tj ET q 0 0 40 40 re W n 100 0 0 100 0 0 cm /Im Do Q".into(),
            format!("BT 7 Tr (a) Tj ET {imagen}"),
        ] {
            assert!(limpiar(&visible).contains("BDC (a) Tj EMC"), "{visible}");
        }
    }

    #[test]
    fn recupera_un_contenido_con_la_longitud_mal() {
        let datos = pdf("<</Length 7>>\n\tstream\r\n\tq\r\n\t/Im Do\r\n\tQ\r\n\tendstream");
        assert!(faltan_objetos(&leer(&datos, None).unwrap()));
        let pdf = leer(&enderezar_finales(datos), None).unwrap();
        assert!(!faltan_objetos(&pdf));
        assert!(pdf.get_page_content(pdf.get_pages()[&1]).windows(6).any(|v| v == b"/Im Do"));
    }
}
