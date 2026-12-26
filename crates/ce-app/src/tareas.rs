//! Hilo que hace el trabajo largo: reconocer, releer zonas, aprender y exportar.
//!
//! Hace una cosa cada vez, a propósito: así nunca gasta más CPU que la configurada.

use ce_campos::{Plantilla, Registro};
use crate::exportar::{Formato, Lote, exportar};
use ce_modelo::{Documento, Enderezado, Linea, Pagina, Rect, Tabla, TipoBloque};
use ce_nucleo::{Aprendido, ClaseZona, Config, ErrorNucleo, Nucleo, Opciones, PaginaPreparada, ZonaLeida};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

/// Tiempo sin trabajo tras el que se libera la memoria de los modelos.
const REPOSO: Duration = Duration::from_secs(60);

/// El documento con el que se trabaja: un PDF, una imagen o un PostScript.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Origen {
    pub ruta: PathBuf,
    pub contrasena: Option<String>,
    pub forzar_ocr: bool,
}

impl Origen {
    pub fn opciones(&self, paginas: Vec<u32>) -> Opciones {
        Opciones { paginas, contrasena: self.contrasena.clone(), forzar_ocr: self.forzar_ocr, carpeta_imagenes: None }
    }
}

/// Zona que hay que leer.
#[derive(Debug, Clone)]
pub struct Zona {
    pub pagina: u32,
    pub giro: Enderezado,
    pub caja: Rect,
    pub clase: ClaseZona,
    /// Bloque que se sustituye. Vacío si es nuevo.
    pub bloque: Option<String>,
}

/// Tabla de la que hay que leer algo.
#[derive(Debug, Clone)]
pub struct SitioTabla {
    pub apertura: u64,
    pub origen: Origen,
    pub pagina: u32,
    pub giro: Enderezado,
    pub bloque: String,
}

pub enum Tarea {
    Configurar(Config),
    Reconocer { apertura: u64, origen: Origen, paginas: Vec<u32> },
    LeerZona { apertura: u64, origen: Origen, zona: Zona },
    /// Lee unas celdas sueltas, que una línea nueva acaba de dividir.
    LeerCeldas { sitio: SitioTabla, cajas: Vec<Rect> },
    /// Lee una tabla entera sin cambiar sus líneas.
    LeerTabla { sitio: SitioTabla, caja: Rect, tabla: Box<Tabla> },
    /// Saca los campos y vuelve a mirar en la imagen los vacíos y los dudosos.
    Campos { apertura: u64, turno: u64, origen: Origen, datos: Box<(Documento, Plantilla)> },
    Exportar { origen: Origen, doc: Box<Documento>, destino: PathBuf, formato: Formato, resaltar: bool },
    Lote(Box<Lote>),
    Aprender(Box<(Documento, Documento)>),
}

pub enum Aviso {
    EnPagina { apertura: u64, numero: u32, hechas: usize, total: usize },
    Pagina { apertura: u64, pagina: Box<Pagina> },
    ReconocidoTodo { apertura: u64, cancelado: bool },
    Zona { apertura: u64, zona: Zona, leida: Box<ZonaLeida> },
    Celdas { sitio: SitioTabla, leidas: Vec<(Rect, Vec<Linea>)> },
    TablaLeida { sitio: SitioTabla, tabla: Box<Tabla> },
    Campos { apertura: u64, turno: u64, registro: Box<Registro> },
    /// Con los avisos de la exportación, o el motivo del fallo.
    Exportado { destino: PathBuf, hecho: Result<Vec<String>, String> },
    EnLote { fila: usize, estado: i32, detalle: String },
    LoteTerminado(String),
    Aprendido(Aprendido),
    Error(String),
}

pub struct Obrero {
    pub enviar: Sender<Tarea>,
    pub cancelar: Arc<AtomicBool>,
    hilo: JoinHandle<()>,
}

