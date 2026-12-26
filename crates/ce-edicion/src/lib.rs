//! Corrección de un documento reconocido.
//!
//! [`Editor`] guarda dos versiones: la que salió del OCR y la que corrige el
//! usuario. Con las dos, `ce-aprendizaje` sabe qué ha cambiado. No depende del
//! OCR ni de la interfaz, así que sirve para cualquier programa que corrija.
//!
//! ```
//! # use ce_modelo::*;
//! # let doc = Documento { version_formato: VERSION_FORMATO, archivo: "a.pdf".into(), idioma: "es".into(), paginas: vec![] };
//! let mut editor = ce_edicion::Editor::nuevo(doc);
//! editor.escribir(1, "p1-b3", "El texto corregido");
//! editor.deshacer();
//! ```

mod rejilla;
mod tablas;
mod texto;
mod zona;

use ce_modelo::{Bloque, Control, Documento, Linea, OrigenTexto, Pagina, Palabra, Rect, Tabla, TipoBloque};
use serde::{Deserialize, Serialize};
pub use rejilla::celdas_entre;
pub use tablas::{CambioTabla, Eje, cambiar_tabla};
pub use texto::{escribir, texto_editable};
pub use zona::{poner_controles, poner_zona};

const MAX_DESHACER: usize = 100;

/// Documento en corrección. Se puede guardar para seguir otro día.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Editor {
    original: Documento,
    actual: Documento,
    /// Páginas corregidas tal como estaban la última vez que se aprendió de ellas.
    #[serde(default)]
    aprendidas: Vec<Pagina>,
    #[serde(skip)]
    hechos: Vec<Pagina>,
    #[serde(skip)]
    deshechos: Vec<Pagina>,
}

/// Sitio de una palabra dentro del documento.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sitio {
    pub pagina: u32,
    pub bloque: String,
    /// Celda de la tabla, por su orden en `celdas`.
    pub celda: Option<usize>,
    pub linea: usize,
    pub palabra: usize,
}

/// Tipos que contienen texto corrido y se pueden intercambiar sin volver a leer.
pub fn es_texto(t: TipoBloque) -> bool {
    !matches!(t, TipoBloque::Tabla | TipoBloque::Imagen)
}

impl Editor {
    pub fn nuevo(doc: Documento) -> Self {
        Self { original: doc.clone(), actual: doc, aprendidas: Vec::new(), hechos: Vec::new(), deshechos: Vec::new() }
    }

    pub fn documento(&self) -> &Documento {
        &self.actual
    }

    pub fn pagina(&self, numero: u32) -> Option<&Pagina> {
        self.actual.paginas.iter().find(|p| p.numero == numero)
    }

    pub fn bloque(&self, pagina: u32, id: &str) -> Option<&Bloque> {
        self.pagina(pagina)?.bloques.iter().find(|b| b.id == id)
    }

    /// Indica si el usuario ha cambiado algo en la página desde que se reconoció.
    pub fn editada(&self, numero: u32) -> bool {
        self.pagina(numero) != self.original.paginas.iter().find(|p| p.numero == numero)
    }

    /// Añade una página recién reconocida, o sustituye la que había.
    pub fn poner_pagina(&mut self, pagina: Pagina) {
        // Lo que se podía deshacer en esa página ya no corresponde a lo que hay.
        self.hechos.retain(|p| p.numero != pagina.numero);
        self.deshechos.retain(|p| p.numero != pagina.numero);
        self.aprendidas.retain(|p| p.numero != pagina.numero);
        for doc in [&mut self.original, &mut self.actual] {
            match doc.paginas.binary_search_by_key(&pagina.numero, |p| p.numero) {
                Ok(i) => doc.paginas[i] = pagina.clone(),
                Err(i) => doc.paginas.insert(i, pagina.clone()),
            }
        }
    }

    /// Aplica un repaso de todo el documento, pero solo a las páginas sin tocar.
    pub fn repasar(&mut self, repaso: impl FnOnce(&mut Documento)) {
        let mut nuevo = self.actual.clone();
        repaso(&mut nuevo);
        for p in nuevo.paginas {
            let tocada = self.editada(p.numero) || self.hechos.iter().any(|h| h.numero == p.numero);
            if !tocada && self.pagina(p.numero) != Some(&p) {
                self.poner_pagina(p);
            }
        }
    }

