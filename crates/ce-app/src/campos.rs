//! Recuadros con los datos que interesan y plantillas para repetirlos en otros documentos.

use crate::app::{App, Confirmacion, Elegir, con_app, con_extension, dialogo};
use crate::lienzo::Hecho;
use crate::tareas::Tarea;
use crate::vista::{TIPO_CAMPO, marco, modelo, plural};
use crate::{CampoVista, Marco, Programa};
use ce_campos::{Campo, Estado, Plantilla, Registro, TipoCampo, Valor, buscar_habituales, detectar_formulario, elegir, leer, sugerir};
use ce_modelo::{Documento, Rect};
use ce_nucleo::rutas;
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Parecido mínimo para colocar una plantilla sin que nadie la haya elegido.
const SEGURO: f32 = 0.5;

#[derive(Default)]
pub struct Campos {
    lista: Vec<Campo>,
    /// Lo leído en cada campo, en el mismo orden.
    valores: Vec<Option<Valor>>,
    elegido: Option<usize>,
    plantillas: Vec<(PathBuf, Plantilla)>,
    activa: Option<usize>,
    /// Hay recuadros dibujados o cambiados que no están en ninguna plantilla.
    pub sin_guardar: bool,
    /// Cambia con cada lectura: descarta las que llegan tarde.
    turno: u64,
    filas: Rc<VecModel<CampoVista>>,
}

pub fn carpeta() -> Option<PathBuf> {
    Some(rutas::datos()?.join("plantillas"))
}

