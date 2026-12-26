//! Entrena el aprendizaje base con palabras revisadas.
//!
//! `entrenar salida.json palabras.tsv…`, con estas columnas en cada línea: página,
//! bloque, leída, correcta (vacía si no se ha revisado), confianza y las demás lecturas
//! del OCR, cada una como `texto=ventaja` y separadas por espacios. Van todas las
//! palabras de cada página, en orden.
//!
//! Mide por partes: las páginas de cada quinta parte se corrigen con lo aprendido
//! de las otras. Con la variable `DETALLE` enseña además cada cambio.

use ce_aprendizaje::{Ejemplo, Entorno, Perfil};
use ce_modelo::{Lectura, Palabra, Rect};
use std::{env, fs, thread};

struct Caso {
    archivo: usize,
    parte: usize,
    ejemplo: Ejemplo,
}

/// Una palabra con su página, su bloque y su corrección.
fn leer(linea: &str) -> Option<(&str, &str, &str, Palabra)> {
    let campos: Vec<&str> = linea.split('\t').collect();
    let [pagina, bloque, leida, correcta, confianza, lecturas] = campos[..] else { return None };
    let lectura = |t: &str| {
        let (texto, ventaja) = t.rsplit_once('=')?;
        Some(Lectura { texto: texto.into(), ventaja: ventaja.parse().ok()? })
    };
    let palabra = Palabra {
        texto: leida.into(),
        caja: Rect::default(),
        confianza: confianza.parse().ok()?,
        estilo: None,
        texto_ocr: None,
        lecturas: lecturas.split(' ').filter_map(lectura).collect(),
    };
    Some((pagina, bloque, correcta, palabra))
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let (salida, archivos) = args.split_first().expect("falta la salida");
    let mut casos: Vec<Caso> = Vec::new();
    let mut paginas = 0;
    for (archivo, ruta) in archivos.iter().enumerate() {
        let texto = fs::read_to_string(ruta).expect("no se puede leer");
        let palabras: Vec<_> = texto.lines().filter_map(leer).collect();
        for pagina in palabras.chunk_by(|a, b| a.0 == b.0) {
            paginas += 1;
            let bloques: Vec<_> = pagina.chunk_by(|a, b| a.1 == b.1).collect();
            let textos: Vec<Vec<&Palabra>> = bloques.iter().map(|b| b.iter().map(|p| &p.3).collect()).collect();
            for (bloque, entornos) in bloques.iter().zip(Entorno::de_pagina(&textos)) {
                for ((_, _, correcta, p), entorno) in bloque.iter().zip(entornos).filter(|(p, _)| !p.2.is_empty()) {
                    let ejemplo = Ejemplo { leida: p.texto.clone(), correcta: correcta.to_string(), confianza: p.confianza, entorno };
                    casos.push(Caso { archivo, parte: paginas % 5, ejemplo });
                }
            }
        }
    }

    // Cada caso con la propuesta que se le hace y su probabilidad.
    let mut pruebas: Vec<(&Caso, String, f32)> = thread::scope(|s| {
        let partes: Vec<_> = (0..5)
            .map(|parte| {
                let casos = &casos;
                s.spawn(move || {
                    let resto: Vec<Ejemplo> = casos.iter().filter(|c| c.parte != parte).map(|c| c.ejemplo.clone()).collect();
                    let mut perfil = Perfil::default();
                    perfil.entrenar(&resto);
                    let dentro = casos.iter().filter(|c| c.parte == parte);
                    dentro
                        .map(|c| {
                            let e = &c.ejemplo;
                            let (nueva, p) = perfil.proponer_en(&e.leida, e.confianza, &e.entorno).unwrap_or((e.leida.clone(), 0.0));
                            (c, nueva, p)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        partes.into_iter().flat_map(|p| p.join().expect("fallo al medir")).collect()
    });
    for (i, archivo) in archivos.iter().enumerate() {
        let suyas = || pruebas.iter().filter(|p| p.0.archivo == i);
        let mal = |p: &&(&Caso, String, f32)| p.0.ejemplo.leida != p.0.ejemplo.correcta;
        println!("{archivo}: {} palabras, {} mal leídas", suyas().count(), suyas().filter(mal).count());
        for umbral in [0.2, 0.3, 0.5, 0.6, 0.7, 0.8, 0.9, 0.95] {
            let cambios = || suyas().filter(|p| p.2 >= umbral);
            let arregla = cambios().filter(|p| p.1 == p.0.ejemplo.correcta).count();
            let estropea = cambios().filter(|p| p.0.ejemplo.leida == p.0.ejemplo.correcta).count();
            println!("  con seguridad {umbral}: arregla {arregla}, estropea {estropea}, cambia mal por mal {}", cambios().count() - arregla - estropea);
        }
    }
    if env::var_os("DETALLE").is_some() {
        pruebas.sort_by(|a, b| b.2.total_cmp(&a.2));
        for (c, nueva, p) in &pruebas {
            let e = &c.ejemplo;
            println!("{}\t{p:.2}\t{}\t{nueva}\t{}\t{:?}", c.archivo, e.leida, e.correcta, e.entorno);
        }
    }

    let mut perfil = Perfil::default();
    perfil.entrenar(&casos.into_iter().map(|c| c.ejemplo).collect::<Vec<_>>());
    println!("{}", perfil.resumen());
    perfil.guardar(salida).expect("no se puede guardar");
}
