//! Programa de consola del núcleo.

mod campos;
mod exportar;
mod preparar;

use ce_aprendizaje::Perfil;
use ce_estructura::EntradaPagina;
use ce_modelo::{Documento, TipoBloque, TipoControl};
use ce_nucleo::{Config, Consumo, Nucleo, Opciones, rutas};
use clap::{Args, Parser, Subcommand, ValueEnum};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

type Resultado<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[derive(Parser)]
#[command(name = "converitor", version, about = "Lee un PDF, una imagen o un PostScript en español, digital o escaneado, y reconoce su texto y su estructura")]
struct Cli {
    /// Carpeta con las bibliotecas y los modelos [por defecto: «runtime», junto al programa o en la carpeta actual]
    #[arg(long, global = true)]
    runtime: Option<PathBuf>,
    #[command(subcommand)]
    orden: Orden,
}

#[derive(Subcommand)]
enum Orden {
    /// Descarga las bibliotecas y los modelos. Solo hace falta una vez y es lo único que usa internet
    Preparar {
        /// Sistema para el que se descargan las bibliotecas
        #[arg(long, value_enum, default_value_t = preparar::Sistema::actual())]
        sistema: preparar::Sistema,
    },
    /// Analiza un PDF, una imagen o un PostScript y guarda el texto, la estructura (JSON) y las imágenes
    Analizar(Analizar),
    /// Exporta a Word, Excel o PDF un documento ya analizado, también si has corregido su JSON
    Exportar(exportar::Exportar),
    /// Escribe cada página en Word de todas las formas posibles, para entrenar el modelo que elige
    #[command(hide = true)]
    Variantes {
        json: PathBuf,
        pdf: PathBuf,
        salida: PathBuf,
    },
    /// Guarda lo que se pregunta a los modelos de los formularios, para entrenarlos
    #[command(hide = true)]
    Ejemplos {
        /// Un PDF o las entradas que se guardaron la vez anterior, que ahorran el OCR
        origen: PathBuf,
        salida: PathBuf,
        #[arg(long, default_value_t = 1)]
        hilos: usize,
    },
    /// Aprende de un JSON corregido comparándolo con el original
    Aprender {
        original: PathBuf,
        corregido: PathBuf,
        #[arg(long)]
        perfil: Option<PathBuf>,
    },
    /// Crea una plantilla con las zonas de un documento de muestra de las que se sacarán datos
    Plantilla(campos::Crear),
    /// Saca los datos de uno o varios documentos iguales a la muestra de una plantilla
    Extraer(campos::Extraer),
}

