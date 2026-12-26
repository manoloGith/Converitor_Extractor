//! Une la ventana con el documento y con los hilos de trabajo.
//!
//! Todo ocurre en el hilo de la interfaz. Los otros hilos avisan con
//! `invoke_from_event_loop` y nunca tocan nada de aquí.

use crate::ajustes::Guardados;
use crate::campos::{self, Campos};
use crate::exportar::{self, EnMarcha};
use crate::lienzo::{Escena, Hecho, Lienzo};
use crate::tabla::{self, GestoTabla};
use crate::tareas::{self, Aviso, Obrero, Origen, SitioTabla, Tarea, Zona};
use crate::visor::{self, Peticion, Vista};
use crate::vista::{self, Eleccion, TIPOS, modelo, plural};
use crate::{Ajustes, BloqueVista, Dialogo, Duda, Marco, Miniatura, Programa, Ventana};
use ce_aprendizaje::Perfil;
use ce_campos::Campo;
use ce_edicion::{CambioTabla, Editor, Sitio};
use ce_modelo::{Documento, Enderezado, Pagina, Rect, TipoBloque, VERSION_FORMATO};
use ce_nucleo::pdf::{ErrorPdf, entrada};
use ce_nucleo::{ClaseZona, ZonaLeida, rutas};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;

const EXTENSION: &str = "converitor";
/// Píxeles lógicos por punto al 100 %.
const TAMANO_REAL: f32 = 96.0 / 72.0;

#[derive(Clone, Copy, PartialEq)]
enum Ajuste {
    Pagina,
    Ancho,
    Libre,
}

/// Lo que se quería hacer cuando se preguntó por los cambios sin guardar.
#[derive(Clone)]
enum Siguiente {
    Abrir(PathBuf),
    Salir,
}

/// Acción que espera un «Seguir».
pub enum Confirmacion {
    ReconocerPagina,
    BorrarPlantilla,
    CambiarPlantilla(Option<usize>),
}

/// Archivo de proyecto: lo reconocido y corregido, para seguir otro día.
#[derive(Serialize, Deserialize)]
struct Proyecto {
    version: u32,
    pdf: PathBuf,
    editor: Editor,
    #[serde(default)]
    campos: Vec<Campo>,
}