/// Las plantillas guardadas, por orden alfabético. Las estropeadas no cuentan.
fn cargar_todas() -> Vec<(PathBuf, Plantilla)> {
    let archivos = carpeta().and_then(|c| std::fs::read_dir(c).ok()).into_iter().flatten().flatten();
    let mut v: Vec<(PathBuf, Plantilla)> = archivos
        .map(|e| e.path())
        .filter(|r| r.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")))
        .filter_map(|r| Plantilla::cargar(&r).ok().map(|p| (r, p)))
        .collect();
    v.sort_by_key(|(_, p)| p.nombre.to_lowercase());
    v
}

/// Nombre de archivo admitido por Windows.
fn nombre_de_archivo(nombre: &str) -> String {
    let limpio: String = nombre.chars().map(|c| if c.is_control() || r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).collect();
    let limpio = limpio.trim().trim_end_matches('.');
    // Windows reserva nombres como «con» o «aux» aunque lleven extensión.
    let base = limpio.split('.').next().unwrap_or_default().to_lowercase();
    let numerado = |p: &str| base.strip_prefix(p).is_some_and(|r| r.len() == 1 && r.chars().all(|c| c.is_ascii_digit()));
    let reservado = ["", "con", "prn", "aux", "nul"].contains(&base.as_str()) || numerado("com") || numerado("lpt");
    if reservado { format!("_{limpio}") } else { limpio.chars().take(100).collect() }
}

/// Dos campos con el mismo nombre irían a la misma columna.
fn sin_repetir(campos: &mut [Campo]) {
    for i in 0..campos.len() {
        let base = match campos[i].nombre.trim() {
            "" => "Campo".to_string(),
            n => n.to_string(),
        };
        campos[i].nombre.clone_from(&base);
        let mut n = 2;
        while campos[..i].iter().any(|c| c.nombre.eq_ignore_ascii_case(&campos[i].nombre)) {
            campos[i].nombre = format!("{base} {n}");
            n += 1;
        }
    }
}

fn numero(t: TipoCampo) -> i32 {
    TipoCampo::TODOS.iter().position(|x| *x == t).unwrap_or(0) as i32
}

/// Lo que se enseña de un valor: la tabla, resumida.
fn texto_de(v: &Valor) -> String {
    if !v.filas.is_empty() {
        let columnas = v.filas.iter().map(Vec::len).max().unwrap_or(0);
        return format!("Tabla de {} y {}", plural(v.filas.len(), "fila", "filas"), plural(columnas, "columna", "columnas"));
    }
    if v.texto.is_empty() { v.valor.clone() } else { v.texto.clone() }
}

fn vista(c: &Campo, v: Option<&Valor>, elegido: bool) -> CampoVista {
    CampoVista {
        nombre: c.nombre.as_str().into(),
        tipo: numero(c.tipo),
        valor: v.map(texto_de).unwrap_or_default().into(),
        estado: match v.map(|v| v.estado) {
            Some(Estado::Correcto) => 0,
            Some(Estado::Dudoso) => 1,
            Some(Estado::NoEncontrado) => 2,
            None => 3,
        },
        motivo: v.and_then(|v| v.motivo.clone()).unwrap_or_default().into(),
        elegido,
    }
}

pub fn preparar(ventana: &crate::Ventana) {
    let p = ventana.global::<Programa>();
    p.set_tipos_campo(modelo(TipoCampo::TODOS.iter().map(|t| t.nombre().into()).collect()));
    p.on_elegir_campo(|i| con_app(move |a| a.elegir_campo(Some(i as usize))));
    p.on_nombrar_campo(|i, t| con_app(move |a| a.nombrar_campo(i as usize, t.into())));
    p.on_tipo_de_campo(|i, t| con_app(move |a| a.tipo_de_campo(i as usize, t as usize)));
    p.on_borrar_campo(|i| con_app(move |a| a.borrar_campo(i as usize)));
    p.on_buscar_habituales(|| con_app(|a| a.buscar_habituales()));
    p.on_detectar_formulario(|| con_app(|a| a.detectar_formulario()));
    p.on_guardar_plantilla(|n| con_app(move |a| a.guardar_plantilla(n.trim())));
    p.on_cargar_plantilla(|i| con_app(move |a| a.pedir_plantilla(usize::try_from(i - 1).ok())));
    p.on_borrar_plantilla(|| {
        con_app(|a| a.pedir_confirmacion(Confirmacion::BorrarPlantilla, "Se borrará la plantilla. Los recuadros de este documento se quedan."));
    });
    p.on_exportar_campos(|| {
        dialogo(
            |a, d| {
                d.set_title("Guardar los datos")
                    .add_filter("Excel", &["xlsx"])
                    .add_filter("CSV", &["csv"])
                    .add_filter("JSON", &["json"])
                    .set_file_name(a.nombre_con("xlsx"))
            },
            Elegir::Guardar,
            |r| con_app(move |a| a.exportar_campos(r)),
        );
    });
}

impl App {
    pub fn conectar_campos(&mut self) {
        self.campos.plantillas = cargar_todas();
        self.con_ventana(|p| p.set_campos(ModelRc::from(self.campos.filas.clone())));
        self.mostrar_plantillas();
    }

    pub fn plantillas(&self) -> impl Iterator<Item = &Plantilla> {
        self.campos.plantillas.iter().map(|(_, p)| p)
    }

    fn mostrar_plantillas(&self) {
        let nombres = self.plantillas().map(|p| p.nombre.as_str().into());
        let todos: Vec<slint::SharedString> = std::iter::once("Sin plantilla".into()).chain(nombres).collect();
        self.con_ventana(|p| {
            p.set_plantillas(modelo(todos));
            p.set_plantilla_activa(self.campos.activa.map_or(0, |i| i as i32 + 1));
        });
    }

    /// Pasa los campos a la lista. `todo` rehace también lo que se esté escribiendo.
    fn mostrar_campos(&mut self, todo: bool) {
        let c = &self.campos;
        let nuevas: Vec<CampoVista> = c
            .lista
            .iter()
            .enumerate()
            .map(|(i, k)| vista(k, c.valores.get(i).and_then(Option::as_ref), c.elegido == Some(i)))
            .collect();
        if todo || c.filas.row_count() != nuevas.len() {
            c.filas.set_vec(nuevas);
        } else {
            for (i, n) in nuevas.into_iter().enumerate() {
                if c.filas.row_data(i).is_some_and(|a| a != n) {
                    c.filas.set_row_data(i, n);
                }
            }
        }
        self.refrescar();
    }

    pub fn nuevo_documento_campos(&mut self, guardados: Vec<Campo>) {
        let c = &mut self.campos;
        c.valores = vec![None; guardados.len()];
        c.lista = guardados;
        (c.elegido, c.activa, c.sin_guardar) = (None, None, false);
        self.con_ventana(|p| p.set_ajuste_plantilla(Default::default()));
        self.mostrar_plantillas();
        self.leer_campos();
        self.mostrar_campos(true);
    }

    pub fn campos_del_proyecto(&self) -> Vec<Campo> {
        self.campos.lista.clone()
    }

    pub fn reconocido_para_campos(&mut self) {
        if self.campos.activa.is_some() && !self.campos.sin_guardar {
            return self.poner_plantilla(self.campos.activa);
        }
        if !self.campos.lista.is_empty() {
            self.leer_campos();
            return self.mostrar_campos(false);
        }
        let todas: Vec<Plantilla> = self.plantillas().cloned().collect();
        if let Some((p, n)) = elegir(&todas, self.editor.documento()).filter(|(_, n)| *n >= SEGURO) {
            let i = todas.iter().position(|q| std::ptr::eq(p, q));
            self.poner_plantilla(i);
            self.decir(format!("Documento reconocido. Se parece un {:.0} % a la plantilla «{}»: sus datos están en «Campos».", n * 100.0, p.nombre));
            return;
        }
        let f = detectar_formulario(self.editor.documento());
        if f.seguro {
            let nuevos = self.anadir_campos(f.campos);
            // Se pueden volver a detectar: no hay nada dibujado que perder.
            self.campos.sin_guardar = false;
            self.decir(format!("Documento reconocido. Parece un formulario: {} en «Campos».", plural(nuevos, "campo detectado", "campos detectados")));
        }
    }

    /// Añade los campos que no pisan a los que ya hay y dice cuántos son.
    fn anadir_campos(&mut self, nuevos: Vec<Campo>) -> usize {
        let lista = &mut self.campos.lista;
        let antes = lista.len();
        let libres: Vec<Campo> = nuevos.into_iter().filter(|n| !lista.iter().any(|c| c.pisa(n))).collect();
        lista.extend(libres);
        sin_repetir(lista);
        let cuantos = lista.len() - antes;
        if cuantos > 0 {
            self.campos_cambiados();
        }
        cuantos
    }

    /// Añade los campos del formulario sin tocar los recuadros dibujados a mano.
    fn detectar_formulario(&mut self) {
        self.volcar();
        let habia = !self.campos.lista.is_empty();
        let encontrados = detectar_formulario(self.editor.documento()).campos;
        let ninguno = encontrados.is_empty();
        match self.anadir_campos(encontrados) {
            0 if ninguno => self.decir("No se han encontrado campos de formulario. Dibuja un recuadro sobre cada dato."),
            0 => self.decir("Los campos del formulario ya están en la lista."),
            n if habia => self.decir(format!("{}. Los que ya tenías no han cambiado.", plural(n, "campo añadido", "campos añadidos"))),
            n => self.decir(format!("{}. Quita los que no te interesen o dibuja los que falten.", plural(n, "campo detectado", "campos detectados"))),
        }
    }

    /// Añade los campos que hay en una zona marcada como formulario y dice cuántos son.
    pub fn campos_de_zona(&mut self, pagina: u32, zona: &Rect) -> usize {
        let hallados = detectar_formulario(self.editor.documento()).campos;
        self.anadir_campos(hallados.into_iter().filter(|c| c.pagina == pagina && zona.contiene(c.zona.centro())).collect())
    }

    /// Relee los campos en el texto actual. Los vacíos y los dudosos se vuelven
    /// a mirar en la imagen, en el hilo de trabajo.
    pub fn leer_campos(&mut self) {
        self.campos.turno += 1;
        let doc = self.editor.documento();
        let hecha = |n: u32| doc.paginas.iter().any(|p| p.numero == n && p.error.is_none());
        self.campos.valores = self.campos.lista.iter().map(|c| hecha(c.pagina).then(|| leer(doc, c))).collect();
        let flojos = self.campos.valores.iter().flatten().any(|v| v.estado != Estado::Correcto);
        if !flojos {
            return;
        }
        let usadas = |n: u32| self.campos.lista.iter().any(|c| c.pagina == n);
        let doc = Documento { paginas: doc.paginas.iter().filter(|p| usadas(p.numero) && p.error.is_none()).cloned().collect(), ..sin_paginas(doc) };
        let plantilla = Plantilla::crear("", &doc, self.campos.lista.clone());
        self.encargar_campos(doc, plantilla);
    }

    /// Al volver a los campos: el texto puede haberse corregido entretanto.
    pub fn releer_campos(&mut self) {
        match self.campos.activa {
            Some(i) if !self.campos.sin_guardar => {
                let elegido = self.campos.elegido;
                let guardar = self.sin_guardar;
                self.poner_plantilla(Some(i));
                (self.campos.elegido, self.sin_guardar) = (elegido, guardar);
            }
            _ => self.leer_campos(),
        }
        self.mostrar_campos(false);
    }

    fn encargar_campos(&self, doc: Documento, plantilla: Plantilla) {
        self.encargar(Tarea::Campos {
            apertura: self.apertura,
            turno: self.campos.turno,
            origen: self.origen.clone(),
            datos: Box::new((doc, plantilla)),
        });
    }

    /// Llega lo que se ha leído en el hilo de trabajo.
    pub fn campos_leidos(&mut self, turno: u64, registro: Registro) {
        if turno != self.campos.turno || registro.campos.len() != self.campos.lista.len() {
            return;
        }
        let nuevos: Vec<Option<Valor>> = registro
            .campos
            .into_iter()
            .zip(&self.campos.valores)
            // Lo que ya estaba bien no se toca: puede ser una corrección hecha a mano.
            .map(|(n, v)| v.clone().filter(|v| v.estado == Estado::Correcto).or(Some(n)))
            .collect();
        self.campos.valores = nuevos;
        self.mostrar_campos(false);
    }

    // ---- Recuadros ----

    pub fn marcos_campos(&self) -> Vec<Marco> {
        let c = &self.campos;
        let mut v: Vec<Marco> = c
            .lista
            .iter()
            .enumerate()
            .filter(|(_, k)| k.pagina == self.pagina)
            .map(|(i, k)| marco(&i.to_string(), &k.zona, TIPO_CAMPO, &k.nombre, c.elegido == Some(i)))
            .collect();
        v.sort_by_key(|m| m.elegido);
        v
    }

    pub fn cajas_campos(&self) -> Vec<(String, Rect)> {
        let de_aqui = self.campos.lista.iter().enumerate().filter(|(_, c)| c.pagina == self.pagina);
        de_aqui.map(|(i, c)| (i.to_string(), c.zona)).collect()
    }

    pub fn id_campo_elegido(&self) -> Option<String> {
        self.campos.elegido.map(|i| i.to_string())
    }

    pub fn gesto_en_campos(&mut self, hecho: Hecho) {
        match hecho {
            Hecho::Elegir(id) => self.elegir_campo(id.and_then(|i| i.parse().ok())),
            Hecho::Nueva(zona) => {
                self.con_ventana(|p| p.set_dibujar(false));
                let campo = sugerir(self.editor.documento(), self.pagina, zona);
                self.campos.lista.push(campo);
                sin_repetir(&mut self.campos.lista);
                self.campos.elegido = Some(self.campos.lista.len() - 1);
                self.campos_cambiados();
            }
            Hecho::Cambiada(id, zona) => {
                let Some(i) = id.parse().ok().filter(|i: &usize| *i < self.campos.lista.len()) else { return };
                let antes = self.campos.lista[i].clone();
                let nuevo = sugerir(self.editor.documento(), self.pagina, zona);
                self.campos.lista[i] = Campo { nombre: antes.nombre, tipo: antes.tipo, obligatorio: antes.obligatorio, ..nuevo };
                self.campos_cambiados();
            }
        }
    }

    fn campos_cambiados(&mut self) {
        self.campos.sin_guardar = true;
        self.sin_guardar = true;
        self.leer_campos();
        self.mostrar_campos(false);
    }

    fn elegir_campo(&mut self, i: Option<usize>) {
        self.campos.elegido = i.filter(|i| *i < self.campos.lista.len());
        if let Some(i) = self.campos.elegido {
            self.ir_a_pagina(self.campos.lista[i].pagina);
        }
        self.mostrar_campos(false);
    }

    fn nombrar_campo(&mut self, i: usize, nombre: String) {
        let Some(c) = self.campos.lista.get_mut(i) else { return };
        c.nombre = nombre;
        (self.campos.sin_guardar, self.sin_guardar) = (true, true);
        self.mostrar_campos(false);
    }

    fn tipo_de_campo(&mut self, i: usize, tipo: usize) {
        let (Some(c), Some(t)) = (self.campos.lista.get_mut(i), TipoCampo::TODOS.get(tipo)) else { return };
        if c.tipo != *t {
            c.tipo = *t;
            self.campos_cambiados();
        }
    }

    fn borrar_campo(&mut self, i: usize) {
        if i < self.campos.lista.len() {
            self.campos.lista.remove(i);
            self.campos.elegido = None;
            self.campos_cambiados();
        }
    }

    pub fn borrar_campo_elegido(&mut self) {
        if let Some(i) = self.campos.elegido {
            self.borrar_campo(i);
        }
    }

    fn buscar_habituales(&mut self) {
        self.volcar();
        let lista = &mut self.campos.lista;
        let antes = lista.len();
        for h in buscar_habituales(self.editor.documento()) {
            let ya = lista.iter().any(|c| c.pagina == h.pagina && h.caja.dentro_de(&c.zona) > 0.5);
            if !ya {
                lista.push(h.a_campo());
            }
        }
        sin_repetir(lista);
        let nuevos = lista.len() - antes;
        if nuevos == 0 {
            return self.decir("No se han encontrado más fechas, NIF, importes, IBAN, teléfonos ni correos.");
        }
        self.campos_cambiados();
        self.decir(format!("{}. Quita los que no te interesen.", plural(nuevos, "dato encontrado", "datos encontrados")));
    }

    // ---- Plantillas ----

    fn pedir_plantilla(&mut self, i: Option<usize>) {
        if i == self.campos.activa && !self.campos.sin_guardar {
            return;
        }
        // La lista vuelve a la que está puesta hasta que se confirme.
        if self.campos.sin_guardar && !self.campos.lista.is_empty() {
            self.mostrar_plantillas();
            return self.pedir_confirmacion(
                Confirmacion::CambiarPlantilla(i),
                "Los recuadros que has dibujado o cambiado no están guardados en una plantilla y se perderán.",
            );
        }
        self.poner_plantilla(i);
    }

    pub fn poner_plantilla(&mut self, i: Option<usize>) {
        self.volcar();
        self.campos.activa = i.filter(|i| *i < self.campos.plantillas.len());
        (self.campos.elegido, self.campos.sin_guardar) = (None, false);
        let elegida = self.campos.activa.map(|i| self.campos.plantillas[i].1.clone());
        let doc = self.editor.documento().clone();
        let mut ajuste = String::new();
        match elegida {
            None => (self.campos.lista, self.campos.valores) = (Vec::new(), Vec::new()),
            Some(p) if doc.paginas.iter().all(|p| p.error.is_some()) => {
                self.campos.lista = p.campos;
                self.campos.valores = vec![None; self.campos.lista.len()];
                ajuste = "Reconoce el documento para leer los datos.".into();
            }
            Some(p) => {
                self.campos.turno += 1;
                self.campos.lista = p.campos_en(&doc);
                self.campos.valores = p.extraer(&doc).campos.into_iter().map(Some).collect();
                let n = p.parecido(&doc);
                ajuste = if n < 0.25 {
                    "Este documento no se parece a la muestra de la plantilla. Comprueba los recuadros.".into()
                } else {
                    format!("Se parece un {:.0} % a la muestra de la plantilla.", n * 100.0)
                };
                if self.campos.valores.iter().flatten().any(|v| v.estado != Estado::Correcto) {
                    self.encargar_campos(doc, p);
                }
            }
        }
        self.sin_guardar = !self.editor.documento().paginas.is_empty();
        self.con_ventana(|p| p.set_ajuste_plantilla(ajuste.into()));
        self.mostrar_plantillas();
        self.mostrar_campos(true);
    }

    fn guardar_plantilla(&mut self, nombre: &str) {
        self.volcar();
        sin_repetir(&mut self.campos.lista);
        let igual = self.campos.plantillas.iter().find(|(_, p)| p.nombre.to_lowercase() == nombre.to_lowercase());
        let ruta = igual.map(|(r, _)| r.clone()).or_else(|| Some(carpeta()?.join(nombre_de_archivo(nombre) + ".json")));
        let nueva = Plantilla::crear(nombre, self.editor.documento(), self.campos.lista.clone());
        let hecho = ruta.ok_or_else(|| std::io::Error::other("no se encuentra la carpeta de datos")).and_then(|r| {
            std::fs::create_dir_all(r.parent().unwrap_or(Path::new("")))?;
            nueva.guardar(&r)
        });
        match hecho {
            Ok(()) => {
                self.campos.sin_guardar = false;
                self.campos.plantillas = cargar_todas();
                self.campos.activa = self.campos.plantillas.iter().position(|(_, p)| p.nombre == nombre);
                self.mostrar_plantillas();
                self.mostrar_campos(true);
                self.con_ventana(|p| p.set_ajuste_plantilla(Default::default()));
                self.decir(format!("Plantilla «{nombre}» guardada. Se aplicará sola a los documentos iguales."));
            }
            Err(e) => self.decir_error(format!("No se ha podido guardar la plantilla: {e}")),
        }
    }

    pub fn borrar_plantilla(&mut self) {
        let Some(i) = self.campos.activa.take() else { return };
        let (ruta, p) = self.campos.plantillas.remove(i);
        match std::fs::remove_file(ruta) {
            Ok(()) => self.decir(format!("Plantilla «{}» borrada.", p.nombre)),
            Err(e) => self.decir_error(format!("No se ha podido borrar la plantilla: {e}")),
        }
        self.campos.plantillas = cargar_todas();
        self.campos.sin_guardar = !self.campos.lista.is_empty();
        self.con_ventana(|p| p.set_ajuste_plantilla(Default::default()));
        self.mostrar_plantillas();
    }

    fn exportar_campos(&mut self, ruta: PathBuf) {
        self.volcar();
        sin_repetir(&mut self.campos.lista);
        let ruta = match ruta.extension().and_then(|e| e.to_str()).map(str::to_lowercase).as_deref() {
            Some("xlsx" | "csv" | "json") => ruta,
            _ => con_extension(ruta, "xlsx"),
        };
        let vacio = |c: &Campo| Valor {
            nombre: c.nombre.clone(),
            tipo: c.tipo,
            texto: String::new(),
            valor: String::new(),
            confianza: 0.0,
            estado: Estado::NoEncontrado,
            motivo: Some("la página no está reconocida".into()),
            pagina: c.pagina,
            caja: c.zona,
            filas: Vec::new(),
        };
        let con_nombre = |(c, v): (&Campo, &Option<Valor>)| match v {
            Some(v) => Valor { nombre: c.nombre.clone(), ..v.clone() },
            None => vacio(c),
        };
        let mut paginas: Vec<u32> = self.campos.lista.iter().map(|c| c.pagina).collect();
        paginas.sort();
        paginas.dedup();
        let registro = Registro {
            archivo: self.editor.documento().archivo.clone(),
            plantilla: self.campos.activa.map(|i| self.campos.plantillas[i].1.nombre.clone()).unwrap_or_default(),
            paginas,
            ajuste: 1.0,
            campos: self.campos.lista.iter().zip(&self.campos.valores).map(con_nombre).collect(),
        };
        self.mostrar_campos(true);
        match ce_campos::guardar(std::slice::from_ref(&registro), &ruta) {
            Ok(()) => {
                self.recordar_carpeta(&ruta);
                let revisar = registro.campos.iter().filter(|c| c.estado != Estado::Correcto).count();
                let aviso = if revisar > 0 { format!(" Revisa {}.", plural(revisar, "dato dudoso o vacío", "datos dudosos o vacíos")) } else { String::new() };
                self.decir(format!("Datos guardados en {}.{aviso}", ruta.display()));
            }
            Err(e) => self.decir_error(crate::app::error_al_guardar(&e, &ruta)),
        }
    }
}

fn sin_paginas(doc: &Documento) -> Documento {
    Documento { version_formato: doc.version_formato, archivo: doc.archivo.clone(), idioma: doc.idioma.clone(), paginas: Vec::new() }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn nombres_de_archivo_validos() {
        assert_eq!(nombre_de_archivo("Factura: luz/agua"), "Factura_ luz_agua");
        assert_eq!(nombre_de_archivo("CON"), "_CON");
        assert_eq!(nombre_de_archivo("com1.x"), "_com1.x");
        assert_eq!(nombre_de_archivo("Contrato."), "Contrato");
        assert_eq!(nombre_de_archivo("???"), "___");
    }

    #[test]
    fn nombres_sin_repetir() {
        let caja = Rect { x: 0.0, y: 0.0, ancho: 1.0, alto: 1.0 };
        let mut v: Vec<Campo> = ["Total", "total", " ", "Total"].map(|n| Campo::nuevo(n, TipoCampo::Texto, 1, caja)).into();
        sin_repetir(&mut v);
        assert_eq!(v.iter().map(|c| c.nombre.as_str()).collect::<Vec<_>>(), ["Total", "total 2", "Campo", "Total 3"]);
    }
}