    /// Cambia una página y apunta cómo estaba para poder deshacer.
    fn cambiar<T>(&mut self, numero: u32, cambio: impl FnOnce(&mut Pagina) -> Option<T>) -> Option<T> {
        let pagina = self.actual.paginas.iter_mut().find(|p| p.numero == numero)?;
        let antes = pagina.clone();
        let resultado = cambio(pagina);
        if resultado.is_none() {
            *pagina = antes;
        } else if *pagina != antes {
            self.hechos.push(antes);
            if self.hechos.len() > MAX_DESHACER {
                self.hechos.remove(0);
            }
            self.deshechos.clear();
        }
        resultado
    }

    fn cambiar_bloque<T>(&mut self, pagina: u32, id: &str, cambio: impl FnOnce(&mut Bloque) -> Option<T>) -> Option<T> {
        self.cambiar(pagina, |p| cambio(p.bloques.iter_mut().find(|b| b.id == id)?))
    }

    /// Deshace el último cambio y devuelve la página afectada.
    pub fn deshacer(&mut self) -> Option<u32> {
        let p = self.hechos.pop()?;
        let otra = self.reponer(p)?;
        let numero = otra.numero;
        self.deshechos.push(otra);
        Some(numero)
    }

    pub fn rehacer(&mut self) -> Option<u32> {
        let p = self.deshechos.pop()?;
        let otra = self.reponer(p)?;
        let numero = otra.numero;
        self.hechos.push(otra);
        Some(numero)
    }

    fn reponer(&mut self, p: Pagina) -> Option<Pagina> {
        let actual = self.actual.paginas.iter_mut().find(|q| q.numero == p.numero)?;
        Some(std::mem::replace(actual, p))
    }

    pub fn se_puede_deshacer(&self) -> bool {
        !self.hechos.is_empty()
    }

    pub fn se_puede_rehacer(&self) -> bool {
        !self.deshechos.is_empty()
    }

    /// Cambia el tipo de un bloque. De texto a tabla o al revés hay que volver a
    /// leer la zona y usar [`poner_zona`](Self::poner_zona); aquí una tabla que pasa
    /// a texto conserva sus celdas como renglones.
    pub fn cambiar_tipo(&mut self, pagina: u32, id: &str, tipo: TipoBloque, nivel: Option<u8>) -> bool {
        self.cambiar_bloque(pagina, id, |b| {
            if tipo == TipoBloque::Tabla && b.tabla.is_none() {
                return None;
            }
            if tipo != TipoBloque::Tabla
                && let Some(t) = b.tabla.take()
            {
                b.lineas = t.celdas.into_iter().flat_map(|c| c.lineas).collect();
            }
            b.tipo = tipo;
            b.nivel = (tipo == TipoBloque::Titulo).then(|| nivel.or(b.nivel).unwrap_or(2));
            b.confianza = 1.0;
            Some(())
        })
        .is_some()
    }

    /// Escribe el texto de un bloque sin tabla, con un renglón por línea.
    pub fn escribir(&mut self, pagina: u32, id: &str, texto: &str) -> bool {
        self.cambiar_bloque(pagina, id, |b| {
            if b.tabla.is_some() {
                return None;
            }
            escribir(&mut b.lineas, texto, b.caja);
            Some(())
        })
        .is_some()
    }

    pub fn escribir_celda(&mut self, pagina: u32, id: &str, celda: usize, texto: &str) -> bool {
        self.cambiar_bloque(pagina, id, |b| {
            let c = b.tabla.as_mut()?.celdas.get_mut(celda)?;
            escribir(&mut c.lineas, texto, c.caja);
            Some(())
        })
        .is_some()
    }