#[derive(Args)]
struct Analizar {
    /// PDF, imagen (JPG, PNG, TIFF, BMP, GIF, WebP) o PostScript (PS, EPS)
    pdf: PathBuf,
    /// Carpeta de salida [por defecto: el nombre del documento, en la carpeta actual]
    #[arg(short, long)]
    salida: Option<PathBuf>,
    /// Páginas, por ejemplo 1,3,5-8 [por defecto: todas]
    #[arg(short, long, value_parser = leer_paginas)]
    paginas: Option<Paginas>,
    #[arg(long, value_enum, default_value_t = NivelConsumo::Normal)]
    consumo: NivelConsumo,
    /// Hilos de CPU [por defecto: la mitad, hasta 4]
    #[arg(long)]
    hilos: Option<usize>,
    /// Lee la imagen aunque el documento ya tenga texto
    #[arg(long)]
    forzar_ocr: bool,
    #[arg(long)]
    contrasena: Option<String>,
    /// Exporta además a estos formatos, separados por comas
    #[arg(long, value_enum, value_delimiter = ',')]
    exportar: Vec<exportar::Formato>,
    /// Archivo con lo aprendido
    #[arg(long)]
    perfil: Option<PathBuf>,
    /// No usa ni guarda lo aprendido de tus correcciones
    #[arg(long, conflicts_with = "perfil")]
    sin_perfil: bool,
    /// Deja el texto tal como lo lee el OCR
    #[arg(long, conflicts_with = "perfil")]
    sin_corregir: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum NivelConsumo {
    /// Sin modelo de estructura
    Minimo,
    /// Modelo de estructura pequeño
    Ligero,
    /// Modelo de estructura más fiable
    Normal,
}

#[derive(Clone)]
struct Paginas(Vec<u32>);

fn leer_paginas(texto: &str) -> Result<Paginas, String> {
    let numero = |t: &str| t.trim().parse::<u32>().ok().filter(|n| *n > 0).ok_or(format!("«{t}» no es una página"));
    let mut paginas = Vec::new();
    for parte in texto.split(',') {
        match parte.split_once('-') {
            Some((a, b)) => {
                let (a, b) = (numero(a)?, numero(b)?);
                if a > b {
                    return Err(format!("el rango {parte} está al revés"));
                }
                paginas.extend(a..=b);
            }
            None => paginas.push(numero(parte)?),
        }
    }
    paginas.sort_unstable();
    paginas.dedup();
    Ok(Paginas(paginas))
}

fn perfil_por_defecto() -> Resultado<PathBuf> {
    Ok(rutas::perfil().ok_or("no se encuentra la carpeta de datos del usuario; usa --perfil")?)
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let runtime = cli.runtime.unwrap_or_else(rutas::runtime);
    let resultado = match cli.orden {
        Orden::Preparar { sistema } => preparar::preparar(&runtime, sistema),
        Orden::Analizar(a) => analizar(runtime, a),
        Orden::Exportar(e) => exportar::exportar(&runtime, e),
        Orden::Variantes { json, pdf, salida } => exportar::variantes(&runtime, &json, &pdf, &salida),
        Orden::Ejemplos { origen, salida, hilos } => ejemplos(&runtime, &origen, &salida, hilos),
        Orden::Aprender { original, corregido, perfil } => aprender(&original, &corregido, perfil),
        Orden::Plantilla(c) => campos::crear(runtime, c),
        Orden::Extraer(e) => campos::extraer(runtime, e),
    };
    match resultado {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Escribe en `salida` los ejemplos y, junto a ellos, las entradas de las que salen.
fn ejemplos(runtime: &Path, origen: &Path, salida: &Path, hilos: usize) -> Resultado {
    let entradas: Vec<EntradaPagina> = if origen.extension().is_some_and(|e| e == "pdf") {
        let config = Config { hilos, ..Config::en(runtime) };
        let entradas = Nucleo::nuevo(config)?.entradas(origen, &Opciones::default())?;
        std::fs::write(salida.with_extension("entradas"), serde_json::to_vec(&entradas)?)?;
        entradas
    } else {
        serde_json::from_slice(&std::fs::read(origen)?)?
    };
    let ejemplos: Vec<_> = entradas.into_iter().map(ce_estructura::ejemplos).collect();
    Ok(std::fs::write(salida, serde_json::to_vec(&ejemplos)?)?)
}

fn analizar(runtime: PathBuf, a: Analizar) -> Resultado {
    let mut config = Config::en(&runtime);
    config.consumo = match a.consumo {
        NivelConsumo::Minimo => Consumo::Minimo,
        NivelConsumo::Ligero => Consumo::Ligero,
        NivelConsumo::Normal => Consumo::Normal,
    };
    config.hilos = a.hilos.unwrap_or(config.hilos);
    config.corregir = !a.sin_corregir;
    config.perfil = match (a.sin_perfil || a.sin_corregir, a.perfil) {
        (true, _) => None,
        (false, Some(p)) => Some(p),
        (false, None) => Some(perfil_por_defecto()?),
    };
    let nombre = a.pdf.file_stem().ok_or("el documento no tiene nombre")?;
    let salida = a.salida.unwrap_or_else(|| nombre.into());
    let opciones = Opciones {
        paginas: a.paginas.map(|p| p.0).unwrap_or_default(),
        contrasena: a.contrasena.clone(),
        forzar_ocr: a.forzar_ocr,
        carpeta_imagenes: Some(salida.clone()),
    };
    let doc = Nucleo::nuevo(config)?.analizar_con_avance(&a.pdf, &opciones, |hechas, total| {
        eprint!("\rPáginas: {hechas}/{total}");
        true
    })?;
    eprintln!();
    doc.guardar(salida.join("documento.json"))?;
    std::fs::write(salida.join("texto.txt"), doc.texto())?;
    resumir(&doc);
    if !a.exportar.is_empty() {
        let base = salida.join(a.pdf.file_stem().unwrap_or_default());
        exportar::escribir(&runtime, &doc, &a.pdf, a.contrasena, &a.exportar, &base, false)?;
    }
    println!("Guardado en {}", salida.display());
    Ok(())
}

fn resumir(doc: &Documento) {
    for p in &doc.paginas {
        if let Some(e) = &p.error {
            println!("Página {}: no se pudo analizar ({e})", p.numero);
            continue;
        }
        let cuenta = |t: TipoBloque| p.bloques.iter().filter(|b| b.tipo == t).count();
        let firmas = p.controles.iter().filter(|c| c.tipo == TipoControl::Firma).count();
        println!(
            "Página {}: texto {:?}, {} bloques, {} títulos, {} tablas, {} imágenes, {} firmas, {} columnas",
            p.numero, p.origen, p.bloques.len(), cuenta(TipoBloque::Titulo), cuenta(TipoBloque::Tabla),
            cuenta(TipoBloque::Imagen), firmas, p.columnas
        );
    }
}

fn aprender(original: &Path, corregido: &Path, perfil: Option<PathBuf>) -> Resultado {
    let ruta = perfil.map_or_else(perfil_por_defecto, Ok)?;
    let mut perfil = Perfil::cargar(&ruta)?;
    let r = perfil.aprender(&Documento::cargar(original)?, &Documento::cargar(corregido)?);
    perfil.guardar(&ruta)?;
    println!("Aprendido: {} palabras y {} tipos de bloque.", r.palabras, r.tipos);
    println!("En total: {}.", perfil.resumen());
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn rangos_de_paginas() {
        assert_eq!(leer_paginas("5-7,1, 6").unwrap().0, [1, 5, 6, 7]);
        for malo in ["", "0", "a", "3-1", "2-"] {
            assert!(leer_paginas(malo).is_err(), "{malo}");
        }
    }

    #[test]
    fn argumentos_validos() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }
}
