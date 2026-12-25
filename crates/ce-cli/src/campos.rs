//! Órdenes para sacar datos de los PDF con plantillas.

use crate::Resultado;
use ce_campos::{Campo, Estado, Plantilla, TipoCampo, buscar_habituales, elegir, guardar, leer, sugerir};
use ce_modelo::{Documento, Linea, Pagina, Rect, TipoBloque};
use ce_nucleo::{Config, Nucleo, Opciones, PaginaPreparada, rutas};
use clap::Args;
use std::path::{Path, PathBuf};

#[derive(Args)]
pub struct Crear {
    /// PDF de muestra
    pdf: PathBuf,
    /// Zona en puntos: página:x,y,ancho,alto[:nombre[:tipo]]. Se puede repetir
    /// [por defecto: las fechas, NIF, importes y otros datos habituales que se encuentren]
    #[arg(short, long = "zona", value_parser = leer_zona)]
    zonas: Vec<ZonaPedida>,
    /// Plantilla que se crea
    #[arg(short, long)]
    salida: PathBuf,
}

#[derive(Args)]
pub struct Extraer {
    /// Archivos PDF o carpetas
    #[arg(required = true)]
    pdf: Vec<PathBuf>,
    /// Plantilla. Con varias, se usa en cada PDF la que más se parece
    #[arg(short = 't', long = "plantilla", required = true)]
    plantillas: Vec<PathBuf>,
    /// Archivo .xlsx, .csv o .json con los datos
    #[arg(short, long)]
    salida: PathBuf,
    /// Cada PDF contiene varios documentos iguales seguidos
    #[arg(long)]
    varios: bool,
    #[arg(long)]
    contrasena: Option<String>,
}

#[derive(Clone)]
struct ZonaPedida {
    pagina: u32,
    zona: Rect,
    nombre: Option<String>,
    tipo: Option<TipoCampo>,
}

fn leer_zona(texto: &str) -> Result<ZonaPedida, String> {
    let mut partes = texto.splitn(4, ':');
    let mut parte = || partes.next().map(str::trim).filter(|p| !p.is_empty());
    let pagina = parte().and_then(|p| p.parse().ok()).ok_or("falta el número de página")?;
    let medidas: Vec<f32> = parte().unwrap_or_default().split(',').filter_map(|n| n.trim().parse().ok()).collect();
    let [x, y, ancho, alto] = medidas[..] else { return Err("la zona son cuatro números: x,y,ancho,alto".into()) };
    let nombre = parte().map(String::from);
    let tipo = match parte() {
        None => None,
        Some(t) => Some(serde_json::from_value(t.into()).map_err(|_| format!("«{t}» no es un tipo de campo"))?),
    };
    Ok(ZonaPedida { pagina, zona: Rect { x, y, ancho, alto }, nombre, tipo })
}

fn nucleo(runtime: PathBuf) -> Resultado<Nucleo> {
    Ok(Nucleo::nuevo(Config { perfil: rutas::perfil(), ..Config::en(runtime) })?)
}

pub fn crear(runtime: PathBuf, c: Crear) -> Resultado {
    let doc = nucleo(runtime)?.analizar(&c.pdf, &Opciones::default())?;
    let campos: Vec<Campo> = if c.zonas.is_empty() {
        buscar_habituales(&doc).iter().map(|h| h.a_campo()).collect()
    } else {
        let pedido = |z: ZonaPedida| {
            let campo = sugerir(&doc, z.pagina, z.zona);
            Campo { nombre: z.nombre.unwrap_or(campo.nombre.clone()), tipo: z.tipo.unwrap_or(campo.tipo), ..campo }
        };
        c.zonas.into_iter().map(pedido).collect()
    };
    if campos.is_empty() {
        return Err("no se ha encontrado ningún dato habitual; indica las zonas con --zona".into());
    }
    let nombre = c.salida.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let plantilla = Plantilla::crear(nombre, &doc, sin_repetir(campos));
    for campo in &plantilla.campos {
        println!("{} ({}): {}", campo.nombre, campo.tipo.nombre(), leer(&doc, campo).texto.replace('\n', " / "));
    }
    plantilla.guardar(&c.salida)?;
    println!("Guardada en {}", c.salida.display());
    Ok(())
}

/// Dos campos con el mismo nombre irían a la misma columna.
fn sin_repetir(mut campos: Vec<Campo>) -> Vec<Campo> {
    for i in 0..campos.len() {
        let base = campos[i].nombre.clone();
        let mut n = 2;
        while campos[..i].iter().any(|c| c.nombre == campos[i].nombre) {
            campos[i].nombre = format!("{base} {n}");
            n += 1;
        }
    }
    campos
}

