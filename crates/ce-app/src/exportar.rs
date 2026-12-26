//! Guardar en PDF, Word y Excel, de un documento o de una carpeta entera.

use crate::app::{App, Elegir, con_app, con_extension, dialogo};
use crate::tareas::{Aviso, Origen, Taller, Tarea};
use crate::vista::{modelo, plural};
use crate::{Dialogo, FilaLote, PedidoLote, Programa, Ventana};
use ce_campos::{Plantilla, Registro, extraer_automatico};
use ce_exportar::{ErrorExportar, ImagenesPdf, excel, pdf, word};
use ce_modelo::Documento;
use ce_nucleo::pdf::{LectorPdf, entrada};
use ce_nucleo::{ErrorNucleo, rutas};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::Ordering;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Formato {
    Pdf(pdf::ModoPdf),
    Word(word::ModoWord),
    Excel,
}

impl Formato {
    fn extension(self) -> &'static str {
        match self {
            Self::Pdf(_) => "pdf",
            Self::Word(_) => "docx",
            Self::Excel => "xlsx",
        }
    }

    /// Final del nombre que se propone. El PDF nuevo no se confunde con el original.
    fn terminacion(self) -> &'static str {
        match self {
            Self::Pdf(_) => TERMINACION_PDF,
            Self::Word(_) => ".docx",
            Self::Excel => ".xlsx",
        }
    }
}

const TERMINACION_PDF: &str = "-con-texto.pdf";

/// Escribe un archivo. Devuelve los avisos que haya que enseñar.
pub fn exportar(origen: &Origen, doc: &Documento, destino: &Path, formato: Formato, resaltar_dudosas: bool) -> Result<Vec<String>, String> {
    escribir(origen, doc, destino, formato, resaltar_dudosas).map_err(|e| e.to_string())
}

fn escribir(origen: &Origen, doc: &Documento, destino: &Path, formato: Formato, resaltar_dudosas: bool) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    if formato == Formato::Excel {
        excel::exportar(doc, destino, &excel::OpcionesExcel { resaltar_dudosas })?;
        return Ok(Vec::new());
    }
    let lector = LectorPdf::nuevo(rutas::runtime())?;
    let imagenes = ImagenesPdf::abrir(&lector, &origen.ruta, origen.contrasena.as_deref())?;
    Ok(match formato {
        Formato::Pdf(modo) => {
            let opciones = pdf::OpcionesPdf { modo, contrasena: origen.contrasena.clone() };
            pdf::exportar(doc, &origen.ruta, destino, &opciones, &imagenes)?
        }
        Formato::Word(modo) => word::exportar(doc, destino, &word::OpcionesWord { modo, resaltar_dudosas }, &imagenes)?,
        Formato::Excel => unreachable!("ya se ha escrito"),
    })
}

// ---- Carpeta entera ----

/// Encargo de convertir muchos documentos.
pub struct Lote {
    archivos: Vec<PathBuf>,
    /// Carpeta de la que salen: en el destino se repiten sus subcarpetas.
    carpeta: PathBuf,
    salida: PathBuf,
    formatos: Vec<Formato>,
    resaltar: bool,
    forzar_ocr: bool,
    campos: bool,
    /// Vacío para usar los campos del formulario.
    plantillas: Vec<Plantilla>,
    /// En cada documento se usa la que más se parece; si ninguna, los campos del formulario.
    automatica: bool,
    varios: bool,
}

/// Los PDF, imágenes y PostScript de una carpeta, por orden alfabético. Deja fuera los que ya creó el programa.
fn buscar_documentos(carpeta: &Path, subcarpetas: bool, salida: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut encontrados = Vec::new();
    let mut por_mirar = vec![carpeta.to_path_buf()];
    while let Some(c) = por_mirar.pop() {
        let entradas = match std::fs::read_dir(&c) {
            Ok(e) => e,
            Err(e) if c == carpeta => return Err(e),
            // Una subcarpeta sin permiso no impide convertir las demás.
            Err(_) => continue,
        };
        for e in entradas.flatten() {
            let (ruta, Ok(tipo)) = (e.path(), e.file_type()) else { continue };
            let nombre = e.file_name().to_string_lossy().to_lowercase();
            if tipo.is_dir() {
                if subcarpetas && ruta != salida {
                    por_mirar.push(ruta);
                }
            } else if entrada::admitido(&ruta) && !nombre.ends_with(TERMINACION_PDF) {
                encontrados.push(ruta);
            }
        }
    }
    encontrados.sort_by_key(|r| r.to_string_lossy().to_lowercase());
    Ok(encontrados)
}

