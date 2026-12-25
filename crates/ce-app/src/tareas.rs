//! Hilo que hace el trabajo largo: reconocer, releer zonas, aprender y exportar.
//!
//! Hace una cosa cada vez, a propósito: así nunca gasta más CPU que la configurada.

use ce_campos::{Plantilla, Registro};
use ce_modelo::{Bloque, Documento, Enderezado, Pagina, Rect, TipoBloque};
use ce_nucleo::{Aprendido, Config, ErrorNucleo, Nucleo, Opciones, PaginaPreparada};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

/// El PDF con el que se trabaja.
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
    pub tipo: TipoBloque,
    /// Bloque que se sustituye. Vacío si es nuevo.
    pub bloque: Option<String>,
}

pub enum Tarea {
    Configurar(Config),
    Reconocer { apertura: u64, origen: Origen, paginas: Vec<u32> },
    LeerZona { apertura: u64, origen: Origen, zona: Zona },
    /// Saca los campos y vuelve a mirar en la imagen los vacíos y los dudosos.
    Campos { apertura: u64, turno: u64, origen: Origen, datos: Box<(Documento, Plantilla)> },
    Aprender(Box<(Documento, Documento)>),
}

pub enum Aviso {
    EnPagina { apertura: u64, numero: u32, hechas: usize, total: usize },
    Pagina { apertura: u64, pagina: Box<Pagina> },
    ReconocidoTodo { apertura: u64, cancelado: bool },
    Zona { apertura: u64, zona: Zona, bloque: Box<Bloque> },
    Campos { apertura: u64, turno: u64, registro: Box<Registro> },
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

struct Taller {
    config: Config,
    nucleo: Option<Nucleo>,
    /// Última página de la que se leyó una zona, por si la siguiente es de la misma.
    preparada: Option<(Origen, u32, Enderezado, PaginaPreparada)>,
    cancelar: Arc<AtomicBool>,
    avisar: Box<dyn Fn(Aviso) + Send>,
    receptor: Receiver<Tarea>,
    /// Lo que llegó durante un trabajo largo y puede esperar.
    cola: VecDeque<Tarea>,
}

impl Taller {
    fn trabajar(mut self) {
        while let Some(tarea) = self.cola.pop_front().or_else(|| self.receptor.recv().ok()) {
            self.hacer(tarea);
        }
    }

    /// Lee las zonas que se hayan pedido durante un trabajo largo, para no hacer esperar a quien corrige.
    fn atender_zonas(&mut self) {
        while let Ok(t) = self.receptor.try_recv() {
            if matches!(t, Tarea::LeerZona { .. }) { self.hacer(t) } else { self.cola.push_back(t) }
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
                Tarea::LeerZona { apertura, origen, zona } => self.leer_zona(&origen, &zona).map(|bloque| {
                    (self.avisar)(Aviso::Zona { apertura, zona, bloque: Box::new(bloque) });
                }),
                Tarea::Campos { apertura, turno, origen, datos } => self.nucleo().map(|_| {
                    let registro = self.sacar_campos(&origen, &datos.0, &datos.1);
                    (self.avisar)(Aviso::Campos { apertura, turno, registro: Box::new(registro) });
                }),
                Tarea::Aprender(par) => self.nucleo().and_then(|n| n.aprender(&par.0, &par.1)).map(|a| {
                    (self.avisar)(Aviso::Aprendido(a));
                }),
            };
            if let Err(e) = resultado {
                (self.avisar)(Aviso::Error(e.to_string()));
            }
    }

    fn nucleo(&mut self) -> Result<&Nucleo, ErrorNucleo> {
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

    fn sacar_campos(&mut self, origen: &Origen, doc: &Documento, plantilla: &Plantilla) -> Registro {
        plantilla.extraer_con(doc, &mut |p, caja| {
            let zona = Zona { pagina: p.numero, giro: p.enderezado, caja, tipo: TipoBloque::Parrafo, bloque: None };
            Some(self.leer_zona(origen, &zona).ok()?.lineas)
        })
    }

    fn leer_zona(&mut self, origen: &Origen, zona: &Zona) -> Result<Bloque, ErrorNucleo> {
        let lista = self
            .preparada
            .as_ref()
            .is_some_and(|(o, n, g, _)| o == origen && *n == zona.pagina && *g == zona.giro);
        if !lista {
            self.preparada = None;
            let p = self.nucleo()?.preparar_pagina(&origen.ruta, zona.pagina, zona.giro, &origen.opciones(vec![]))?;
            self.preparada = Some((origen.clone(), zona.pagina, zona.giro, p));
        }
        self.nucleo()?;
        let (Some(nucleo), Some((.., pagina))) = (&self.nucleo, &self.preparada) else { unreachable!("se acaban de crear") };
        nucleo.leer_zona(pagina, zona.caja, zona.tipo)
    }
}