impl Obrero {
    /// Detiene lo que esté a medias, hace lo que quede en cola y termina.
    pub fn terminar(self) {
        self.cancelar.store(true, Ordering::Relaxed);
        drop(self.enviar);
        let _ = self.hilo.join();
    }
}

/// En Linux, lo liberado se queda en el proceso si no se pide que vuelva al sistema.
fn devolver_memoria() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn malloc_trim(margen: usize) -> i32;
        }
        // SAFETY: es una función de glibc sin condiciones de uso.
        unsafe { malloc_trim(0) };
    }
}

pub fn arrancar(config: Config, avisar: impl Fn(Aviso) + Send + 'static) -> Obrero {
    let (enviar, receptor) = channel();
    let cancelar = Arc::new(AtomicBool::new(false));
    let taller = Taller { config, nucleo: None, preparada: None, cancelar: cancelar.clone(), avisar: Box::new(avisar), receptor, cola: VecDeque::new() };
    let hilo = std::thread::Builder::new()
        .name("trabajo".into())
        .spawn(move || taller.trabajar())
        .expect("el sistema permite crear hilos");
    Obrero { enviar, cancelar, hilo }
}

pub struct Taller {
    config: Config,
    nucleo: Option<Nucleo>,
    /// Última página de la que se leyó una zona, por si la siguiente es de la misma.
    preparada: Option<(Origen, u32, Enderezado, PaginaPreparada)>,
    pub cancelar: Arc<AtomicBool>,
    pub avisar: Box<dyn Fn(Aviso) + Send>,
    receptor: Receiver<Tarea>,
    /// Lo que llegó durante un trabajo largo y puede esperar.
    cola: VecDeque<Tarea>,
}