pub struct App {
    ventana: slint::Weak<Ventana>,
    pub ajustes: Guardados,
    visor: Sender<Peticion>,
    pub obrero: Obrero,
    /// Cambia con cada documento abierto: descarta los avisos del anterior.
    pub apertura: u64,
    pub origen: Origen,
    proyecto: Option<PathBuf>,
    /// Trabajo de un proyecto que espera a que se abra su documento.
    por_cargar: Option<(Editor, Vec<Campo>)>,
    pub sin_guardar: bool,
    abierto: bool,
    tamanos: Vec<(f32, f32)>,
    pub editor: Editor,
    pub pagina: u32,
    en_curso: Option<u32>,
    pub ocupado: bool,
    miniaturas: Rc<VecModel<Miniatura>>,
    bloques: Rc<VecModel<BloqueVista>>,
    pub escala: f32,
    ajuste: Ajuste,
    pub eleccion: Eleccion,
    lienzo: Lienzo,
    pub gesto_tabla: Option<GestoTabla>,
    /// Zona dibujada de la que aún no se ha dicho qué es.
    marcada: Option<Rect>,
    /// Texto que se está escribiendo y aún no ha pasado al documento.
    pendiente: Option<(u32, String, Option<usize>, String)>,
    repaso: Option<(Perfil, usize, i32)>,
    siguiente: Option<Siguiente>,
    confirmacion: Option<Confirmacion>,
    pub campos: Campos,
    pub lote: EnMarcha,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Usa la aplicación desde un aviso o desde la ventana.
///
/// Si ya está en uso (un aviso que llega a mitad de otro), se deja para después.
pub fn con_app(f: impl FnOnce(&mut App) + 'static) {
    APP.with(|a| match a.try_borrow_mut() {
        Ok(mut a) => {
            if let Some(a) = a.as_mut() {
                f(a);
            }
        }
        Err(_) => slint::Timer::single_shot(std::time::Duration::ZERO, move || con_app(f)),
    });
}

fn documento_vacio(ruta: &Path) -> Documento {
    Documento {
        version_formato: VERSION_FORMATO,
        archivo: ruta.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        idioma: "es".into(),
        paginas: Vec::new(),
    }
}

pub fn preparar(ventana: &Ventana) {
    let ajustes = Guardados::cargar();
    let visor = visor::arrancar(|v| {
        let _ = slint::invoke_from_event_loop(move || con_app(move |a| a.recibir_vista(v)));
    });
    let obrero = tareas::arrancar(ajustes.config(), |v| {
        let _ = slint::invoke_from_event_loop(move || con_app(move |a| a.recibir_aviso(v)));
    });
    let miniaturas = Rc::new(VecModel::default());
    let bloques = Rc::new(VecModel::default());
    let p = ventana.global::<Programa>();
    p.set_paginas(ModelRc::from(miniaturas.clone()));
    p.set_bloques(ModelRc::from(bloques.clone()));
    p.set_version(env!("CARGO_PKG_VERSION").into());
    p.set_carpeta_datos(rutas::datos().unwrap_or_default().display().to_string().into());
    let mut app = App {
        ventana: ventana.as_weak(),
        visor,
        obrero,
        apertura: 0,
        origen: Origen::default(),
        proyecto: None,
        por_cargar: None,
        sin_guardar: false,
        abierto: false,
        tamanos: Vec::new(),
        editor: Editor::nuevo(documento_vacio(Path::new(""))),
        pagina: 0,
        en_curso: None,
        ocupado: false,
        miniaturas,
        bloques,
        escala: 1.0,
        ajuste: Ajuste::Ancho,
        eleccion: Eleccion::default(),
        lienzo: Lienzo::default(),
        gesto_tabla: None,
        marcada: None,
        pendiente: None,
        repaso: None,
        siguiente: None,
        confirmacion: None,
        campos: Campos::default(),
        lote: EnMarcha::default(),
        ajustes,
    };
    p.set_ancho_elegido(app.ajustes.ancho_panel.clamp(300.0, 4000.0));
    p.set_panel_visible(app.ajustes.panel_visible);
    app.mostrar_ajustes();
    app.conectar_campos();
    APP.with(|a| *a.borrow_mut() = Some(app));
    conectar(ventana);
    campos::preparar(ventana);
    tabla::preparar(ventana);
    exportar::preparar(ventana);
}

/// Al cerrar: enseña a la IA lo corregido y espera a que se guarde.
pub fn terminar() {
    if let Some(mut app) = APP.with(|a| a.borrow_mut().take()) {
        app.aprender();
        app.obrero.terminar();
    }
}

pub fn abrir_ruta(ruta: PathBuf) {
    con_app(move |a| a.pedir_abrir(ruta));
}

fn conectar(ventana: &Ventana) {
    let p = ventana.global::<Programa>();
    p.on_abrir(|| elegir_archivo());
    p.on_admite_archivo(|d| d.file_paths().is_ok_and(|mut r| r.any(admitido)));
    p.on_soltar_archivo(|d| {
        if let Some(r) = d.file_paths().ok().and_then(|mut r| r.find(|r| admitido(r)).map(Path::to_path_buf)) {
            abrir_ruta(r);
        }
    });
    p.on_abrir_con_contrasena(|c| con_app(move |a| a.abrir_con_contrasena(c.into())));
    p.on_guardar(|| con_app(|a| a.guardar(None)));
    p.on_guardar_como(|| guardar_como(None));
    p.on_cerrar_con_cambios(|r| con_app(move |a| a.cerrar_con_cambios(r == 0)));
    p.on_salir(|| con_app(|a| a.salir()));
    p.on_confirmar(|| con_app(|a| a.confirmado()));
    p.on_pedir_miniatura(|n| con_app(move |a| a.pedir_miniatura(n as u32)));
    p.on_ir_a_pagina(|n| con_app(move |a| a.ir_a_pagina(n as u32)));
    p.on_visor_cambiado(|| con_app(|a| a.reajustar()));
    p.on_acercar(|f| con_app(move |a| a.acercar(f)));
    p.on_ajustar_pagina(|| con_app(|a| a.ajustar(Ajuste::Pagina)));
    p.on_ajustar_ancho(|| con_app(|a| a.ajustar(Ajuste::Ancho)));
    p.on_reconocer_todo(|| con_app(|a| a.reconocer_todo()));
    p.on_reconocer_pagina(|| con_app(|a| a.reconocer_pagina()));
    p.on_cancelar(|| con_app(|a| a.cancelar()));
    p.on_deshacer(|| con_app(|a| a.deshacer(false)));
    p.on_rehacer(|| con_app(|a| a.deshacer(true)));

    p.on_pulsar(|x, y| con_app(move |a| a.pulsar((x, y))));
    p.on_arrastrar(|x, y| con_app(move |a| a.arrastrar((x, y))));
    p.on_soltar(|x, y| con_app(move |a| a.soltar((x, y))));
    p.on_mover(|x, y| con_app(move |a| a.mover((x, y))));

    p.on_elegir_bloque(|id| con_app(move |a| a.elegir(Some(id.to_string()).filter(|i| !i.is_empty()), None)));
    p.on_elegir_celda(|id, c| con_app(move |a| a.elegir(Some(id.into()), Some(c as usize))));
    p.on_texto_cambiado(|id, c, t| {
        con_app(move |a| a.pendiente = Some((a.pagina, id.into(), usize::try_from(c).ok(), t.into())))
    });
    p.on_volcar_texto(|| con_app(|a| a.volcar()));
    p.on_cambiar_tipo(|t| con_app(move |a| a.cambiar_tipo(t as usize)));
    p.on_cambiar_nivel(|n| con_app(move |a| a.cambiar_nivel(n as u8)));
    p.on_borrar_elegido(|| con_app(|a| a.borrar_elegido()));
    p.on_leer_como(|n| con_app(move |a| a.leer_como(n)));
    p.on_mover_orden(|n| con_app(move |a| a.mover_orden(n)));
    p.on_cambiar_tabla(|n| con_app(move |a| a.cambiar_tabla(n)));
    p.on_cambiar_panel(|n| con_app(move |a| a.cambiar_panel(n)));

    p.on_panel_ajustado(|| {
        con_app(|a| {
            a.volcar();
            a.refrescar();
        })
    });
    p.on_panel_cambiado(|| con_app(|a| a.panel_cambiado()));

    p.on_empezar_repaso(|| con_app(|a| a.empezar_repaso()));
    p.on_responder_duda(|t| con_app(move |a| a.responder_duda(&t)));
    p.on_saltar_duda(|n| con_app(move |a| a.saltar_duda(n)));

    p.on_guardar_ajustes(|| con_app(|a| a.guardar_ajustes()));
    p.on_olvidar(|| con_app(|a| a.olvidar()));

    ventana.window().on_close_requested(|| {
        let mut respuesta = slint::CloseRequestResponse::HideWindow;
        APP.with(|a| {
            if let Ok(mut a) = a.try_borrow_mut()
                && let Some(a) = a.as_mut()
            {
                a.volcar();
                if a.sin_guardar {
                    a.preguntar(Siguiente::Salir);
                    respuesta = slint::CloseRequestResponse::KeepWindowShown;
                }
            }
        });
        respuesta
    });
}

fn admitido(r: &Path) -> bool {
    entrada::admitido(r) || r.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
}

/// Diálogo de archivos del sistema. No bloquea la ventana mientras está abierto.
pub fn dialogo(preparar: impl FnOnce(&App, rfd::AsyncFileDialog) -> rfd::AsyncFileDialog + 'static, modo: Elegir, al_elegir: impl FnOnce(PathBuf) + 'static) {
    con_app(move |a| {
        let mut d = rfd::AsyncFileDialog::new();
        if let Some(c) = &a.ajustes.carpeta {
            d = d.set_directory(c);
        }
        if let Some(v) = a.ventana.upgrade() {
            d = d.set_parent(&v.window().window_handle());
        }
        let d = preparar(a, d);
        let _ = slint::spawn_local(async move {
            let elegido = match modo {
                Elegir::Abrir => d.pick_file().await,
                Elegir::Guardar => d.save_file().await,
                Elegir::Carpeta => d.pick_folder().await,
            };
            if let Some(f) = elegido {
                al_elegir(f.path().to_path_buf());
            }
        });
    });
}

#[derive(Clone, Copy)]
pub enum Elegir {
    Abrir,
    Guardar,
    Carpeta,
}

fn elegir_archivo() {
    dialogo(
        |_, d| {
            let todas: Vec<&str> = entrada::extensiones().chain([EXTENSION]).collect();
            d.set_title("Abrir")
                .add_filter("Documentos y proyectos", &todas)
                .add_filter("PDF", &["pdf"])
                .add_filter("Imágenes", entrada::EXTENSIONES_IMAGEN)
                .add_filter("PostScript", entrada::EXTENSIONES_POSTSCRIPT)
                .add_filter("Proyectos", &[EXTENSION])
        },
        Elegir::Abrir,
        abrir_ruta,
    );
}

fn guardar_como(despues: Option<Siguiente>) {
    dialogo(
        |a, d| d.set_title("Guardar proyecto").add_filter("Proyecto de Converitor", &[EXTENSION]).set_file_name(a.nombre_con(EXTENSION)),
        Elegir::Guardar,
        move |r| {
            con_app(move |a| {
                a.proyecto = Some(con_extension(r, EXTENSION));
                a.guardar(despues);
            });
        },
    );
}

/// Añade la extensión si el diálogo del sistema no la ha puesto.
pub fn con_extension(r: PathBuf, extension: &str) -> PathBuf {
    if r.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension)) {
        return r;
    }
    let mut nombre = r.into_os_string();
    nombre.push(".");
    nombre.push(extension);
    nombre.into()
}

impl App {
    pub fn con_ventana(&self, f: impl FnOnce(Programa)) {
        if let Some(v) = self.ventana.upgrade() {
            f(v.global::<Programa>());
        }
    }

    pub fn decir(&self, texto: impl Into<slint::SharedString>) {
        self.con_ventana(|p| {
            p.set_estado(texto.into());
            p.set_es_error(false);
        });
    }

    pub fn decir_error(&self, texto: impl Into<slint::SharedString>) {
        self.con_ventana(|p| {
            p.set_estado(texto.into());
            p.set_es_error(true);
        });
    }

