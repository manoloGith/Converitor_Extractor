//! Entrena el aprendizaje base con palabras revisadas a mano.
//!
//! `entrenar ejemplos.tsv [salida.json]`, con `leída ⇥ correcta ⇥ confianza` por línea.
//! Mide por partes: cada quinto se corrige con lo aprendido de los otros cuatro.

use ce_aprendizaje::{Ejemplo, Perfil};
use std::{env, fs};

fn main() {
    let mut args = env::args().skip(1);
    let texto = fs::read_to_string(args.next().expect("falta el archivo de ejemplos")).expect("no se puede leer");
    let ejemplos: Vec<Ejemplo> = texto
        .lines()
        .filter_map(|l| {
            let mut c = l.split('\t');
            Some(Ejemplo { leida: c.next()?.into(), correcta: c.next()?.into(), confianza: c.next()?.parse().ok()? })
        })
        .collect();

    // Leída, correcta, propuesta y su probabilidad.
    let mut pruebas: Vec<(&str, &str, String, f32)> = Vec::new();
    for parte in 0..5 {
        let dentro = |i: usize| i % 5 == parte;
        let resto: Vec<Ejemplo> =
            ejemplos.iter().enumerate().filter(|(i, _)| !dentro(*i)).map(|(_, e)| e.clone()).collect();
        let mut perfil = Perfil::default();
        perfil.entrenar(&resto);
        for (_, e) in ejemplos.iter().enumerate().filter(|(i, _)| dentro(*i)) {
            let (nueva, p) = perfil.proponer(&e.leida, e.confianza).unwrap_or((e.leida.clone(), 0.0));
            pruebas.push((&e.leida, &e.correcta, nueva, p));
        }
    }
    let malas = ejemplos.iter().filter(|e| e.leida != e.correcta).count();
    println!("{} palabras revisadas, {malas} mal leídas", ejemplos.len());
    for umbral in [0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9] {
        let cambios = pruebas.iter().filter(|p| p.3 >= umbral);
        let arregla = cambios.clone().filter(|p| p.2 == p.1).count();
        let estropea = cambios.filter(|p| p.0 == p.1).count();
        println!("con seguridad {umbral}: arregla {arregla}, estropea {estropea}");
    }
    if env::var_os("DETALLE").is_some() {
        pruebas.sort_by(|a, b| b.3.total_cmp(&a.3));
        for (leida, correcta, nueva, p) in &pruebas {
            println!("{p:.2}\t{leida}\t{nueva}\t{correcta}");
        }
    }

    let mut perfil = Perfil::default();
    perfil.entrenar(&ejemplos);
    println!("{}", perfil.resumen());
    if let Some(salida) = args.next() {
        perfil.guardar(salida).expect("no se puede guardar");
    }
}