/// Nombre que aún no existe: no se pisa nada que el usuario haya podido retocar.
fn libre(carpeta: &Path, nombre: &str, terminacion: &str) -> PathBuf {
    let con = |n: u32| carpeta.join(if n == 1 { format!("{nombre}{terminacion}") } else { format!("{nombre} ({n}){terminacion}") });
    (1..).map(con).find(|r| !r.exists()).expect("siempre queda un número")
}

impl Taller {
    pub fn convertir(&mut self, lote: Lote) {
        let mut registros: Vec<Registro> = Vec::new();
        let (mut bien, mut mal) = (0, 0);
        let mut detenido = false;
        for (fila, ruta) in lote.archivos.iter().enumerate() {
            if self.cancelar.load(Ordering::Relaxed) {
                detenido = true;
                break;
            }
            (self.avisar)(Aviso::EnLote { fila, estado: 1, detalle: "Leyendo…".into() });
            let (estado, detalle) = match self.convertir_uno(&lote, ruta, &mut registros) {
                Ok(d) => {
                    bien += 1;
                    (2, d)
                }
                Err(Fallo::Cancelado) => {
                    (self.avisar)(Aviso::EnLote { fila, estado: 0, detalle: "Detenido".into() });
                    detenido = true;
                    break;
                }
                Err(Fallo::Otro(e)) => {
                    mal += 1;
                    // Cada archivo ocupa un renglón de la lista.
                    (3, e.replace('\n', " "))
                }
            };
            (self.avisar)(Aviso::EnLote { fila, estado, detalle });
        }
        self.cancelar.store(false, Ordering::Relaxed);
        let mut resumen = format!("{}{}.", if detenido { "Detenido. " } else { "" }, plural(bien, "documento convertido", "documentos convertidos"));
        if mal > 0 {
            resumen += &format!(" {} con problemas.", plural(mal, "documento", "documentos"));
        }
        if !registros.is_empty() {
            let destino = libre(&lote.salida, "Datos", ".xlsx");
            let revisar = registros.iter().filter(|r| r.hay_que_revisar()).count();
            match ce_campos::guardar(&registros, &destino) {
                Ok(()) => resumen += &format!(" Datos de {} en {}.", plural(registros.len(), "documento", "documentos"), destino.display()),
                Err(e) => resumen += &format!(" No se han podido guardar los datos: {e}."),
            }
            if revisar > 0 {
                resumen += &format!(" Revisa {}: lo dudoso va en amarillo.", plural(revisar, "documento", "documentos"));
            }
        }
        (self.avisar)(Aviso::LoteTerminado(resumen));
    }

