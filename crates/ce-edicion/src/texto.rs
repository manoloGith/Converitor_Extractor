//! Cambia el texto de unas líneas sin perder las cajas de las palabras.

use ce_modelo::{Linea, Palabra, Rect};

/// Texto para editar: un renglón por línea.
pub fn texto_editable(lineas: &[Linea]) -> String {
    lineas.iter().map(Linea::texto).collect::<Vec<_>>().join("\n")
}

/// Escribe `texto` en `lineas`, un renglón por línea.
///
/// Las palabras que no cambian conservan su caja, su estilo y su confianza. Las
/// nuevas ocupan el sitio de las que sustituyen y quedan con confianza 1,
/// porque las ha escrito una persona. `caja` es el sitio del bloque, por si no
/// había texto.
pub fn escribir(lineas: &mut Vec<Linea>, texto: &str, caja: Rect) {
    let nuevas: Vec<Vec<&str>> =
        texto.lines().map(|l| l.split_whitespace().collect()).filter(|l: &Vec<_>| !l.is_empty()).collect();
    let fichas: Vec<&str> = nuevas.iter().flatten().copied().collect();
    let viejas: Vec<Palabra> = std::mem::take(lineas).into_iter().flat_map(|l| l.palabras).collect();
    let mut palabras = casar(&viejas, &fichas, caja).into_iter();
    *lineas = nuevas
        .iter()
        .filter_map(|l| {
            let palabras: Vec<Palabra> = palabras.by_ref().take(l.len()).collect();
            Some(Linea { caja: Rect::envolver(palabras.iter().map(|p| &p.caja))?, palabras })
        })
        .collect();
}

fn casar(viejas: &[Palabra], fichas: &[&str], caja: Rect) -> Vec<Palabra> {
    let mut salida: Vec<Palabra> = Vec::with_capacity(fichas.len());
    let (mut i, mut j) = (0, 0);
    let mut iguales = comunes(viejas, fichas);
    iguales.push((viejas.len(), fichas.len()));
    for (vi, fj) in iguales {
        sustituir(&viejas[i..vi], &fichas[j..fj], viejas.get(vi), caja, &mut salida);
        if let Some(v) = viejas.get(vi) {
            salida.push(v.clone());
        }
        (i, j) = (vi + 1, fj + 1);
    }
    salida
}