    pub fn abrir_dialogo(&self, d: Dialogo) {
        self.con_ventana(|p| p.set_dialogo(d));
    }

    /// Nombre del documento con otra extensión, para proponerlo al guardar.
    pub fn nombre_con(&self, extension: &str) -> String {
        let nombre = self.origen.ruta.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        format!("{nombre}.{extension}")
    }

    pub fn recordar_carpeta(&mut self, ruta: &Path) {
        if let Some(c) = ruta.parent().filter(|c| !c.as_os_str().is_empty()) {
            self.ajustes.carpeta = Some(c.to_path_buf());
            let _ = self.ajustes.guardar();
        }
    }

    // ---- Abrir y guardar ----

    fn preguntar(&mut self, s: Siguiente) {
        self.siguiente = Some(s);
        self.abrir_dialogo(Dialogo::GuardarCambios);
    }

    pub fn pedir_abrir(&mut self, ruta: PathBuf) {
        if self.ocupado {
            return self.decir_error("Espera a que termine el trabajo en marcha o detenlo antes de abrir otro documento.");
        }
        self.volcar();
        if self.sin_guardar { self.preguntar(Siguiente::Abrir(ruta)) } else { self.abrir(ruta) }
    }

    fn cerrar_con_cambios(&mut self, guardar: bool) {
        let Some(s) = self.siguiente.take() else { return };
        if guardar { self.guardar(Some(s)) } else { self.seguir(s) }
    }

    fn seguir(&mut self, s: Siguiente) {
        self.sin_guardar = false;
        match s {
            Siguiente::Abrir(r) => self.abrir(r),
            Siguiente::Salir => self.salir(),
        }
    }

    fn salir(&mut self) {
        self.volcar();
        if self.sin_guardar {
            return self.preguntar(Siguiente::Salir);
        }
        let _ = slint::quit_event_loop();
    }