    /// Cambia la cuadrícula de una tabla. Devuelve las celdas que conviene volver a
    /// leer, como [`cambiar_tabla`].
    pub fn cambiar_tabla(&mut self, pagina: u32, id: &str, cambio: CambioTabla) -> Result<Vec<usize>, &'static str> {
        let mut error = "el bloque no es una tabla";
        self.cambiar_bloque(pagina, id, |b| {
            let origen = (b.caja.x, b.caja.y);
            cambiar_tabla(b.tabla.as_mut()?, origen, cambio).map_err(|e| error = e).ok()
        })
        .ok_or(error)
    }

    pub fn borrar(&mut self, pagina: u32, id: &str) -> bool {
        self.cambiar(pagina, |p| {
            let i = p.bloques.iter().position(|b| b.id == id)?;
            p.bloques.remove(i);
            Some(())
        })
        .is_some()
    }

    /// Adelanta (`-1`) o atrasa (`1`) un bloque en el orden de lectura.
    pub fn mover_orden(&mut self, pagina: u32, id: &str, pasos: i32) -> bool {
        self.cambiar(pagina, |p| {
            let i = p.bloques.iter().position(|b| b.id == id)?;
            let j = i.checked_add_signed(pasos as isize).filter(|&j| j < p.bloques.len())?;
            let b = p.bloques.remove(i);
            p.bloques.insert(j, b);
            Some(())
        })
        .is_some()
    }

    /// Pone lo leído en una zona, que pueden ser varios bloques. Véase [`poner_zona`].
    ///
    /// Las palabras que otros bloques tenían en ella pasan a ser de los nuevos: así se
    /// divide o se junta texto dibujando un recuadro.
    pub fn poner_zona(&mut self, pagina: u32, zona: &Rect, en_lugar_de: Option<&str>, nuevos: Vec<Bloque>, controles: Option<Vec<Control>>) -> Vec<String> {
        self.cambiar(pagina, |p| {
            // Si el bloque ya no está, se ha quitado mientras se leía.
            if en_lugar_de.is_some_and(|id| p.bloques.iter().all(|b| b.id != id)) {
                return None;
            }
            Some(poner_zona(p, zona, en_lugar_de, nuevos, controles))
        })
        .unwrap_or_default()
    }

    /// Pone el texto leído de nuevo en unas celdas, buscadas por su caja.
    ///
    /// Forma parte del cambio que las dividió: se deshace con él. Las que ya no están
    /// o no se han podido leer se quedan como estaban.
    pub fn poner_celdas(&mut self, pagina: u32, id: &str, leidas: Vec<(Rect, Vec<Linea>)>) -> bool {
        let bloque = self.actual.paginas.iter_mut().find(|p| p.numero == pagina).and_then(|p| p.bloques.iter_mut().find(|b| b.id == id));
        let Some(t) = bloque.and_then(|b| b.tabla.as_mut()) else { return false };
        let mut puestas = false;
        for (caja, lineas) in leidas.into_iter().filter(|(_, l)| !l.is_empty()) {
            if let Some(c) = t.celdas.iter_mut().find(|c| c.caja == caja) {
                c.lineas = lineas;
                puestas = true;
            }
        }
        puestas
    }

    /// Cambia el texto de una tabla por el que se ha vuelto a leer con sus mismas líneas.
    pub fn poner_tabla(&mut self, pagina: u32, id: &str, nueva: Tabla) -> bool {
        self.cambiar_bloque(pagina, id, |b| {
            let t = b.tabla.as_mut()?;
            let igual = t.celdas.len() == nueva.celdas.len() && t.celdas.iter().zip(&nueva.celdas).all(|(a, b)| a.caja == b.caja);
            igual.then(|| *t = nueva)
        })
        .is_some()
    }

    fn palabra_mut<'a>(p: &'a mut Pagina, s: &Sitio) -> Option<&'a mut Palabra> {
        let b = p.bloques.iter_mut().find(|b| b.id == s.bloque)?;
        let lineas = match s.celda {
            Some(c) => &mut b.tabla.as_mut()?.celdas.get_mut(c)?.lineas,
            None => &mut b.lineas,
        };
        lineas.get_mut(s.linea)?.palabras.get_mut(s.palabra)
    }

    pub fn palabra(&self, s: &Sitio) -> Option<&Palabra> {
        self.linea(s)?.palabras.get(s.palabra)
    }

    /// Línea en la que está una palabra, para enseñarla con su contexto.
    pub fn linea(&self, s: &Sitio) -> Option<&ce_modelo::Linea> {
        let b = self.bloque(s.pagina, &s.bloque)?;
        let lineas = match s.celda {
            Some(c) => &b.tabla.as_ref()?.celdas.get(c)?.lineas,
            None => &b.lineas,
        };
        lineas.get(s.linea)
    }

    /// Palabras que conviene repasar, en orden de lectura.
    pub fn dudosas(&self) -> Vec<Sitio> {
        let mut salida = Vec::new();
        for p in &self.actual.paginas {
            // El texto de dentro de las fotos no se exporta como texto.
            for b in p.bloques.iter().filter(|b| b.tipo != TipoBloque::Imagen) {
                let sueltas = b.lineas.iter().enumerate().map(|(i, l)| (None, i, l));
                let celdas = b.tabla.iter().flat_map(|t| t.celdas.iter().enumerate());
                let de_celda = celdas.flat_map(|(c, celda)| celda.lineas.iter().enumerate().map(move |(i, l)| (Some(c), i, l)));
                for (celda, linea, l) in sueltas.chain(de_celda) {
                    for (palabra, _) in l.palabras.iter().enumerate().filter(|(_, w)| w.es_dudosa()) {
                        salida.push(Sitio { pagina: p.numero, bloque: b.id.clone(), celda, linea, palabra });
                    }
                }
            }
        }
        salida
    }

    /// Da por buena una palabra, corrigiéndola si `texto` es distinto. Vacío la borra.
    pub fn revisar_palabra(&mut self, s: &Sitio, texto: &str) -> bool {
        let texto = texto.trim();
        self.cambiar(s.pagina, |p| {
            let w = Self::palabra_mut(p, s)?;
            w.confianza = 1.0;
            if w.texto != texto {
                w.texto = texto.into();
                w.texto_ocr = None;
            }
            // Si ha escrito varias palabras o ninguna, hay que rehacer la línea.
            if texto.split_whitespace().count() != 1 {
                let b = p.bloques.iter_mut().find(|b| b.id == s.bloque)?;
                let (lineas, caja) = match s.celda {
                    Some(c) => {
                        let c = b.tabla.as_mut()?.celdas.get_mut(c)?;
                        (&mut c.lineas, c.caja)
                    }
                    None => (&mut b.lineas, b.caja),
                };
                let texto = texto_editable(lineas);
                escribir(lineas, &texto, caja);
            }
            Some(())
        })
        .is_some()
    }

    /// Lo que hay que enseñar a la IA: cómo estaba y cómo ha quedado.
    ///
    /// Del texto digital solo cuentan los tipos de bloque: si se cambia una
    /// palabra que estaba bien leída, es otra redacción y no un error de lectura.
    pub fn correcciones(&self) -> Option<(Documento, Documento)> {
        let (mut antes, mut despues) = (self.original.clone(), self.actual.clone());
        for p in &mut antes.paginas {
            if let Some(a) = self.aprendidas.iter().find(|a| a.numero == p.numero) {
                p.clone_from(a);
            }
        }
        let cambiadas: Vec<u32> = antes.paginas.iter().filter(|p| self.pagina(p.numero) != Some(p)).map(|p| p.numero).collect();
        antes.paginas.retain(|p| cambiadas.contains(&p.numero));
        despues.paginas.retain(|p| cambiadas.contains(&p.numero));
        for (a, d) in antes.paginas.iter().zip(&mut despues.paginas) {
            if a.origen == OrigenTexto::Digital {
                for b in &mut d.bloques {
                    if let Some(o) = a.bloques.iter().find(|o| o.id == b.id) {
                        (b.lineas, b.tabla) = (o.lineas.clone(), o.tabla.clone());
                    }
                }
            }
        }
        (!antes.paginas.is_empty()).then_some((antes, despues))
    }

    /// Marca lo corregido como aprendido, para no contarlo dos veces.
    pub fn dar_por_aprendido(&mut self) {
        self.aprendidas = self.actual.paginas.iter().filter(|p| self.editada(p.numero)).cloned().collect();
    }
}