/// Posiciones de las palabras que no cambian (subsecuencia común más larga).
fn comunes(viejas: &[Palabra], fichas: &[&str]) -> Vec<(usize, usize)> {
    let igual = |i: usize, j: usize| viejas[i].texto == fichas[j];
    let corto = viejas.len().min(fichas.len());
    let antes = (0..corto).take_while(|&k| igual(k, k)).count();
    let (n, m) = (viejas.len(), fichas.len());
    let despues = (0..corto - antes).take_while(|&k| igual(n - 1 - k, m - 1 - k)).count();
    let (a, b) = (n - antes - despues, m - antes - despues);
    let mut pares: Vec<_> = (0..antes).map(|k| (k, k)).collect();
    // Con un texto pegado enorme se renuncia a emparejar el centro para no gastar memoria.
    if a * b <= 4_000_000 {
        let mut largo = vec![0u32; (a + 1) * (b + 1)];
        for i in (0..a).rev() {
            for j in (0..b).rev() {
                largo[i * (b + 1) + j] = if igual(antes + i, antes + j) {
                    largo[(i + 1) * (b + 1) + j + 1] + 1
                } else {
                    largo[(i + 1) * (b + 1) + j].max(largo[i * (b + 1) + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < a && j < b {
            if igual(antes + i, antes + j) {
                pares.push((antes + i, antes + j));
                (i, j) = (i + 1, j + 1);
            } else if largo[(i + 1) * (b + 1) + j] >= largo[i * (b + 1) + j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    pares.extend((0..despues).rev().map(|k| (n - 1 - k, m - 1 - k)));
    pares
}

fn sustituir(viejas: &[Palabra], fichas: &[&str], siguiente: Option<&Palabra>, caja: Rect, salida: &mut Vec<Palabra>) {
    let nueva = |texto: &str, caja: Rect, modelo: Option<&Palabra>| Palabra {
        texto: texto.into(),
        caja,
        confianza: 1.0,
        estilo: modelo.and_then(|p| p.estilo.clone()),
        texto_ocr: None,
        lecturas: vec![],
    };
    let (n, m) = (viejas.len(), fichas.len());
    if m == 0 {
        return;
    }
    if n == 0 {
        // Palabras añadidas: a continuación de la anterior.
        for f in fichas {
            let letras = f.chars().count() as f32;
            let (sitio, modelo) = match (salida.last(), siguiente) {
                (Some(p), _) => {
                    let letra = p.caja.ancho / p.texto.chars().count().max(1) as f32;
                    let x = (p.caja.derecha() + 0.5 * letra).min(caja.derecha().max(p.caja.derecha()));
                    (Rect { x, ancho: letra * letras, ..p.caja }, Some(p))
                }
                (None, Some(p)) => {
                    let letra = p.caja.ancho / p.texto.chars().count().max(1) as f32;
                    (Rect { x: (p.caja.x - letra * (letras + 0.5)).max(0.0), ancho: letra * letras, ..p.caja }, Some(p))
                }
                (None, None) => {
                    let alto = caja.alto.min(12.0);
                    (Rect { ancho: (0.5 * alto * letras).min(caja.ancho), alto, ..caja }, None)
                }
            };
            let p = nueva(f, sitio, modelo);
            salida.push(p);
        }
        return;
    }
    if m >= n {
        // Cada palabra vieja se reparte entre las que ocupan su sitio.
        for (k, v) in viejas.iter().enumerate() {
            let suyas = &fichas[k * m / n..(k + 1) * m / n];
            let total: usize = suyas.iter().map(|f| f.chars().count()).sum::<usize>() + suyas.len() - 1;
            let letra = v.caja.ancho / total.max(1) as f32;
            let mut x = v.caja.x;
            for f in suyas {
                let ancho = letra * f.chars().count() as f32;
                salida.push(nueva(f, Rect { x, ancho, ..v.caja }, Some(v)));
                x += ancho + letra;
            }
        }
    } else {
        for (k, f) in fichas.iter().enumerate() {
            let suyas = &viejas[k * n / m..(k + 1) * n / m];
            let primera = &suyas[0];
            // Si el trozo cambia de renglón, la palabra se queda en el primero.
            let renglon = suyas.iter().filter(|v| v.caja.solape_y(&primera.caja) > 0.5 * primera.caja.alto);
            let sitio = Rect::envolver(renglon.map(|v| &v.caja)).unwrap_or(primera.caja);
            salida.push(nueva(f, sitio, Some(primera)));
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::muestras::linea;

    const CAJA: Rect = Rect { x: 0.0, y: 0.0, ancho: 300.0, alto: 40.0 };

    #[test]
    fn lo_que_no_cambia_conserva_su_caja() {
        let mut l = vec![linea("El arrendatarlo paga", 0.0), linea("cada mes", 15.0)];
        let antes = l.clone();
        escribir(&mut l, "El arrendatario paga\ncada mes", CAJA);
        assert_eq!(texto_editable(&l), "El arrendatario paga\ncada mes");
        assert_eq!(l[0].palabras[0], antes[0].palabras[0]);
        assert_eq!(l[0].palabras[1].caja, antes[0].palabras[1].caja);
        assert_eq!(l[0].palabras[1].confianza, 1.0);
        assert_eq!(l[1], antes[1]);
    }

    #[test]
    fn separa_junta_anade_y_borra() {
        let mut l = vec![linea("la casaroja es bo nita", 0.0)];
        let caja = l[0].palabras[1].caja;
        escribir(&mut l, "la casa roja es bonita hoy", CAJA);
        let p = &l[0].palabras;
        assert_eq!(p.len(), 6);
        assert!(p[1].caja.x == caja.x && p[2].caja.derecha() <= caja.derecha() + 0.1);
        assert!(p[5].caja.x > p[4].caja.x);
        escribir(&mut l, "la\ncasa", CAJA);
        assert_eq!(l.len(), 2);
        escribir(&mut l, "  \n", CAJA);
        assert!(l.is_empty());
        escribir(&mut l, "uno dos", CAJA);
        assert_eq!(texto_editable(&l), "uno dos");
        assert!(l[0].palabras[1].caja.x > l[0].palabras[0].caja.x);
    }

    #[test]
    fn juntar_renglones_no_pierde_palabras() {
        let mut l = vec![linea("uno dos", 0.0), linea("tres cuatro", 15.0)];
        escribir(&mut l, "uno dos tres cuatro", CAJA);
        assert_eq!((l.len(), l[0].palabras.len()), (1, 4));
        assert_eq!(l[0].palabras[3].confianza, 0.5);
    }
}