    fn abrir(&mut self, ruta: PathBuf) {
        self.aprender();
        self.recordar_carpeta(&ruta);
        let es_proyecto = ruta.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION));
        (self.proyecto, self.por_cargar) = (None, None);
        let pdf = if es_proyecto {
            match cargar_proyecto(&ruta) {
                Ok((pdf, editor, campos)) => {
                    (self.proyecto, self.por_cargar) = (Some(ruta), Some((editor, campos)));
                    pdf
                }
                Err(e) => return self.decir_error(e),
            }
        } else {
            ruta
        };
        self.origen = Origen { ruta: pdf, contrasena: None, forzar_ocr: self.ajustes.forzar_ocr };
        self.pedir_documento();
    }

    fn abrir_con_contrasena(&mut self, c: String) {
        self.abrir_dialogo(Dialogo::Ninguno);
        self.origen.contrasena = Some(c);
        self.pedir_documento();
    }

    fn pedir_documento(&mut self) {
        self.apertura += 1;
        self.decir("Abriendo…");
        let _ = self.visor.send(Peticion::Abrir {
            apertura: self.apertura,
            ruta: self.origen.ruta.clone(),
            contrasena: self.origen.contrasena.clone(),
        });
    }

    fn documento_abierto(&mut self, tamanos: Vec<(f32, f32)>) {
        self.tamanos = tamanos;
        self.abierto = true;
        self.pagina = 1;
        self.desmarcar();
        self.sin_guardar = false;
        self.pendiente = None;
        self.eleccion = Eleccion::default();
        let (editor, campos) = self.por_cargar.take().unwrap_or_else(|| (Editor::nuevo(documento_vacio(&self.origen.ruta)), Vec::new()));
        self.editor = editor;
        let hojas: Vec<Miniatura> = (1..=self.tamanos.len() as u32).map(|n| self.miniatura(n, Image::default(), false)).collect();
        self.miniaturas.set_vec(hojas);
        let nombre = self.origen.ruta.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.con_ventana(|p| {
            p.set_abierto(true);
            p.set_total_paginas(self.tamanos.len() as i32);
            p.set_titulo(format!("{nombre} - Converitor").into());
            p.set_imagen(Image::default());
        });
        self.nuevo_documento_campos(campos);
        self.mostrar_pagina();
        let paginas = plural(self.tamanos.len(), "página", "páginas");
        self.decir(if self.editor.documento().paginas.is_empty() {
            format!("{paginas}. Pulsa «Reconocer» para leer el documento.")
        } else {
            format!("Proyecto abierto: {paginas}.")
        });
    }

    fn guardar(&mut self, despues: Option<Siguiente>) {
        self.volcar();
        let Some(ruta) = self.proyecto.clone() else { return guardar_como(despues) };
        let proyecto = Proyecto { version: 1, pdf: self.origen.ruta.clone(), editor: self.editor.clone(), campos: self.campos_del_proyecto() };
        let resultado = serde_json::to_string(&proyecto).map_err(std::io::Error::from).and_then(|t| {
            // Se escribe aparte: un corte a mitad no estropea el proyecto anterior.
            let temporal = ruta.with_extension("parte");
            std::fs::write(&temporal, t)?;
            std::fs::rename(temporal, &ruta)
        });
        match resultado {
            Ok(()) => {
                self.sin_guardar = false;
                self.recordar_carpeta(&ruta);
                self.decir(format!("Proyecto guardado en {}", ruta.display()));
                if let Some(s) = despues {
                    self.seguir(s);
                }
            }
            Err(e) => self.decir_error(format!("No se ha podido guardar el proyecto: {e}")),
        }
    }

    // ---- Avisos de los otros hilos ----

    fn recibir_vista(&mut self, v: Vista) {
        match v {
            Vista::Abierto { apertura, tamanos } if apertura == self.apertura => self.documento_abierto(tamanos),
            Vista::NoAbierto { apertura, error } if apertura == self.apertura => {
                if matches!(error, ErrorPdf::Contrasena) {
                    let otra_vez = self.origen.contrasena.is_some();
                    self.con_ventana(|p| {
                        p.set_mensaje_dialogo(if otra_vez { "Esa contraseña no abre el documento. Prueba otra vez." } else { "Este PDF necesita una contraseña para abrirse." }.into());
                        p.set_dialogo(Dialogo::Contrasena);
                    });
                    self.decir("El PDF está protegido.");
                } else {
                    // El visor ya ha cerrado el documento anterior.
                    self.abierto = false;
                    self.con_ventana(|p| p.set_abierto(false));
                    self.decir_error(format!("No se ha podido abrir {}: {error}", self.origen.ruta.display()));
                }
            }
            Vista::Miniatura { apertura, numero, imagen } if apertura == self.apertura => {
                let m = self.miniatura(numero, vista::a_imagen(&imagen), true);
                if numero == self.pagina {
                    // Mientras llega la página grande se ve la miniatura ampliada.
                    self.con_ventana(|p| {
                        if p.get_imagen().size().width == 0 {
                            p.set_imagen(m.imagen.clone());
                        }
                    });
                }
                self.miniaturas.set_row_data(numero as usize - 1, m);
            }
            Vista::Pagina { apertura, numero, imagen } if apertura == self.apertura && numero == self.pagina => {
                self.con_ventana(|p| p.set_imagen(vista::a_imagen(&imagen)));
            }
            Vista::Recorte { apertura, imagen } if apertura == self.apertura => self.con_ventana(|p| {
                p.set_duda(Duda { imagen: vista::a_imagen(&imagen), ..p.get_duda() });
            }),
            Vista::Error { apertura, error } if apertura == self.apertura => self.decir_error(error),
            _ => {}
        }
    }

    fn recibir_aviso(&mut self, a: Aviso) {
        match a {
            Aviso::EnPagina { apertura, numero, hechas, total } if apertura == self.apertura => {
                let anterior = self.en_curso.replace(numero);
                for n in anterior.into_iter().chain([numero]) {
                    self.poner_estado(n);
                }
                self.con_ventana(|p| p.set_avance(hechas as f32 / total as f32));
                self.decir(format!("Reconociendo la página {numero} ({} de {total})…", hechas + 1));
            }
            Aviso::Pagina { apertura, pagina } if apertura == self.apertura => {
                let numero = pagina.numero;
                if self.en_curso == Some(numero) {
                    self.en_curso = None;
                }
                let girada = pagina.enderezado != Enderezado::default();
                self.editor.poner_pagina(*pagina);
                self.poner_estado(numero);
                if girada {
                    self.pedir_miniatura(numero);
                }
                if numero == self.pagina {
                    self.eleccion = Eleccion::default();
                    self.mostrar_pagina();
                } else {
                    self.refrescar();
                }
            }
            Aviso::ReconocidoTodo { apertura, cancelado } => {
                self.poner_ocupado(false);
                if apertura != self.apertura {
                    return;
                }
                if let Some(n) = self.en_curso.take() {
                    self.poner_estado(n);
                }
                self.volcar();
                self.editor.repasar(ce_nucleo::estructura::revisar_documento);
                self.refrescar();
                let dudas = self.editor.dudosas().len();
                let malas = self.editor.documento().paginas.iter().filter(|p| p.error.is_some()).count();
                let mut texto = String::from(if cancelado { "Detenido. Lo reconocido se conserva." } else { "Documento reconocido." });
                if malas > 0 {
                    texto += &format!(" {} no se ha podido leer.", plural(malas, "página", "páginas"));
                }
                if dudas > 0 {
                    texto += &format!(" Hay {} por repasar.", plural(dudas, "palabra dudosa", "palabras dudosas"));
                }
                self.decir(texto);
                self.reconocido_para_campos();
            }
            Aviso::Zona { apertura, zona, leida } if apertura == self.apertura => self.zona_leida(&zona, *leida),
            Aviso::Celdas { sitio, leidas } if sitio.apertura == self.apertura => {
                self.volcar();
                if self.editor.poner_celdas(sitio.pagina, &sitio.bloque, leidas) {
                    self.cambiado();
                }
                self.decir("Celdas leídas.");
            }
            Aviso::TablaLeida { sitio, tabla } if sitio.apertura == self.apertura => {
                self.volcar();
                if self.editor.poner_tabla(sitio.pagina, &sitio.bloque, *tabla) {
                    self.cambiado();
                    self.decir("Tabla leída otra vez con tus líneas.");
                } else {
                    self.decir("La tabla ha cambiado mientras se leía. Prueba otra vez.");
                }
            }
            Aviso::Aprendido(a) if a.palabras + a.tipos + a.zonas > 0 => self.decir(format!(
                "La IA ha aprendido de {}, {} y {}.",
                plural(a.palabras, "palabra corregida", "palabras corregidas"),
                plural(a.tipos, "cambio de tipo", "cambios de tipo"),
                plural(a.zonas, "zona marcada", "zonas marcadas")
            )),
            Aviso::Exportado { destino, hecho } => self.exportado(&destino, hecho),
            Aviso::EnLote { fila, estado, detalle } => self.en_lote(fila, estado, detalle),
            Aviso::LoteTerminado(resumen) => self.lote_terminado(resumen),
            Aviso::Campos { apertura, turno, registro } if apertura == self.apertura => self.campos_leidos(turno, *registro),
            Aviso::Error(e) => {
                self.poner_ocupado(false);
                if let Some(n) = self.en_curso.take() {
                    self.poner_estado(n);
                }
                self.decir_error(e);
            }
            _ => {}
        }
    }

    // ---- Lo que se ve ----

    /// Página reconocida que se está viendo.
    pub fn actual(&self) -> Option<&Pagina> {
        self.editor.pagina(self.pagina)
    }

    fn giro(&self, numero: u32) -> Enderezado {
        self.editor.pagina(numero).map(|p| p.enderezado).unwrap_or_default()
    }

    /// Tamaño de una página ya enderezada.
    pub fn medidas(&self, numero: u32) -> (f32, f32) {
        let (a, b) = self.tamanos.get(numero as usize - 1).copied().unwrap_or((595.0, 842.0));
        if self.giro(numero).cuartos % 2 == 1 { (b, a) } else { (a, b) }
    }

    fn estado(&self, numero: u32) -> i32 {
        if self.en_curso == Some(numero) {
            return 4;
        }
        match self.editor.pagina(numero) {
            None => 0,
            Some(p) if p.error.is_some() => 3,
            Some(_) if self.editor.editada(numero) => 2,
            Some(_) => 1,
        }
    }

    fn miniatura(&self, numero: u32, imagen: Image, lista: bool) -> Miniatura {
        let (ancho, alto) = self.medidas(numero);
        Miniatura { numero: numero as i32, imagen, lista, proporcion: alto / ancho.max(1.0), estado: self.estado(numero) }
    }

    fn poner_estado(&self, numero: u32) {
        let i = numero as usize - 1;
        if let Some(m) = self.miniaturas.row_data(i) {
            let nueva = self.miniatura(numero, m.imagen.clone(), m.lista);
            if nueva != m {
                self.miniaturas.set_row_data(i, nueva);
            }
        }
    }

    fn pedir_miniatura(&mut self, numero: u32) {
        let _ = self.visor.send(Peticion::Miniatura { numero, giro: self.giro(numero) });
    }

    pub fn ir_a_pagina(&mut self, numero: u32) {
        if numero == self.pagina || numero == 0 || numero as usize > self.tamanos.len() {
            return;
        }
        self.volcar();
        self.desmarcar();
        self.pagina = numero;
        self.eleccion = Eleccion::default();
        let mini = self.miniaturas.row_data(numero as usize - 1).filter(|m| m.lista).map(|m| m.imagen).unwrap_or_default();
        self.con_ventana(|p| p.set_imagen(mini));
        self.mostrar_pagina();
    }

    /// Enseña otra página o la misma recién reconocida.
    fn mostrar_pagina(&mut self) {
        let (ancho, alto) = self.medidas(self.pagina);
        self.con_ventana(|p| {
            p.set_pagina(self.pagina as i32);
            p.set_ancho_pagina(ancho);
            p.set_alto_pagina(alto);
        });
        self.calcular_escala();
        self.pedir_pagina();
        self.refrescar();
    }

    fn pedir_pagina(&self) {
        let pantalla = self.ventana.upgrade().map_or(1.0, |v| v.window().scale_factor());
        let _ = self.visor.send(Peticion::Pagina {
            numero: self.pagina,
            giro: self.giro(self.pagina),
            escala: self.escala * pantalla,
        });
    }

    fn calcular_escala(&mut self) {
        let (ancho, alto) = self.medidas(self.pagina);
        self.con_ventana_mut(|a, p| {
            let (hueco_x, hueco_y) = (p.get_ancho_visor() - 30.0, p.get_alto_visor() - 28.0);
            if hueco_x > 50.0 && hueco_y > 50.0 {
                match a.ajuste {
                    Ajuste::Ancho => a.escala = hueco_x / ancho,
                    Ajuste::Pagina => a.escala = (hueco_x / ancho).min(hueco_y / alto),
                    Ajuste::Libre => {}
                }
            }
            a.escala = a.escala.clamp(0.1, 8.0);
            p.set_escala(a.escala);
        });
    }

    fn con_ventana_mut(&mut self, f: impl FnOnce(&mut Self, Programa)) {
        if let Some(v) = self.ventana.upgrade() {
            f(self, v.global::<Programa>());
        }
    }

    fn reajustar(&mut self) {
        if !self.abierto {
            return;
        }
        let antes = self.escala;
        self.calcular_escala();
        if (self.escala - antes).abs() > 0.001 {
            self.pedir_pagina();
        }
    }

    fn acercar(&mut self, f: f32) {
        self.ajuste = Ajuste::Libre;
        self.escala = (self.escala * f).clamp(0.1 * TAMANO_REAL, 6.0 * TAMANO_REAL);
        self.reajustar();
        self.pedir_pagina();
    }

    fn ajustar(&mut self, a: Ajuste) {
        self.ajuste = a;
        self.reajustar();
    }

    /// Pone al día todo lo que depende del documento.
    pub fn refrescar(&mut self) {
        let existe = self.eleccion.bloque.as_deref().is_some_and(|id| self.editor.bloque(self.pagina, id).is_some());
        if !existe {
            self.eleccion = Eleccion::default();
        }
        let en_campos = self.panel() == 1;
        let vacia = Vec::new();
        let ancho = self.ventana.upgrade().map_or(420.0, |v| v.get_ancho_panel());
        let bloques: Vec<BloqueVista> =
            self.actual().map_or(&vacia, |p| &p.bloques).iter().map(|b| vista::bloque(b, &self.eleccion, ancho)).collect();
        actualizar(&self.bloques, bloques);
        let marcos: Vec<Marco> = if en_campos { self.marcos_campos() } else { self.actual().map(|p| vista::marcos(p, self.eleccion.bloque.as_deref())).unwrap_or_default() };
        let elegido = self.eleccion.bloque.as_deref().and_then(|id| self.editor.bloque(self.pagina, id));
        let tabla = elegido.filter(|_| !en_campos).and_then(|b| Some((b.caja, b.tabla.as_ref()?)));
        let rejilla = tabla.map(|(caja, t)| tabla::marcos(&caja, t, &self.eleccion)).unwrap_or_default();
        self.con_ventana(|p| {
            p.set_marcos(modelo(marcos));
            p.set_hay_tabla(!rejilla.is_empty());
            p.set_varias_celdas(self.eleccion.hasta.is_some());
            p.set_rejilla(modelo(rejilla));
            p.set_dudas_pagina(modelo(self.actual().map(vista::dudas).unwrap_or_default()));
            p.set_firmas_pagina(modelo(self.actual().map(vista::firmas).unwrap_or_default()));
            p.set_pagina_reconocida(self.actual().is_some_and(|p| p.error.is_none()));
            p.set_error_pagina(self.actual().and_then(|p| p.error.as_ref()).map(|e| format!("Esta página no se ha podido reconocer: {e}")).unwrap_or_default().into());
            p.set_algo_reconocido(self.editor.documento().paginas.iter().any(|p| p.error.is_none()));
            p.set_dudas(self.editor.dudosas().len() as i32);
            p.set_puede_deshacer(self.editor.se_puede_deshacer());
            p.set_puede_rehacer(self.editor.se_puede_rehacer());
            p.set_hay_elegido(elegido.is_some());
            p.set_celda_elegida(self.eleccion.celda.is_some());
            if let Some(b) = elegido {
                p.set_tipo_elegido(vista::numero_de_tipo(b.tipo));
                p.set_nivel_elegido(b.nivel.unwrap_or(2).into());
            }
        });
        if self.pagina > 0 {
            self.poner_estado(self.pagina);
        }
    }

    pub fn poner_ocupado(&mut self, si: bool) {
        self.ocupado = si;
        self.con_ventana(|p| {
            p.set_ocupado(si);
            p.set_avance(-1.0);
        });
    }

    pub fn panel(&self) -> i32 {
        self.ventana.upgrade().map_or(0, |v| v.global::<Programa>().get_panel())
    }

    pub fn cambiar_panel(&mut self, n: i32) {
        self.volcar();
        self.desmarcar();
        self.con_ventana(|p| {
            p.set_panel(n);
            p.set_dibujar(false);
        });
        if n == 1 {
            // El texto puede haber cambiado desde la última vez.
            self.releer_campos();
        }
        self.refrescar();
    }

    fn panel_cambiado(&mut self) {
        self.volcar();
        self.con_ventana_mut(|a, p| {
            (a.ajustes.ancho_panel, a.ajustes.panel_visible) = (p.get_ancho_elegido(), p.get_panel_visible());
        });
        // Es solo comodidad: si no se puede guardar, no hace falta avisar.
        let _ = self.ajustes.guardar();
        self.refrescar();
    }

    // ---- Reconocer ----

    fn reconocer_todo(&mut self) {
        let hecha = |n: &u32| self.editor.pagina(*n).is_some_and(|p| p.error.is_none());
        let faltan: Vec<u32> = (1..=self.tamanos.len() as u32).filter(|n| !hecha(n)).collect();
        if faltan.is_empty() {
            return self.decir("Todas las páginas están reconocidas. Con «Esta página» puedes volver a leer la que estás viendo.");
        }
        self.reconocer(faltan);
    }

    fn reconocer_pagina(&mut self) {
        self.volcar();
        if self.editor.editada(self.pagina) {
            return self.pedir_confirmacion(
                Confirmacion::ReconocerPagina,
                "Al volver a reconocer esta página se pierden las correcciones que has hecho en ella.",
            );
        }
        self.reconocer(vec![self.pagina]);
    }

    pub fn reconocer(&mut self, paginas: Vec<u32>) {
        if self.ocupado || !self.abierto {
            return;
        }
        // Lo corregido hasta ahora ya sirve para las páginas que faltan.
        self.aprender();
        self.poner_ocupado(true);
        self.decir("Preparando el reconocimiento…");
        self.obrero.cancelar.store(false, Ordering::Relaxed);
        self.encargar(Tarea::Reconocer { apertura: self.apertura, origen: self.origen.clone(), paginas });
    }

    pub fn encargar(&self, t: Tarea) {
        let _ = self.obrero.enviar.send(t);
    }

    fn cancelar(&mut self) {
        self.obrero.cancelar.store(true, Ordering::Relaxed);
        self.decir("Deteniendo en cuanto acabe la página actual…");
    }

    pub fn pedir_confirmacion(&mut self, c: Confirmacion, texto: &str) {
        self.confirmacion = Some(c);
        self.con_ventana(|p| {
            p.set_mensaje_dialogo(texto.into());
            p.set_dialogo(Dialogo::Confirmar);
        });
    }

    fn confirmado(&mut self) {
        match self.confirmacion.take() {
            Some(Confirmacion::ReconocerPagina) => {
                self.aprender();
                self.reconocer(vec![self.pagina]);
            }
            Some(Confirmacion::BorrarPlantilla) => self.borrar_plantilla(),
            Some(Confirmacion::CambiarPlantilla(i)) => self.poner_plantilla(i),
            None => {}
        }
    }

    // ---- Corregir ----

    /// Pasa al documento lo que se estaba escribiendo.
    pub fn volcar(&mut self) {
        let Some((pagina, id, celda, texto)) = self.pendiente.take() else { return };
        let hecho = match celda {
            Some(c) => self.editor.escribir_celda(pagina, &id, c, &texto),
            None => self.editor.escribir(pagina, &id, &texto),
        };
        if hecho {
            self.cambiado();
        }
    }

    pub fn cambiado(&mut self) {
        self.sin_guardar = true;
        self.refrescar();
    }

    fn elegir(&mut self, bloque: Option<String>, celda: Option<usize>) {
        self.volcar();
        self.eleccion = Eleccion { bloque, celda, hasta: None };
        self.refrescar();
    }

    fn elegido(&self) -> Option<(u32, String)> {
        Some((self.pagina, self.eleccion.bloque.clone()?))
    }

    fn cambiar_tipo(&mut self, n: usize) {
        self.volcar();
        let (Some((pagina, id)), Some(&tipo)) = (self.elegido(), TIPOS.get(n)) else { return };
        let Some(b) = self.editor.bloque(pagina, &id) else { return };
        if b.tipo == tipo {
            return;
        }
        // Entre una tabla o una imagen y un texto no basta con cambiar el nombre.
        let con_datos = |t| matches!(t, TipoBloque::Tabla | TipoBloque::Imagen);
        if tipo == TipoBloque::Tabla || (con_datos(b.tipo) && !con_datos(tipo)) {
            return self.leer_zona(b.caja, ClaseZona::Bloque(tipo), Some(id));
        }
        if self.editor.cambiar_tipo(pagina, &id, tipo, None) {
            (self.eleccion.celda, self.eleccion.hasta) = (None, None);
            self.cambiado();
        }
    }

    fn cambiar_nivel(&mut self, n: u8) {
        self.volcar();
        if let Some((pagina, id)) = self.elegido()
            && self.editor.cambiar_tipo(pagina, &id, TipoBloque::Titulo, Some(n))
        {
            self.cambiado();
        }
    }

    fn borrar_elegido(&mut self) {
        if self.panel() == 1 {
            return self.borrar_campo_elegido();
        }
        // Lo que se estuviera escribiendo desaparece con el bloque.
        self.pendiente = None;
        if let Some((pagina, id)) = self.elegido()
            && self.editor.borrar(pagina, &id)
        {
            self.cambiado();
            self.decir("Bloque quitado. Ctrl+Z lo recupera.");
        }
    }

    fn mover_orden(&mut self, pasos: i32) {
        self.volcar();
        if let Some((pagina, id)) = self.elegido()
            && self.editor.mover_orden(pagina, &id, pasos)
        {
            self.cambiado();
        }
    }

    fn cambiar_tabla(&mut self, n: i32) {
        self.volcar();
        let (Some((pagina, id)), Some(celda)) = (self.elegido(), self.eleccion.celda) else { return };
        let Some(c) = self.editor.bloque(pagina, &id).and_then(|b| b.tabla.as_ref()?.celdas.get(celda)) else { return };
        let (f, k) = (c.fila, c.columna);
        let cambio = match n {
            0 => CambioTabla::DividirFila(f),
            1 => CambioTabla::UnirFilas(f + c.filas_unidas - 1),
            2 => CambioTabla::BorrarFila(f),
            3 => CambioTabla::DividirColumna(k),
            4 => CambioTabla::UnirColumnas(k + c.columnas_unidas - 1),
            5 => CambioTabla::BorrarColumna(k),
            6 => CambioTabla::UnirDerecha(f, k),
            7 => CambioTabla::UnirAbajo(f, k),
            _ => CambioTabla::SepararCelda(f, k),
        };
        match self.editor.cambiar_tabla(pagina, &id, cambio) {
            Ok(_) => {
                self.eleccion.hasta = None;
                // Las celdas cambian de número: se busca la que ocupa el mismo sitio.
                let t = self.editor.bloque(pagina, &id).and_then(|b| b.tabla.as_ref());
                self.eleccion.celda = t.and_then(|t| t.celdas.iter().position(|c| (c.fila, c.columna) == (f, k)));
                self.cambiado();
            }
            Err(e) => self.decir_error(format!("No se puede: {e}.")),
        }
    }

    fn deshacer(&mut self, rehacer: bool) {
        self.volcar();
        let pagina = if rehacer { self.editor.rehacer() } else { self.editor.deshacer() };
        let Some(n) = pagina else { return };
        self.sin_guardar = true;
        // Sin nada elegido, el texto que se ve es siempre el del documento.
        self.eleccion = Eleccion::default();
        if n == self.pagina {
            self.refrescar();
        } else {
            self.poner_estado(n);
            self.ir_a_pagina(n);
        }
    }

    // ---- Ratón ----

    fn cajas(&self) -> Vec<(String, Rect)> {
        if self.panel() == 1 {
            return self.cajas_campos();
        }
        let mut v: Vec<(String, Rect)> = self.actual().map(|p| p.bloques.iter().map(|b| (b.id.clone(), b.caja)).collect()).unwrap_or_default();
        // La zona recién dibujada se puede ajustar antes de decir qué es.
        v.extend(self.marcada.map(|c| (String::new(), c)));
        v
    }

    fn con_escena<T>(&mut self, f: impl FnOnce(&mut Lienzo, &Escena) -> T) -> T {
        let cajas = self.cajas();
        let elegido = if self.panel() == 1 { self.id_campo_elegido() } else if self.marcada.is_some() { Some(String::new()) } else { self.eleccion.bloque.clone() };
        let dibujar = self.ventana.upgrade().is_some_and(|v| v.global::<Programa>().get_dibujar());
        let escena = Escena { cajas: &cajas, elegido: elegido.as_deref(), dibujar, alcance: 6.0 / self.escala };
        f(&mut self.lienzo, &escena)
    }

    fn pulsar(&mut self, p: (f32, f32)) {
        self.volcar();
        let (en_asa, dibujar) = self.con_escena(|_, e| (e.en_asa(p), e.dibujar));
        if !en_asa && !dibujar && self.tabla_pulsar(p) {
            return;
        }
        self.con_escena(|l, e| l.pulsar(p, e));
    }

    fn mover(&mut self, p: (f32, f32)) {
        let mut c = 0;
        if self.actual().is_some() {
            let (en_asa, dibujar, normal) = self.con_escena(|_, e| (e.en_asa(p), e.dibujar, e.cursor(p)));
            c = if en_asa || dibujar { normal } else { self.tabla_mover(p).unwrap_or(normal) };
        }
        self.con_ventana(|v| v.set_cursor(c));
    }

    fn arrastrar(&mut self, p: (f32, f32)) {
        if self.tabla_arrastrar(p) || !self.lienzo.en_marcha() || self.actual().is_none() {
            return;
        }
        let caja = self.lienzo.arrastrar(p, self.medidas(self.pagina));
        let en_campos = self.panel() == 1;
        self.con_ventana(|v| {
            if let Some(c) = caja {
                v.set_provisional(vista::marco("", &c, if en_campos { vista::TIPO_CAMPO } else { vista::TIPO_ZONA }, "", false));
            }
            v.set_hay_provisional(caja.is_some_and(|c| c.ancho > 2.0 && c.alto > 2.0));
        });
    }

    fn soltar(&mut self, p: (f32, f32)) {
        if self.tabla_soltar(p) {
            return;
        }
        let medidas = self.medidas(self.pagina);
        let hecho = self.lienzo.soltar(p, medidas);
        self.con_ventana(|v| v.set_hay_provisional(false));
        let Some(hecho) = hecho else { return };
        if self.actual().is_none_or(|p| p.error.is_some()) {
            if matches!(hecho, Hecho::Nueva(_)) {
                self.decir("Primero hay que reconocer la página: pulsa «Esta página».");
            }
            return;
        }
        if self.panel() == 1 {
            return self.gesto_en_campos(hecho);
        }
        match hecho {
            Hecho::Elegir(Some(id)) if id.is_empty() => self.marcar(self.marcada),
            Hecho::Elegir(id) => {
                self.desmarcar();
                self.elegir(id, None);
            }
            Hecho::Nueva(caja) => self.marcar(Some(caja)),
            Hecho::Cambiada(id, caja) if id.is_empty() => self.marcar(Some(caja)),
            Hecho::Cambiada(id, caja) => {
                if let Some(b) = self.editor.bloque(self.pagina, &id) {
                    self.leer_zona(caja, ClaseZona::Bloque(b.tipo), Some(id));
                }
            }
        }
    }

    // ---- Zonas ----

    /// Deja una zona a la vista hasta que se diga qué hay en ella.
    fn marcar(&mut self, zona: Option<Rect>) {
        self.elegir(None, None);
        self.marcada = zona;
        self.con_ventana(|v| {
            v.set_dibujar(false);
            v.set_hay_zona(zona.is_some());
            if let Some(c) = zona {
                v.set_provisional(vista::marco("", &c, vista::TIPO_ZONA, "¿Qué hay aquí?", true));
            }
            v.set_hay_provisional(zona.is_some());
        });
        self.decir("Di qué hay en la zona con los botones de «Leer como»: texto, imagen, tabla, formulario u otro.");
    }

    pub fn desmarcar(&mut self) {
        if self.marcada.take().is_some() {
            self.con_ventana(|v| {
                v.set_hay_zona(false);
                v.set_hay_provisional(false);
            });
        }
    }

    /// Lee la zona dibujada o el bloque elegido según lo que ha dicho el usuario que es:
    /// 0 texto, 1 formulario y, desde 10, los tipos de [`TIPOS`].
    fn leer_como(&mut self, n: i32) {
        self.volcar();
        let clase = match n {
            0 => ClaseZona::Texto,
            1 => ClaseZona::Formulario,
            n => match TIPOS.get(n as usize - 10) {
                Some(t) => ClaseZona::Bloque(*t),
                None => return,
            },
        };
        if let Some(caja) = self.marcada {
            self.desmarcar();
            return self.leer_zona(caja, clase, None);
        }
        let Some((pagina, id)) = self.elegido() else { return };
        if let Some(b) = self.editor.bloque(pagina, &id) {
            self.leer_zona(b.caja, clase, Some(id));
        }
    }

    fn leer_zona(&mut self, caja: Rect, clase: ClaseZona, bloque: Option<String>) {
        self.decir("Leyendo la zona…");
        let zona = Zona { pagina: self.pagina, giro: self.giro(self.pagina), caja, clase, bloque };
        self.encargar(Tarea::LeerZona { apertura: self.apertura, origen: self.origen.clone(), zona });
    }

    pub fn sitio_de(&self, bloque: String) -> SitioTabla {
        SitioTabla { apertura: self.apertura, origen: self.origen.clone(), pagina: self.pagina, giro: self.giro(self.pagina), bloque }
    }

    fn zona_leida(&mut self, zona: &Zona, leida: ZonaLeida) {
        self.volcar();
        let imagen = zona.clase == ClaseZona::Bloque(TipoBloque::Imagen);
        let vacia = !imagen && leida.bloques.iter().all(|b| b.palabras().next().is_none());
        let es_formulario = leida.controles.is_some();
        let ids = self.editor.poner_zona(zona.pagina, &zona.caja, zona.bloque.as_deref(), leida.bloques, leida.controles);
        self.sin_guardar = true;
        if zona.pagina == self.pagina {
            self.eleccion = Eleccion { bloque: ids.first().cloned(), ..Eleccion::default() };
        }
        self.refrescar();
        if es_formulario {
            let n = self.campos_de_zona(zona.pagina, &zona.caja);
            if n > 0 && self.panel() == 0 {
                self.cambiar_panel(1);
            }
            return self.decir(match n {
                0 => "No se han encontrado campos nuevos en la zona. En «Campos» puedes dibujar un recuadro sobre cada dato.".to_string(),
                n => format!("{} en «Campos». Quita los que sobren o dibuja los que falten.", plural(n, "campo encontrado", "campos encontrados")),
            });
        }
        self.decir(match ids.len() {
            _ if vacia => "No se ha leído texto en esa zona. Puedes escribirlo tú en el panel de la derecha.".to_string(),
            0 | 1 => "Zona leída.".to_string(),
            n => format!("Zona leída: {n} bloques."),
        });
    }

    // ---- Repaso de dudas ----

    fn empezar_repaso(&mut self) {
        self.volcar();
        let dudas = self.editor.dudosas();
        if dudas.is_empty() {
            return self.decir("No quedan palabras dudosas.");
        }
        let perfil = rutas::perfil().and_then(|r| Perfil::cargar(r).ok()).unwrap_or_else(Perfil::con_base);
        // Se empieza por la página que se está viendo.
        let i = dudas.iter().position(|s| s.pagina >= self.pagina).unwrap_or(0);
        self.repaso = Some((perfil, i, 0));
        self.ensenar_duda();
        self.abrir_dialogo(Dialogo::Repaso);
    }

    fn ensenar_duda(&mut self) {
        let dudas = self.editor.dudosas();
        let Some((perfil, i, turno)) = &mut self.repaso else { return };
        if dudas.is_empty() {
            self.repaso = None;
            self.abrir_dialogo(Dialogo::Ninguno);
            return self.decir("Repaso terminado: no quedan palabras dudosas.");
        }
        *i = (*i).min(dudas.len() - 1);
        *turno += 1;
        let (i, turno, sitio) = (*i, *turno, dudas[*i].clone());
        let (Some(w), Some(l)) = (self.editor.palabra(&sitio).cloned(), self.editor.linea(&sitio).cloned()) else { return };
        let sugerencia = sugerir(perfil, &w.texto, w.confianza);
        self.ir_a_pagina(sitio.pagina);
        self.eleccion = vista::eleccion_de(&sitio);
        self.refrescar();
        let zona = alrededor(&l.caja, &w.caja);
        let _ = self.visor.send(Peticion::Recorte { numero: sitio.pagina, giro: self.giro(sitio.pagina), zona, palabra: w.caja });
        self.con_ventana(|p| {
            p.set_duda(Duda {
                imagen: Image::default(),
                contexto: vista::contexto(&l, sitio.palabra),
                texto: w.texto.as_str().into(),
                sugerencia: sugerencia.unwrap_or_default().into(),
                leida: w.texto_ocr.clone().unwrap_or_default().into(),
                numero: i as i32 + 1,
                total: dudas.len() as i32,
                pagina: sitio.pagina as i32,
                turno,
            });
        });
    }

    fn responder_duda(&mut self, texto: &str) {
        let Some(i) = self.repaso.as_ref().map(|r| r.1) else { return };
        let dudas: Vec<Sitio> = self.editor.dudosas();
        if let Some(s) = dudas.get(i) {
            self.editor.revisar_palabra(s, texto);
            self.sin_guardar = true;
        }
        self.refrescar();
        self.ensenar_duda();
    }

    fn saltar_duda(&mut self, pasos: i32) {
        if let Some((_, i, _)) = &mut self.repaso {
            *i = i.saturating_add_signed(pasos as isize);
            self.ensenar_duda();
        }
    }

    // ---- Aprender y ajustes ----

    /// Enseña a la IA lo corregido desde la última vez.
    pub fn aprender(&mut self) {
        self.volcar();
        if !self.ajustes.corregir {
            return;
        }
        if let Some(par) = self.editor.correcciones() {
            self.encargar(Tarea::Aprender(Box::new(par)));
            self.editor.dar_por_aprendido();
        }
    }

    fn mostrar_ajustes(&self) {
        let a = &self.ajustes;
        let resumen = rutas::perfil().and_then(|r| Perfil::cargar(r).ok()).map(|p| p.resumen()).unwrap_or_default();
        self.con_ventana(|p| {
            p.set_ajustes(Ajustes {
                consumo: a.consumo,
                hilos: a.hilos as i32,
                forzar_ocr: a.forzar_ocr,
                corregir: a.corregir,
                resaltar: a.resaltar,
            });
            p.set_resumen_aprendido(format!("Aprendido de ti: {resumen}.").into());
        });
    }

    fn guardar_ajustes(&mut self) {
        let Some(v) = self.ventana.upgrade() else { return };
        let n = v.global::<Programa>().get_ajustes();
        self.ajustes = Guardados {
            consumo: n.consumo,
            hilos: n.hilos.max(1) as usize,
            forzar_ocr: n.forzar_ocr,
            corregir: n.corregir,
            resaltar: n.resaltar,
            ..self.ajustes.clone()
        };
        self.origen.forzar_ocr = n.forzar_ocr;
        self.encargar(Tarea::Configurar(self.ajustes.config()));
        match self.ajustes.guardar() {
            Ok(()) => self.decir("Ajustes guardados. Se usarán en el próximo reconocimiento."),
            Err(e) => self.decir_error(format!("No se han podido guardar los ajustes: {e}")),
        }
    }

    fn olvidar(&mut self) {
        let borrado = rutas::perfil().map_or(Ok(()), |r| if r.exists() { std::fs::remove_file(r) } else { Ok(()) });
        self.encargar(Tarea::Configurar(self.ajustes.config()));
        match borrado {
            Ok(()) => self.decir("Se ha borrado lo aprendido de tus correcciones."),
            Err(e) => self.decir_error(format!("No se ha podido borrar lo aprendido: {e}")),
        }
        self.mostrar_ajustes();
    }
}