impl Taller {
    fn trabajar(mut self) {
        loop {
            if let Some(tarea) = self.cola.pop_front() {
                self.hacer(tarea);
                continue;
            }
            match self.receptor.recv_timeout(REPOSO) {
                Ok(tarea) => self.hacer(tarea),
                // Sin nada que hacer se sueltan los modelos, que ocupan casi toda la memoria.
                Err(RecvTimeoutError::Timeout) if self.nucleo.is_some() => {
                    (self.nucleo, self.preparada) = (None, None);
                    devolver_memoria();
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    }

    /// Lee las zonas que se hayan pedido durante un trabajo largo, para no hacer esperar a quien corrige.
    fn atender_zonas(&mut self) {
        while let Ok(t) = self.receptor.try_recv() {
            if matches!(t, Tarea::LeerZona { .. } | Tarea::LeerCeldas { .. } | Tarea::LeerTabla { .. }) { self.hacer(t) } else { self.cola.push_back(t) }
        }
    }

    fn hacer(&mut self, tarea: Tarea) {
            let resultado = match tarea {
                Tarea::Configurar(config) => {
                    // Se vuelve a crear cuando haga falta, con los modelos nuevos.
                    (self.config, self.nucleo, self.preparada) = (config, None, None);
                    Ok(())
                }
                Tarea::Reconocer { apertura, origen, paginas } => self.reconocer(apertura, &origen, &paginas),
                Tarea::LeerZona { apertura, origen, zona } => self.leer_zona(&origen, &zona).map(|leida| {
                    (self.avisar)(Aviso::Zona { apertura, zona, leida: Box::new(leida) });
                }),
                Tarea::LeerCeldas { sitio, cajas } => self
                    .preparar(&sitio.origen, sitio.pagina, sitio.giro)
                    .and_then(|(n, p)| n.leer_celdas(p, &cajas))
                    .map(|l| (self.avisar)(Aviso::Celdas { sitio, leidas: cajas.into_iter().zip(l).collect() })),
                Tarea::LeerTabla { sitio, caja, tabla } => self
                    .preparar(&sitio.origen, sitio.pagina, sitio.giro)
                    .and_then(|(n, p)| n.releer_tabla(p, caja, &tabla))
                    .map(|t| (self.avisar)(Aviso::TablaLeida { sitio, tabla: Box::new(t) })),
                Tarea::Campos { apertura, turno, origen, datos } => {
                    let (doc, plantilla) = *datos;
                    let registro = plantilla.extraer_con(&doc, &mut |p, caja| self.releer(&origen, p, caja));
                    (self.avisar)(Aviso::Campos { apertura, turno, registro: Box::new(registro) });
                    Ok(())
                }
                Tarea::Exportar { origen, doc, destino, formato, resaltar } => {
                    let hecho = exportar(&origen, &doc, &destino, formato, resaltar);
                    (self.avisar)(Aviso::Exportado { destino, hecho });
                    Ok(())
                }
                Tarea::Lote(lote) => {
                    self.convertir(*lote);
                    Ok(())
                }
                Tarea::Aprender(par) => self.nucleo().and_then(|n| n.aprender(&par.0, &par.1)).map(|a| {
                    (self.avisar)(Aviso::Aprendido(a));
                }),
            };
            if let Err(e) = resultado {
                (self.avisar)(Aviso::Error(e.to_string()));
            }
    }

    pub fn nucleo(&mut self) -> Result<&Nucleo, ErrorNucleo> {
        if self.nucleo.is_none() {
            self.nucleo = Some(Nucleo::nuevo(self.config.clone())?);
        }
        Ok(self.nucleo.as_ref().expect("se acaba de crear"))
    }

    fn reconocer(&mut self, apertura: u64, origen: &Origen, paginas: &[u32]) -> Result<(), ErrorNucleo> {
        // De una en una: cada página se puede ver y corregir en cuanto está, y al
        // detener no se pierde lo hecho.
        for (hechas, &numero) in paginas.iter().enumerate() {
            self.atender_zonas();
            if self.cancelar.load(Ordering::Relaxed) {
                break;
            }
            (self.avisar)(Aviso::EnPagina { apertura, numero, hechas, total: paginas.len() });
            let doc = self.nucleo()?.analizar(&origen.ruta, &origen.opciones(vec![numero]))?;
            for pagina in doc.paginas {
                (self.avisar)(Aviso::Pagina { apertura, pagina: Box::new(pagina) });
            }
        }
        let cancelado = self.cancelar.swap(false, Ordering::Relaxed);
        (self.avisar)(Aviso::ReconocidoTodo { apertura, cancelado });
        Ok(())
    }

    /// Vuelve a mirar una zona en la imagen, para los campos vacíos o dudosos.
    pub fn releer(&mut self, origen: &Origen, p: &Pagina, caja: Rect) -> Option<Vec<Linea>> {
        let (nucleo, pagina) = self.preparar(origen, p.numero, p.enderezado).ok()?;
        Some(nucleo.leer_zona(pagina, caja, TipoBloque::Parrafo).ok()?.lineas)
    }

    fn leer_zona(&mut self, origen: &Origen, zona: &Zona) -> Result<ZonaLeida, ErrorNucleo> {
        let (nucleo, pagina) = self.preparar(origen, zona.pagina, zona.giro)?;
        nucleo.leer_zona_como(pagina, zona.caja, zona.clase)
    }

    /// Dibuja la página, si no es la última que se dibujó.
    fn preparar(&mut self, origen: &Origen, numero: u32, giro: Enderezado) -> Result<(&Nucleo, &PaginaPreparada), ErrorNucleo> {
        let lista = self.preparada.as_ref().is_some_and(|(o, n, g, _)| o == origen && *n == numero && *g == giro);
        if !lista {
            self.preparada = None;
            let p = self.nucleo()?.preparar_pagina(&origen.ruta, numero, giro, &origen.opciones(vec![]))?;
            self.preparada = Some((origen.clone(), numero, giro, p));
        }
        self.nucleo()?;
        let (Some(nucleo), Some((.., pagina))) = (&self.nucleo, &self.preparada) else { unreachable!("se acaban de crear") };
        Ok((nucleo, pagina))
    }
}