pub fn extraer(runtime: PathBuf, e: Extraer) -> Resultado {
    let plantillas: Vec<Plantilla> = e
        .plantillas
        .iter()
        .map(|p| Plantilla::cargar(p).map_err(|error| format!("{}: {error}", p.display())))
        .collect::<Result<_, _>>()?;
    let extension = e.salida.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if !["xlsx", "csv", "json"].contains(&extension.as_str()) {
        return Err("la salida tiene que ser .xlsx, .csv o .json".into());
    }
    let archivos = buscar_pdf(&e.pdf)?;
    let nucleo = nucleo(runtime)?;
    let opciones = Opciones { contrasena: e.contrasena, ..Default::default() };
    let mut registros = Vec::new();
    let mut fallidos = 0;
    for (i, ruta) in archivos.iter().enumerate() {
        println!("{}/{} {}", i + 1, archivos.len(), ruta.display());
        let doc = match nucleo.analizar(ruta, &opciones) {
            Ok(d) => d,
            Err(error) => {
                fallidos += 1;
                eprintln!("  No se pudo leer: {error}");
                continue;
            }
        };
        let plantilla = match &plantillas[..] {
            [unica] => unica,
            varias => match elegir(varias, &doc) {
                Some((p, _)) => p,
                None => {
                    fallidos += 1;
                    eprintln!("  No se parece a ninguna plantilla");
                    continue;
                }
            },
        };
        let nuevos = aplicar(&nucleo, plantilla, &doc, ruta, &opciones, e.varios);
        for c in nuevos.iter().flat_map(|r| &r.campos) {
            let marca = if c.estado == Estado::Correcto { "" } else { "  <- revisar" };
            let valor = if c.valor.is_empty() { &c.texto } else { &c.valor };
            println!("  {}: {}{marca}", c.nombre, valor.replace('\n', " / "));
        }
        registros.extend(nuevos);
    }
    guardar(&registros, &e.salida)?;
    println!("{} documentos guardados en {}", registros.len(), e.salida.display());
    if fallidos > 0 { Err(format!("{fallidos} archivos se han quedado sin datos").into()) } else { Ok(()) }
}

/// Aplica la plantilla y vuelve a leer en la imagen las zonas vacías o dudosas.
fn aplicar(
    nucleo: &Nucleo,
    plantilla: &Plantilla,
    doc: &Documento,
    ruta: &Path,
    opciones: &Opciones,
    varios: bool,
) -> Vec<ce_campos::Registro> {
    // Se guarda la última página dibujada: los campos suelen ir seguidos.
    let mut ultima: Option<(u32, PaginaPreparada)> = None;
    let mut releer = |p: &Pagina, zona: Rect| -> Option<Vec<Linea>> {
        if ultima.as_ref().is_none_or(|(n, _)| *n != p.numero) {
            ultima = Some((p.numero, nucleo.preparar_pagina(ruta, p.numero, p.enderezado, opciones).ok()?));
        }
        let (_, preparada) = ultima.as_ref()?;
        Some(nucleo.leer_zona(preparada, zona, TipoBloque::Parrafo).ok()?.lineas)
    };
    if varios {
        plantilla.extraer_varios(doc, &mut releer)
    } else {
        vec![plantilla.extraer_con(doc, &mut releer)]
    }
}

/// Los PDF indicados y los de las carpetas, sin entrar en sus subcarpetas.
fn buscar_pdf(rutas: &[PathBuf]) -> Resultado<Vec<PathBuf>> {
    let mut salida = Vec::new();
    for ruta in rutas {
        if ruta.is_dir() {
            let mut dentro: Vec<PathBuf> = std::fs::read_dir(ruta)?.filter_map(|e| Some(e.ok()?.path())).collect();
            dentro.retain(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")));
            dentro.sort();
            salida.extend(dentro);
        } else {
            salida.push(ruta.clone());
        }
    }
    if salida.is_empty() { Err("no hay ningún PDF".into()) } else { Ok(salida) }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn zonas_en_texto() {
        let z = leer_zona("1:10,20.5,30,8:Total: con IVA:importe").map(|z| (z.pagina, z.zona.y, z.nombre, z.tipo));
        assert!(z.is_err(), "el nombre no puede llevar dos puntos");
        let z = leer_zona("2:10,20.5,30,8:Total:importe").unwrap();
        assert_eq!((z.pagina, z.zona.y, z.nombre.as_deref(), z.tipo), (2, 20.5, Some("Total"), Some(TipoCampo::Importe)));
        assert!(leer_zona("1:10,20,30,8").unwrap().tipo.is_none());
        for malo in ["", "1", "1:1,2,3", "1:1,2,3,4:x:nada"] {
            assert!(leer_zona(malo).is_err(), "{malo}");
        }
    }
}