fn cargar_proyecto(ruta: &Path) -> Result<(PathBuf, Editor, Vec<Campo>), String> {
    let texto = std::fs::read_to_string(ruta).map_err(|e| format!("No se ha podido abrir {}: {e}", ruta.display()))?;
    let p: Proyecto = serde_json::from_str(&texto).map_err(|_| "El archivo no es un proyecto de Converitor o está dañado.".to_string())?;
    if p.version != 1 || p.editor.documento().version_formato != VERSION_FORMATO {
        return Err("El proyecto es de otra versión del programa.".into());
    }
    // Si se han movido los dos archivos juntos, el documento está al lado del proyecto.
    let nombre = p.editor.documento().archivo.clone();
    let al_lado = ruta.with_file_name(nombre);
    let pdf = if p.pdf.is_file() { p.pdf } else { al_lado };
    if pdf.is_file() { Ok((pdf, p.editor, p.campos)) } else { Err(format!("No se encuentra el documento del proyecto. Ponlo en {}", pdf.display())) }
}

/// Explica por qué no se ha podido escribir un archivo.
pub fn error_al_guardar(e: &std::io::Error, ruta: &Path) -> String {
    // En Windows, un archivo abierto en Word o Excel da el error 32.
    if e.kind() == std::io::ErrorKind::PermissionDenied || (cfg!(windows) && e.raw_os_error() == Some(32)) {
        return format!("No se ha podido escribir {}. Si lo tienes abierto en otro programa, ciérralo y prueba otra vez.", ruta.display());
    }
    format!("No se ha podido guardar {}: {e}", ruta.display())
}