    fn convertir_uno(&mut self, lote: &Lote, ruta: &Path, registros: &mut Vec<Registro>) -> Result<String, Fallo> {
        let origen = Origen { ruta: ruta.to_path_buf(), contrasena: None, forzar_ocr: lote.forzar_ocr };
        let cancelar = self.cancelar.clone();
        let doc = self.nucleo()?.analizar_con_avance(ruta, &origen.opciones(Vec::new()), |_, _| !cancelar.load(Ordering::Relaxed))?;
        let relativa = ruta.parent().and_then(|p| p.strip_prefix(&lote.carpeta).ok()).unwrap_or(Path::new(""));
        let carpeta = lote.salida.join(relativa);
        std::fs::create_dir_all(&carpeta).map_err(|e| Fallo::Otro(format!("no se puede crear {}: {e}", carpeta.display())))?;
        let nombre = ruta.file_stem().unwrap_or_default().to_string_lossy();
        let mut notas: Vec<String> = Vec::new();
        for &f in &lote.formatos {
            match escribir(&origen, &doc, &libre(&carpeta, &nombre, f.terminacion()), f, lote.resaltar) {
                Ok(_) => {}
                Err(e) if matches!(e.downcast_ref(), Some(ErrorExportar::SinTablas)) => notas.push("sin tablas para Excel".into()),
                Err(e) => return Err(Fallo::Otro(e.to_string())),
            }
        }
        if lote.campos {
            let mut releer = |pagina: &_, caja| self.releer(&origen, pagina, caja);
            let mut nuevos = match lote.plantillas.first().filter(|_| !lote.automatica) {
                Some(p) if lote.varios => p.extraer_varios(&doc, &mut releer),
                Some(p) => vec![p.extraer_con(&doc, &mut releer)],
                None => extraer_automatico(&lote.plantillas, &doc, lote.varios, &mut releer),
            };
            if nuevos.is_empty() {
                notas.push(if lote.plantillas.is_empty() { "no parece un formulario" } else { "ni se parece a una plantilla ni es un formulario" }.into());
            } else {
                let avisos: usize = nuevos.iter().map(|r| r.avisos().len()).sum();
                for r in &mut nuevos {
                    r.archivo = ruta.strip_prefix(&lote.carpeta).unwrap_or(ruta).display().to_string();
                }
                let datos = if lote.varios { format!("{}, ", plural(nuevos.len(), "documento", "documentos")) } else { String::new() };
                notas.push(if avisos > 0 { format!("{datos}{} por revisar", plural(avisos, "dato", "datos")) } else { format!("{datos}datos correctos") });
                registros.extend(nuevos);
            }
        }
        let malas = doc.paginas.iter().filter(|p| p.error.is_some()).count();
        if malas > 0 {
            notas.push(format!("{} sin leer", plural(malas, "página", "páginas")));
        }
        notas.insert(0, plural(doc.paginas.len(), "página", "páginas"));
        Ok(notas.join(", "))
    }
}

enum Fallo {
    Cancelado,
    Otro(String),
}

impl From<ErrorNucleo> for Fallo {
    fn from(e: ErrorNucleo) -> Self {
        if matches!(e, ErrorNucleo::Cancelado) { Self::Cancelado } else { Self::Otro(e.to_string()) }
    }
}

// ---- Ventana ----

/// Lo elegido en «Convertir una carpeta».
#[derive(Default)]
pub struct EnMarcha {
    carpeta: Option<PathBuf>,
    salida: Option<PathBuf>,
    /// La carpeta de salida la ha elegido el usuario, no se ha propuesto sola.
    elegida: bool,
    subcarpetas: bool,
    archivos: Vec<PathBuf>,
    filas: Rc<VecModel<FilaLote>>,
}

pub fn preparar(ventana: &Ventana) {
    let p = ventana.global::<Programa>();
    p.on_pedir_exportar(|clase| {
        con_app(move |a| {
            a.volcar();
            a.con_ventana(|p| p.set_clase_exportar(clase));
            a.abrir_dialogo(Dialogo::Exportar);
        });
    });
    p.on_exportar(|clase, modo, resaltar, paginas| {
        let formato = match (clase, modo) {
            (0, 1) => Formato::Pdf(pdf::ModoPdf::PdfA),
            (0, _) => Formato::Pdf(pdf::ModoPdf::Original),
            (1, 1) => Formato::Word(word::ModoWord::Continuo),
            (1, _) => Formato::Word(word::ModoWord::Parecido),
            _ => Formato::Excel,
        };
        let filtro = ["PDF", "Word", "Excel"][clase.clamp(0, 2) as usize];
        dialogo(
            move |a, d| {
                let nombre = a.origen.ruta.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                d.set_title("Guardar").add_filter(filtro, &[formato.extension()]).set_file_name(nombre + formato.terminacion())
            },
            Elegir::Guardar,
            move |r| con_app(move |a| a.exportar(con_extension(r, formato.extension()), formato, resaltar, clase != 0 && paginas == 1)),
        );
    });
    p.on_abrir_lote(|| con_app(|a| a.abrir_lote()));
    p.on_elegir_carpeta_lote(|| {
        dialogo(|_, d| d.set_title("Carpeta con los documentos"), Elegir::Carpeta, |r| {
            con_app(move |a| {
                if !a.lote.elegida {
                    a.lote.salida = Some(r.join("Convertidos"));
                }
                a.lote.carpeta = Some(r);
                a.listar_lote();
            });
        });
    });
    p.on_elegir_salida_lote(|| {
        dialogo(|_, d| d.set_title("Carpeta de destino"), Elegir::Carpeta, |r| {
            con_app(move |a| {
                (a.lote.salida, a.lote.elegida) = (Some(r), true);
                a.listar_lote();
            });
        });
    });
    p.on_listar_lote(|si| {
        con_app(move |a| {
            a.lote.subcarpetas = si;
            a.listar_lote();
        });
    });
    p.on_empezar_lote(|pedido| con_app(move |a| a.empezar_lote(&pedido)));
    p.on_abrir_salida_lote(|| {
        con_app(|a| {
            if let Some(c) = &a.lote.salida
                && let Err(e) = abrir_carpeta(c)
            {
                a.decir_error(format!("No se ha podido abrir {}: {e}", c.display()));
            }
        });
    });
}