fn id_libre(p: &Pagina) -> String {
    (1..).map(|n| format!("p{}-n{n}", p.numero)).find(|id| p.bloques.iter().all(|b| b.id != *id)).expect("hay infinitos")
}

/// Quita de los demás bloques las palabras que caen en `zona`. Devuelve la posición
/// del primero que se ha quedado vacío, que desaparece, o la siguiente al primero recortado.
fn quitar_palabras(p: &mut Pagina, zona: &Rect, salvo: Option<&str>) -> Option<usize> {
    let mut sitio = None;
    let mut i = 0;
    while i < p.bloques.len() {
        let b = &mut p.bloques[i];
        let fuera = |r: &Rect| !zona.contiene(r.centro());
        let ajeno = Some(b.id.as_str()) != salvo && b.tipo != TipoBloque::Imagen;
        let recortable = ajeno && b.palabras().any(|w| !fuera(&w.caja));
        if !recortable {
            i += 1;
            continue;
        }
        for lineas in std::iter::once(&mut b.lineas).chain(b.tabla.iter_mut().flat_map(|t| &mut t.celdas).map(|c| &mut c.lineas)) {
            for l in lineas.iter_mut() {
                l.palabras.retain(|w| fuera(&w.caja));
                l.caja = Rect::envolver(l.palabras.iter().map(|w| &w.caja)).unwrap_or(l.caja);
            }
            lineas.retain(|l| !l.palabras.is_empty());
        }
        if b.palabras().next().is_none() {
            p.bloques.remove(i);
            sitio.get_or_insert(i);
        } else {
            if b.tabla.is_none() {
                let caja = Rect::envolver(b.lineas.iter().map(|l| &l.caja)).unwrap_or(b.caja);
                // Lo nuevo va antes si se ha llevado el principio del bloque.
                let principio = caja.y > b.caja.y + 1.0 && zona.centro().1 < caja.y;
                b.caja = caja;
                sitio.get_or_insert(if principio { i } else { i + 1 });
            }
            i += 1;
        }
    }
    sitio
}

