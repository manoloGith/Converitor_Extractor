//! Quita del texto los párrafos vacíos que solo servían para dejar un hueco,
//! llevar un dibujo o cambiar de sección, y pasa su papel a los de al lado.

const VACIO: &str = "<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"";
const TRAS_ALTURA: &str = "\" w:lineRule=\"exact\"/><w:rPr><w:sz w:val=\"2\"/></w:rPr>";

/// Principio del último párrafo escrito, si el texto acaba en uno que se puede
/// cambiar: sin cuadros de texto, que llevan dentro otros párrafos.
fn ultimo(xml: &str) -> Option<usize> {
    let inicio = xml.ends_with("</w:p>").then(|| xml.rfind("<w:p>"))??;
    let parrafo = &xml[inicio..];
    let sencillo = !parrafo.contains("txbxContent") && !parrafo.contains("<w:sectPr>") && !parrafo.contains("<w:framePr");
    sencillo.then_some(inicio)
}

fn fin_propiedades(xml: &str, desde: usize) -> Option<usize> {
    xml[desde..].find("</w:pPr>").map(|i| desde + i)
}

pub fn coser(xml: &str) -> String {
    let mut salida = String::with_capacity(xml.len());
    let mut resto = xml;
    while let Some(i) = resto.find(VACIO) {
        salida += &resto[..i];
        resto = &resto[i..];
        let paso = coser_vacio(&mut salida, resto).unwrap_or_else(|| {
            salida += VACIO;
            VACIO.len()
        });
        resto = &resto[paso..];
    }
    salida + resto
}

/// Resuelve el párrafo vacío con el que empieza `xml`. Devuelve cuánto ocupa.
fn coser_vacio(salida: &mut String, xml: &str) -> Option<usize> {
    let (altura, cola) = xml[VACIO.len()..].split_once(TRAS_ALTURA)?;
    let altura: i32 = altura.parse().ok()?;
    let ocupa = |resto: &str| xml.len() - resto.len();

    if let Some(resto) = cola.strip_prefix("</w:pPr></w:p>") {
        // Antes de una tabla o al final: el hueco pasa a ser espacio posterior.
        if resto.starts_with("<w:p>") {
            return None;
        }
        let inicio = ultimo(salida)?;
        let espacio = "w:after=\"0\"";
        let donde = inicio + salida[inicio..].find(espacio)?;
        if altura > 1 {
            salida.replace_range(donde..donde + espacio.len(), &format!("w:after=\"{altura}\""));
        }
        return Some(ocupa(resto));
    }
    if cola.starts_with("<w:sectPr>") {
        let (seccion, resto) = cola.split_once("</w:pPr></w:p>")?;
        let fin = fin_propiedades(salida, ultimo(salida)?)?;
        salida.insert_str(fin, seccion);
        return Some(ocupa(resto));
    }
    // Lleva dibujos fijos o un cambio de columna: pasan al párrafo siguiente.
    let cuerpo = cola.strip_prefix("</w:pPr>").filter(|_| altura <= 1)?;
    let fin = fin_de_parrafo(cuerpo)?;
    let (contenido, resto) = (&cuerpo[..fin], &cuerpo[fin + "</w:p>".len()..]);
    if !resto.starts_with("<w:p>") {
        return None;
    }
    let propiedades = fin_propiedades(resto, 0)? + "</w:pPr>".len();
    // El siguiente puede ser otro vacío, que se queda para dejar el hueco.
    *salida += &resto[..propiedades];
    *salida += contenido;
    Some(ocupa(&resto[propiedades..]))
}

/// Final del párrafo en curso, saltando los que haya dentro de sus cuadros.
fn fin_de_parrafo(xml: &str) -> Option<usize> {
    let (mut desde, mut nivel) = (0, 0usize);
    loop {
        let fin = desde + xml[desde..].find("</w:p>")?;
        nivel += xml[desde..fin].matches("<w:p>").count();
        if nivel == 0 {
            return Some(fin);
        }
        nivel -= 1;
        desde = fin + "</w:p>".len();
    }
}

#[cfg(test)]
mod pruebas {
    use super::super::xml::hueco;
    use super::*;

    const P: &str = "<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"200\"/></w:pPr><w:r/></w:p>";

    #[test]
    fn el_hueco_antes_de_una_tabla_es_espacio_posterior() {
        let xml = coser(&format!("{P}{}<w:tbl></w:tbl>", hueco(10.0, "")));
        assert_eq!(xml, format!("{}<w:tbl></w:tbl>", P.replace("w:after=\"0\"", "w:after=\"200\"")));
        // Entre dos tablas tiene que quedar.
        let xml = format!("</w:tbl>{}<w:tbl>", hueco(10.0, ""));
        assert_eq!(coser(&xml), xml);
    }

    #[test]
    fn los_dibujos_y_las_secciones_van_en_parrafos_con_texto() {
        let cuadro = format!("<w:r><w:txbxContent>{P}</w:txbxContent></w:r>");
        let seccion = hueco(0.0, "").replace("</w:pPr>", "<w:sectPr></w:sectPr></w:pPr>");
        let xml = coser(&format!("{}{P}{seccion}", hueco(0.0, &cuadro)));
        assert_eq!(xml, P.replace("</w:pPr>", &format!("</w:pPr>{cuadro}")) + &seccion);
        let xml = coser(&format!("{P}{seccion}"));
        assert_eq!(xml, P.replace("</w:pPr>", "<w:sectPr></w:sectPr></w:pPr>"));
    }
}
