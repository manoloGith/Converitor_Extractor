use ce_modelo::{Bloque, Documento, TipoBloque};

/// Repasa el documento completo: lo que solo se ve comparando páginas.
///
/// Reconoce encabezados y pies repetidos y números de página, y después llama
/// a [`numerar`].
pub fn revisar_documento(doc: &mut Documento) {
    marcar_repetidos(doc);
    for b in doc.paginas.iter_mut().flat_map(|p| &mut p.bloques) {
        if matches!(b.tipo, TipoBloque::Encabezado | TipoBloque::Pie) && es_numero_pagina(&b.texto()) {
            b.tipo = TipoBloque::NumeroPagina;
        }
    }
    numerar(doc);
}

/// Coloca los bloques marginales, da nivel a los títulos y asigna los identificadores.
///
/// Hay que repetirlo si cambia el tipo de algún bloque.
pub fn numerar(doc: &mut Documento) {
    asignar_niveles(doc);
    for p in &mut doc.paginas {
        let alto = p.alto;
        p.bloques.sort_by_key(|b| match (b.tipo.es_marginal(), b.caja.centro().1 < alto / 2.0) {
            (true, true) => 0,
            (false, _) => 1,
            (true, false) => 2,
        });
        for (i, b) in p.bloques.iter_mut().enumerate() {
            b.id = format!("p{}-b{}", p.numero, i + 1);
        }
    }
}

fn marcar_repetidos(doc: &mut Documento) {
    // Los números cambian de una página a otra: se comparan como si fueran iguales.
    let clave = |b: &Bloque, arriba: bool| -> String {
        let t: String = b.texto().chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).collect();
        format!("{arriba}{}", t.to_lowercase())
    };
    let zona = |b: &Bloque, alto: f32| -> Option<bool> {
        let texto = !b.lineas.is_empty() && b.lineas.len() <= 3 && b.tabla.is_none();
        match b.caja.centro().1 / alto {
            y if texto && y < 0.12 => Some(true),
            y if texto && y > 0.88 => Some(false),
            _ => None,
        }
    };
    let mut veces = std::collections::HashMap::new();
    for p in &doc.paginas {
        let mut claves: Vec<String> =
            p.bloques.iter().filter_map(|b| zona(b, p.alto).map(|z| clave(b, z))).collect();
        claves.sort();
        claves.dedup();
        for c in claves {
            *veces.entry(c).or_insert(0usize) += 1;
        }
    }
    let minimo = 2.max(doc.paginas.len() / 4);
    for p in &mut doc.paginas {
        for b in &mut p.bloques {
            if let Some(arriba) = zona(b, p.alto)
                && !b.tipo.es_marginal()
                && veces[&clave(b, arriba)] >= minimo
            {
                b.tipo = if arriba { TipoBloque::Encabezado } else { TipoBloque::Pie };
                b.nivel = None;
            }
        }
    }
}

/// «7», «- 7 -», «Página 7 de 20», «pág. 7», «vii», «7/20».
fn es_numero_pagina(texto: &str) -> bool {
    let mut cifras = 0;
    let conocido = texto
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .all(|t| {
            let numero = t.len() <= 4 && t.bytes().all(|b| b.is_ascii_digit())
                || t.len() <= 6 && t.bytes().all(|b| b"ivxl".contains(&b));
            cifras += usize::from(numero);
            numero || matches!(t, "página" | "pagina" | "pág" | "pag" | "p" | "de")
        });
    conocido && (1..=2).contains(&cifras)
}

/// Da nivel a los títulos según el tamaño de letra: el mayor es el 1.
fn asignar_niveles(doc: &mut Documento) {
    let tamano = |b: &Bloque| -> f32 {
        let mut v: Vec<f32> = b
            .palabras()
            .map(|p| p.estilo.as_ref().map_or(p.caja.alto * 0.8, |e| e.tamano))
            .collect();
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    };
    let titulos = || doc.paginas.iter().flat_map(|p| &p.bloques).filter(|b| b.tipo == TipoBloque::Titulo);
    let mut tamanos: Vec<f32> = titulos().filter(|b| b.nivel != Some(1)).map(tamano).collect();
    tamanos.sort_by(|a, b| b.total_cmp(a));
    // Tamaños casi iguales son el mismo nivel: en un escaneado nunca salen idénticos.
    let mut niveles: Vec<f32> = Vec::new();
    for t in tamanos {
        if niveles.last().is_none_or(|&n| t < 0.87 * n) {
            niveles.push(t);
        }
    }
    let base = if titulos().any(|b| b.nivel == Some(1)) { 2 } else { 1 };
    for b in doc.paginas.iter_mut().flat_map(|p| &mut p.bloques) {
        if b.tipo != TipoBloque::Titulo {
            b.nivel = None;
        } else if b.nivel != Some(1) {
            let t = tamano(b);
            let i = niveles.iter().position(|&n| t >= 0.87 * n).unwrap_or(0);
            b.nivel = Some((base + i).min(6) as u8);
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::es_numero_pagina;

    #[test]
    fn numeros_de_pagina() {
        for t in ["7", "- 12 -", "Página 1 de 2", "Pág. 3", "xii", "4/20"] {
            assert!(es_numero_pagina(t), "{t}");
        }
        for t in ["Revista de Ecología, vol. 12", "", "página", "2026 03 14", "Tel. 910"] {
            assert!(!es_numero_pagina(t), "{t}");
        }
    }
}