#[cfg(test)]
mod muestras {
    use ce_modelo::*;

    pub fn linea(texto: &str, y: f32) -> Linea {
        let mut x = 0.0;
        let palabras: Vec<Palabra> = texto
            .split(' ')
            .map(|t| {
                let caja = Rect { x, y, ancho: 6.0 * t.chars().count() as f32, alto: 10.0 };
                x = caja.derecha() + 4.0;
                Palabra { texto: t.into(), caja, confianza: 0.5, estilo: None, texto_ocr: None }
            })
            .collect();
        Linea { caja: Rect::envolver(palabras.iter().map(|p| &p.caja)).unwrap(), palabras }
    }

    pub fn tabla(filas: &[&[&str]]) -> Tabla {
        let (nf, nc) = (filas.len(), filas[0].len());
        let mut celdas = Vec::new();
        for (f, fila) in filas.iter().enumerate() {
            for (c, texto) in fila.iter().enumerate() {
                let mut l = linea(texto, 20.0 * f as f32 + 5.0);
                l.caja.x += 50.0 * c as f32;
                l.palabras.iter_mut().for_each(|p| p.caja.x += 50.0 * c as f32);
                celdas.push(Celda {
                    fila: f as u32,
                    columna: c as u32,
                    filas_unidas: 1,
                    columnas_unidas: 1,
                    caja: Rect { x: 50.0 * c as f32, y: 20.0 * f as f32, ancho: 50.0, alto: 20.0 },
                    alineacion: Alineacion::Izquierda,
                    lineas: vec![l],
                });
            }
        }
        Tabla { filas: nf as u32, columnas: nc as u32, con_bordes: true, anchos: vec![50.0; nc], altos: vec![20.0; nf], celdas }
    }

    pub fn bloque(id: &str, tipo: TipoBloque, lineas: Vec<Linea>) -> Bloque {
        Bloque {
            id: id.into(),
            tipo,
            tipo_detectado: None,
            caja: Rect::envolver(lineas.iter().map(|l| &l.caja)).unwrap_or_default(),
            confianza: 0.9,
            nivel: None,
            alineacion: Alineacion::Izquierda,
            lineas,
            tabla: None,
            archivo_imagen: None,
        }
    }

    pub fn documento(bloques: Vec<Bloque>) -> Documento {
        let pagina = Pagina {
            numero: 1,
            ancho: 600.0,
            alto: 800.0,
            origen: OrigenTexto::Ocr,
            enderezado: Enderezado::default(),
            columnas: 1,
            bloques,
            controles: vec![], error: None,
        };
        Documento { version_formato: VERSION_FORMATO, archivo: "a.pdf".into(), idioma: "es".into(), paginas: vec![pagina] }
    }
}

#[cfg(test)]
mod pruebas {
    use super::muestras::*;
    use super::*;

    fn editor() -> Editor {
        let parrafo = bloque("p1-b1", TipoBloque::Parrafo, vec![linea("uno dos", 0.0), linea("tres cuatro", 15.0), linea("cinco", 30.0)]);
        Editor::nuevo(documento(vec![parrafo, bloque("p1-b2", TipoBloque::Parrafo, vec![linea("final", 60.0)])]))
    }

    fn textos(e: &Editor) -> Vec<String> {
        e.pagina(1).unwrap().bloques.iter().map(|b| format!("{}:{}", b.id, unidas(b))).collect()
    }
    fn unidas(b: &Bloque) -> String {
        texto_editable(&b.lineas).replace('\n', "/")
    }