fn abrir_carpeta(ruta: &Path) -> std::io::Result<()> {
    // El explorador, con una ruta que no existe, abre otra carpeta cualquiera.
    std::fs::create_dir_all(ruta)?;
    let programa = if cfg!(windows) { "explorer" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    std::process::Command::new(programa).arg(ruta).spawn().map(drop)
}

/// Los dos caminos llevan al mismo archivo, aunque estén escritos de otra forma.
fn mismo_archivo(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

impl App {
    fn exportar(&mut self, destino: PathBuf, formato: Formato, resaltar: bool, solo_esta: bool) {
        self.volcar();
        if mismo_archivo(&destino, &self.origen.ruta) {
            return self.decir_error("Elige otro nombre: ese es el documento que tienes abierto y no se debe pisar.");
        }
        let mut doc = self.editor.documento().clone();
        if solo_esta {
            doc.paginas.retain(|p| p.numero == self.pagina);
        }
        if doc.paginas.is_empty() {
            return self.decir_error("Esta página aún no está reconocida.");
        }
        self.recordar_carpeta(&destino);
        self.poner_ocupado(true);
        self.decir(format!("Guardando {}…", destino.display()));
        self.encargar(Tarea::Exportar { origen: self.origen.clone(), doc: Box::new(doc), destino, formato, resaltar });
    }

    pub fn exportado(&mut self, destino: &Path, hecho: Result<Vec<String>, String>) {
        self.poner_ocupado(false);
        match hecho {
            Ok(avisos) if avisos.is_empty() => self.decir(format!("Guardado en {}", destino.display())),
            Ok(avisos) => self.decir(format!("Guardado en {}. {}", destino.display(), avisos.join(" "))),
            Err(e) => self.decir_error(format!("No se ha guardado: {e}")),
        }
    }

    fn abrir_lote(&mut self) {
        self.con_ventana(|p| {
            let nombres = self.plantillas().map(|p| p.nombre.as_str().into());
            // Las dos primeras no son plantillas guardadas: `empezar_lote` cuenta con ello.
            let fijas = ["Automática", "Detectar formulario"].map(Into::into);
            p.set_plantillas_lote(modelo(fijas.into_iter().chain(nombres).collect()));
            p.set_filas_lote(ModelRc::from(self.lote.filas.clone()));
        });
        // El diálogo se abre siempre con la casilla de subcarpetas sin marcar.
        self.lote.subcarpetas = false;
        self.listar_lote();
        self.abrir_dialogo(Dialogo::Lote);
    }

    fn listar_lote(&mut self) {
        let (Some(carpeta), Some(salida)) = (&self.lote.carpeta, &self.lote.salida) else { return };
        let (archivos, resumen) = match buscar_documentos(carpeta, self.lote.subcarpetas, salida) {
            Ok(a) if a.is_empty() => (a, "En esa carpeta no hay ningún PDF, imagen ni PostScript.".to_string()),
            Ok(a) => {
                let n = plural(a.len(), "documento", "documentos");
                (a, n + ".")
            }
            Err(e) => (Vec::new(), format!("No se puede leer la carpeta: {e}")),
        };
        let fila = |r: &PathBuf| FilaLote { nombre: r.strip_prefix(carpeta).unwrap_or(r).display().to_string().into(), estado: 0, detalle: Default::default() };
        self.lote.filas.set_vec(archivos.iter().map(fila).collect::<Vec<_>>());
        self.con_ventana(|p| {
            p.set_carpeta_lote(carpeta.display().to_string().into());
            p.set_salida_lote(salida.display().to_string().into());
            p.set_resumen_lote(resumen.into());
        });
        self.lote.archivos = archivos;
    }

    fn empezar_lote(&mut self, p: &PedidoLote) {
        let (Some(carpeta), Some(salida)) = (self.lote.carpeta.clone(), self.lote.salida.clone()) else { return };
        if self.ocupado {
            return;
        }
        // Por si la carpeta ha cambiado desde que se eligió.
        self.listar_lote();
        if let Err(e) = std::fs::create_dir_all(&salida) {
            return self.con_ventana(|p| p.set_resumen_lote(format!("No se puede crear la carpeta de destino: {e}").into()));
        }
        let formatos = [
            p.pdf.then_some(Formato::Pdf(pdf::ModoPdf::Original)),
            p.word.then_some(Formato::Word(word::ModoWord::Parecido)),
            p.excel.then_some(Formato::Excel),
        ];
        let plantillas = match p.plantilla {
            ..=0 => self.plantillas().cloned().collect(),
            1 => Vec::new(),
            i => self.plantillas().nth(i as usize - 2).cloned().into_iter().collect(),
        };
        let lote = Lote {
            archivos: self.lote.archivos.clone(),
            carpeta,
            salida,
            formatos: formatos.into_iter().flatten().collect(),
            resaltar: self.ajustes.resaltar,
            forzar_ocr: self.ajustes.forzar_ocr,
            campos: p.campos,
            plantillas,
            automatica: p.plantilla < 1,
            varios: p.varios,
        };
        self.poner_ocupado(true);
        self.con_ventana(|p| {
            p.set_lote_en_marcha(true);
            p.set_avance(0.0);
            p.set_resumen_lote(Default::default());
        });
        self.obrero.cancelar.store(false, Ordering::Relaxed);
        // Lo corregido en el documento abierto ya sirve para los de la carpeta.
        self.aprender();
        self.encargar(Tarea::Lote(Box::new(lote)));
    }

    pub fn en_lote(&mut self, fila: usize, estado: i32, detalle: String) {
        if let Some(f) = self.lote.filas.row_data(fila) {
            self.lote.filas.set_row_data(fila, FilaLote { estado, detalle: detalle.into(), ..f });
        }
        let hechas = fila as f32 + if estado > 1 { 1.0 } else { 0.0 };
        self.con_ventana(|p| p.set_avance(hechas / self.lote.filas.row_count().max(1) as f32));
    }

    pub fn lote_terminado(&mut self, resumen: String) {
        self.poner_ocupado(false);
        self.con_ventana(|p| {
            p.set_lote_en_marcha(false);
            p.set_resumen_lote(resumen.as_str().into());
        });
        self.decir(resumen);
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn busca_y_no_pisa() {
        let base = std::env::temp_dir().join(format!("ce-app-lote-{}", std::process::id()));
        let salida = base.join("Convertidos");
        std::fs::create_dir_all(base.join("sub")).unwrap();
        std::fs::create_dir_all(&salida).unwrap();
        for n in ["b.pdf", "A.PDF", "a-con-texto.pdf", "nota.txt", "foto.JPG", "sub/c.pdf", "Convertidos/d.pdf"] {
            std::fs::write(base.join(n), "").unwrap();
        }
        let nombres = |sub| -> Vec<String> {
            let v = buscar_documentos(&base, sub, &salida).unwrap();
            v.iter().map(|r| r.strip_prefix(&base).unwrap().to_string_lossy().replace('\\', "/")).collect()
        };
        assert_eq!(nombres(false), ["A.PDF", "b.pdf", "foto.JPG"]);
        assert_eq!(nombres(true), ["A.PDF", "b.pdf", "foto.JPG", "sub/c.pdf"]);
        assert_eq!(libre(&base, "b", ".docx"), base.join("b.docx"));
        assert_eq!(libre(&base, "b", ".pdf"), base.join("b (2).pdf"));
        assert!(mismo_archivo(&base.join("sub/../b.pdf"), &base.join("b.pdf")));
        std::fs::remove_dir_all(base).unwrap();
    }
}
