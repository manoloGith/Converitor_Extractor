//! Analiza páginas sueltas para medir la estructura, sin repetir los modelos.
//!
//! ```text
//! cargo run --release -p ce-nucleo --example estructura -- LISTA CARPETA_PDF SALIDA [HILOS] [rasgos]
//! ```
//!
//! `LISTA` tiene un `archivo.pdf página` por renglón. Por cada uno se guarda en
//! `SALIDA` un `archivo-página.json`. Lo que leen los modelos queda en
//! `SALIDA/modelos`: si solo cambia la geometría, repetir la medida cuesta segundos.
//!
//! Con `rasgos` guarda, en lugar del análisis, lo que mira la IA de los títulos en
//! cada bloque, para entrenarla con `herramientas/entrenar/titulos.py`.

use ce_nucleo::estructura::{DetectorDocLayout, DetectorZonas, TipoZona, Zona, nombres_de_rasgos, rasgos_de_titulo};
use ce_nucleo::modelo::{Linea, Rect};
use ce_nucleo::ocr::{self, ErrorOcr, MotorOcr, MotorPaddle};
use ce_nucleo::{Config, Nucleo, Opciones};
use image::RgbImage;
use serde::{Serialize, de::DeserializeOwned};
use std::error::Error;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

/// Resultados ya calculados y los modelos, que solo se cargan si falta alguno.
struct Guardados {
    modelos: PathBuf,
    carpeta: PathBuf,
    motor: OnceLock<MotorPaddle>,
    detector: OnceLock<DetectorDocLayout>,
}

impl Guardados {
    fn recordar<T: Serialize + DeserializeOwned>(
        &self,
        imagen: &RgbImage,
        que: &str,
        calcular: impl FnOnce() -> Result<T, ErrorOcr>,
    ) -> Result<T, ErrorOcr> {
        let mut h = DefaultHasher::new();
        (imagen.dimensions(), imagen.as_raw()).hash(&mut h);
        let ruta = self.carpeta.join(format!("{:016x}.{que}.json", h.finish()));
        if let Some(v) = std::fs::read(&ruta).ok().and_then(|t| serde_json::from_slice(&t).ok()) {
            return Ok(v);
        }
        let v = calcular()?;
        let texto = serde_json::to_vec(&v).map_err(ocr::error_modelo)?;
        std::fs::write(ruta, texto).map_err(ocr::error_modelo)?;
        Ok(v)
    }

    fn motor(&self) -> &MotorPaddle {
        self.motor.get_or_init(|| MotorPaddle::nuevo(&self.modelos, 1, false).expect("modelos de OCR"))
    }
}

struct Guardado(Arc<Guardados>);

impl MotorOcr for Guardado {
    fn reconocer(&self, imagen: &RgbImage) -> Result<Vec<Linea>, ErrorOcr> {
        self.0.recordar(imagen, "ocr", || self.0.motor().reconocer(imagen))
    }

    fn cuartos_para_enderezar(&self, imagen: &RgbImage) -> Result<u8, ErrorOcr> {
        self.0.recordar(imagen, "giro", || self.0.motor().cuartos_para_enderezar(imagen))
    }
}

const TIPOS: [TipoZona; 12] = [
    TipoZona::TituloPrincipal,
    TipoZona::Titulo,
    TipoZona::Texto,
    TipoZona::Tabla,
    TipoZona::Imagen,
    TipoZona::Leyenda,
    TipoZona::Encabezado,
    TipoZona::Pie,
    TipoZona::NumeroPagina,
    TipoZona::NotaPie,
    TipoZona::Formula,
    TipoZona::Sello,
];

impl DetectorZonas for Guardado {
    fn detectar(&self, imagen: &RgbImage) -> Result<Vec<Zona>, ErrorOcr> {
        let zonas: Vec<(usize, Rect, f32)> = self.0.recordar(imagen, "zonas", || {
            let detector = self.0.detector.get_or_init(|| DetectorDocLayout::preciso(&self.0.modelos, 1).expect("modelo de estructura"));
            let numero = |t: TipoZona| TIPOS.iter().position(|&u| u == t).unwrap_or_default();
            Ok(detector.detectar(imagen)?.into_iter().map(|z| (numero(z.tipo), z.caja, z.confianza)).collect())
        })?;
        Ok(zonas.into_iter().map(|(t, caja, confianza)| Zona { tipo: TIPOS[t], caja, confianza }).collect())
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [lista, pdfs, salida, resto @ ..] = args.as_slice() else {
        return Err("uso: estructura LISTA CARPETA_PDF SALIDA [HILOS] [rasgos]".into());
    };
    let hilos: usize = resto.first().map_or(Ok(4), |h| h.parse())?;
    let rasgos = resto.get(1).is_some_and(|r| r == "rasgos");
    let (pdfs, salida) = (Path::new(pdfs), Path::new(salida));
    std::fs::create_dir_all(salida.join("modelos"))?;
    let mut paginas: Vec<(String, u32)> = Vec::new();
    for renglon in std::fs::read_to_string(lista)?.lines() {
        let (archivo, pagina) = renglon.split_once(' ').ok_or("cada renglón es «archivo.pdf página»")?;
        paginas.push((archivo.into(), pagina.trim().parse()?));
    }

    let runtime = ce_nucleo::rutas::runtime();
    ocr::iniciar(&runtime)?;
    let guardados = Arc::new(Guardados {
        modelos: runtime.join("modelos"),
        carpeta: salida.join("modelos"),
        motor: OnceLock::new(),
        detector: OnceLock::new(),
    });
    // Se entrena con los títulos tal como salen del detector, sin repasar.
    let config = Config { corregir: !rasgos, ..Config::en(&runtime) };
    let nucleo =
        Nucleo::nuevo(config)?.con_motor(Guardado(guardados.clone())).con_detector(Guardado(guardados));
    let siguiente = AtomicUsize::new(0);
    let analizar = |archivo: &str, pagina: u32| -> Result<(), Box<dyn Error>> {
        let opciones = Opciones { paginas: vec![pagina], forzar_ocr: true, ..Opciones::default() };
        let doc = nucleo.analizar(pdfs.join(archivo), &opciones)?;
        let nombre = format!("{}-{pagina}", archivo.trim_end_matches(".pdf"));
        if !rasgos {
            return Ok(std::fs::write(salida.join(nombre + ".json"), serde_json::to_vec(&doc)?)?);
        }
        let p = &doc.paginas[0];
        let dibujada = nucleo.preparar_pagina(pdfs.join(archivo), pagina, p.enderezado, &opciones)?;
        let bloques: Vec<_> = rasgos_de_titulo(&p.bloques, &dibujada.imagen, dibujada.escala)
            .into_iter()
            .map(|(i, valores)| {
                let centros: Vec<_> = p.bloques[i].palabras().map(|p| p.caja.centro()).collect();
                (p.bloques[i].tipo, centros, valores)
            })
            .collect();
        Ok(std::fs::write(salida.join(nombre + ".rasgos.json"), serde_json::to_vec(&(nombres_de_rasgos(), bloques))?)?)
    };
    std::thread::scope(|s| {
        for _ in 0..hilos {
            s.spawn(|| {
                while let Some((archivo, pagina)) = paginas.get(siguiente.fetch_add(1, Ordering::Relaxed)) {
                    if let Err(e) = analizar(archivo, *pagina) {
                        eprintln!("{archivo} {pagina}: {e}");
                    }
                }
            });
        }
    });
    Ok(())
}