    #[test]
    fn deshacer_y_rehacer() {
        let mut e = editor();
        assert!(!e.editada(1) && e.correcciones().is_none());
        assert!(e.escribir(1, "p1-b2", "Final."));
        assert!(e.cambiar_tipo(1, "p1-b2", TipoBloque::Titulo, None));
        assert_eq!(e.bloque(1, "p1-b2").unwrap().nivel, Some(2));
        assert_eq!((e.deshacer(), e.deshacer(), e.deshacer()), (Some(1), Some(1), None));
        assert!(!e.editada(1));
        e.rehacer();
        assert_eq!(e.bloque(1, "p1-b2").unwrap().texto(), "Final.");
        assert!(!e.borrar(1, "no-existe") && !e.escribir(9, "p1-b2", "x"));
        assert!(e.se_puede_rehacer());
        e.borrar(1, "p1-b1");
        assert!(!e.se_puede_rehacer());
    }

    #[test]
    fn un_recuadro_divide_un_parrafo() {
        for (y, esperado) in [
            (0.0, ["p1-n1:nuevo", "p1-b1:tres cuatro/cinco", "p1-b2:final"]),
            (30.0, ["p1-b1:uno dos/tres cuatro", "p1-n1:nuevo", "p1-b2:final"]),
        ] {
            let mut e = editor();
            let nuevo = bloque("", TipoBloque::Titulo, vec![linea("nuevo", y)]);
            assert_eq!(e.poner_zona(1, &zona(y, 10.0), None, vec![nuevo], None), ["p1-n1"]);
            assert_eq!(textos(&e), esperado);
        }
    }

    fn zona(y: f32, alto: f32) -> Rect {
        Rect { x: 0.0, y, ancho: 200.0, alto }
    }

    #[test]
    fn agrandar_un_bloque_absorbe_al_vecino() {
        let mut e = editor();
        let todo = bloque("", TipoBloque::Parrafo, vec![linea("todo", 0.0)]);
        assert_eq!(e.poner_zona(1, &zona(0.0, 90.0), Some("p1-b1"), vec![todo.clone()], None), ["p1-b1"]);
        assert_eq!(textos(&e), ["p1-b1:todo"]);
        // Si se ha quitado mientras se leía, no vuelve.
        e.borrar(1, "p1-b1");
        assert!(e.poner_zona(1, &zona(0.0, 90.0), Some("p1-b1"), vec![todo], None).is_empty());
    }

    #[test]
    fn una_imagen_leida_como_texto_da_varios_bloques() {
        let foto = |y: f32, alto: f32| Bloque { caja: zona(y, alto), ..bloque("", TipoBloque::Imagen, vec![]) };
        let titulo = |id: &str, y: f32| Bloque { nivel: Some(3), ..bloque(id, TipoBloque::Titulo, vec![linea("otro", y)]) };
        let mut e = Editor::nuevo(documento(vec![
            titulo("p1-b1", 0.0),
            Bloque { id: "p1-b2".into(), ..foto(20.0, 100.0) },
            Bloque { id: "p1-b3".into(), ..foto(90.0, 10.0) },
            bloque("p1-b4", TipoBloque::Parrafo, vec![linea("final", 200.0)]),
        ]));
        let nuevos = vec![
            Bloque { nivel: None, ..titulo("", 20.0) },
            bloque("", TipoBloque::Parrafo, vec![linea("cuerpo", 40.0)]),
            // Lo que hay dentro de la foto pequeña, que se queda.
            bloque("", TipoBloque::Parrafo, vec![linea("rótulo", 90.0)]),
        ];
        let hueco = Control { tipo: ce_modelo::TipoControl::Hueco, caja: zona(60.0, 10.0), nombre: String::new(), valor: String::new(), marcado: false, confianza: 1.0 };
        let ids = e.poner_zona(1, &zona(18.0, 104.0), None, nuevos, Some(vec![hueco.clone(), hueco]));
        assert_eq!(ids, ["p1-n1", "p1-n2"]);
        assert_eq!(textos(&e), ["p1-b1:otro", "p1-n1:otro", "p1-n2:cuerpo", "p1-b3:", "p1-b4:final"]);
        assert_eq!(e.bloque(1, "p1-n1").unwrap().nivel, Some(3));
        assert_eq!(e.pagina(1).unwrap().controles.len(), 1);
        e.deshacer();
        assert_eq!(textos(&e).len(), 4);
    }