/// Zona de la página que se enseña al repasar una palabra: su renglón, centrado en ella.
fn alrededor(linea: &Rect, palabra: &Rect) -> Rect {
    let ancho = 260f32.max(palabra.ancho + 20.0);
    Rect { x: palabra.centro().0 - ancho / 2.0, y: linea.y - 6.0, ancho, alto: linea.alto + 12.0 }
}

fn sugerir(perfil: &Perfil, texto: &str, confianza: f32) -> Option<String> {
    let nucleo = texto.trim_matches(|c: char| !c.is_alphanumeric());
    let (nueva, p) = perfil.proponer(nucleo, confianza)?;
    (p > 0.3 && !nucleo.is_empty()).then(|| texto.replacen(nucleo, &nueva, 1))
}

/// Cambia solo las filas distintas, para no perder el foco ni la posición.
fn actualizar(modelo: &VecModel<BloqueVista>, nuevos: Vec<BloqueVista>) {
    let mismos = modelo.row_count() == nuevos.len() && modelo.iter().zip(&nuevos).all(|(a, b)| a.id == b.id);
    if !mismos {
        return modelo.set_vec(nuevos);
    }
    for (i, b) in nuevos.into_iter().enumerate() {
        let igual = modelo.row_data(i).is_some_and(|a| {
            let celdas = a.celdas.row_count() == b.celdas.row_count() && a.celdas.iter().eq(b.celdas.iter());
            celdas && BloqueVista { celdas: b.celdas.clone(), ..a } == b
        });
        if !igual {
            modelo.set_row_data(i, b);
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn extensiones() {
        assert_eq!(con_extension("a.b".into(), "docx"), PathBuf::from("a.b.docx"));
        assert_eq!(con_extension("a.DOCX".into(), "docx"), PathBuf::from("a.DOCX"));
        assert!(admitido(Path::new("x.PDF")) && admitido(Path::new("x.png")) && admitido(Path::new("x.Eps")) && !admitido(Path::new("x.docx")) && !admitido(Path::new("pdf")));
    }

    #[test]
    fn la_palabra_dudosa_queda_centrada() {
        let r = alrededor(&Rect { x: 50.0, y: 100.0, ancho: 500.0, alto: 10.0 }, &Rect { x: 200.0, y: 100.0, ancho: 40.0, alto: 10.0 });
        assert_eq!(r.centro(), (220.0, 105.0));
        assert!(r.contiene((240.0, 109.0)));
    }
}