    #[test]
    fn las_celdas_leidas_forman_parte_del_cambio() {
        let con_tabla = |t| Bloque { caja: zona(0.0, 40.0), tabla: Some(t), ..bloque("t", TipoBloque::Tabla, vec![]) };
        let mut e = Editor::nuevo(documento(vec![con_tabla(tabla(&[&["1ABDON", "x"], &["2", "y"]]))]));
        let leer = e.cambiar_tabla(1, "t", CambioTabla::Trazar { eje: Eje::Columnas, en: 7.0, desde: 0.0, hasta: 40.0 }).unwrap();
        let celdas = |e: &Editor| e.bloque(1, "t").unwrap().tabla.clone().unwrap().celdas;
        let caja = celdas(&e)[leer[1]].caja;
        assert!(e.poner_celdas(1, "t", vec![(caja, vec![linea("ABDON", 5.0)]), (Rect::default(), vec![linea("no", 0.0)])]));
        assert_eq!(celdas(&e)[1].texto(), "ABDON");
        e.deshacer();
        assert_eq!((celdas(&e).len(), celdas(&e)[0].texto()), (4, "1ABDON".into()));
        // Una tabla leída con otras líneas llega tarde y no se pone.
        assert!(!e.poner_tabla(1, "t", tabla(&[&["a", "b", "c"]])));
        assert!(e.poner_tabla(1, "t", tabla(&[&["a", "b"], &["c", "d"]])));
    }

    #[test]
    fn repaso_de_dudosas() {
        let mut e = editor();
        let dudas = e.dudosas();
        assert_eq!(dudas.len(), 6);
        assert!(e.revisar_palabra(&dudas[0], "UNO"));
        assert!(e.revisar_palabra(&dudas[1], "dos"));
        assert!(e.revisar_palabra(&dudas[2], "tres y"));
        assert_eq!(unidas(e.bloque(1, "p1-b1").unwrap()), "UNO dos/tres y cuatro/cinco");
        assert_eq!(e.dudosas().len(), 3);
        let (antes, despues) = e.correcciones().unwrap();
        assert_eq!((antes.paginas.len(), despues.paginas.len()), (1, 1));
        e.dar_por_aprendido();
        assert!(e.correcciones().is_none());
    }

    #[test]
    fn el_texto_digital_no_ensena_palabras() {
        let mut doc = documento(vec![bloque("p1-b1", TipoBloque::Parrafo, vec![linea("enero", 0.0)])]);
        doc.paginas[0].origen = OrigenTexto::Digital;
        let mut e = Editor::nuevo(doc);
        e.escribir(1, "p1-b1", "febrero");
        let (_, despues) = e.correcciones().unwrap();
        assert_eq!(despues.paginas[0].bloques[0].texto(), "enero");
        assert_eq!(e.documento().texto(), "febrero");
    }

    #[test]
    fn el_repaso_respeta_lo_editado() {
        let mut e = editor();
        let mut otra = e.pagina(1).unwrap().clone();
        otra.numero = 2;
        e.poner_pagina(otra);
        e.escribir(1, "p1-b2", "mío");
        e.repasar(|d| d.paginas.iter_mut().flat_map(|p| &mut p.bloques).for_each(|b| b.tipo = TipoBloque::Pie));
        assert_eq!(e.pagina(1).unwrap().bloques[0].tipo, TipoBloque::Parrafo);
        assert_eq!(e.pagina(2).unwrap().bloques[0].tipo, TipoBloque::Pie);
        assert!(!e.editada(2));
    }

    #[test]
    fn tabla_a_texto_y_guardado() {
        let mut b = bloque("p1-b1", TipoBloque::Tabla, vec![]);
        b.tabla = Some(tabla(&[&["a", "b"], &["c", "d"]]));
        let mut e = Editor::nuevo(documento(vec![b]));
        assert!(e.escribir_celda(1, "p1-b1", 3, "D mayúscula"));
        assert!(e.cambiar_tabla(1, "p1-b1", CambioTabla::BorrarFila(0)).is_ok());
        let copia: Editor = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
        assert_eq!(copia.documento(), e.documento());
        assert!(e.cambiar_tipo(1, "p1-b1", TipoBloque::Parrafo, None));
        assert_eq!(e.bloque(1, "p1-b1").unwrap().palabras().count(), 3);
        assert!(!e.cambiar_tipo(1, "p1-b1", TipoBloque::Tabla, None));
    }
}
