//! Volver a leer una zona sabiendo qué es: lo que marca una persona o lo que se ha
//! aprendido de ella en otro documento igual.

use crate::{ErrorNucleo, Nucleo, PaginaPreparada, en_blanco, recortar};
use ce_aprendizaje::{ClaseZona, ZonaAprendida};
use ce_estructura::imagen::{Segmento, buscar_casillas, buscar_segmentos};
use ce_estructura::{
    EntradaPagina, TipoZona, Zona, agrupar_en_lineas, bloque_en_zona, completar_controles, con_rejilla, montar, palabras_partidas, repartir, texto_en_zona,
};
use ce_modelo::{Bloque, Control, Linea, Pagina, Palabra, Rect, Tabla, TipoBloque};
use image::{Rgb, RgbImage, imageops};

/// Lo que hay en una zona. Los bloques no llevan identificador.
#[derive(Debug, Clone, PartialEq)]
pub struct ZonaLeida {
    pub bloques: Vec<Bloque>,
    /// Huecos y casillas, solo si se ha leído como formulario.
    pub controles: Option<Vec<Control>>,
}

/// Trozo de una página, con algo de margen para no cortar las letras que tocan el borde.
struct Recorte {
    imagen: RgbImage,
    caja: Rect,
}

impl PaginaPreparada {
    fn medidas(&self) -> (f32, f32) {
        (self.imagen.width() as f32 / self.escala, self.imagen.height() as f32 / self.escala)
    }

    fn recorte(&self, zona: &Rect) -> Recorte {
        let (ancho, alto) = self.medidas();
        let a = zona.ampliar(8.0);
        let caja = Rect::desde_bordes(a.x.max(0.0), a.y.max(0.0), a.derecha().min(ancho), a.abajo().min(alto));
        Recorte { imagen: recortar(&self.imagen, &caja.escalar(self.escala)), caja }
    }

    fn segmentos(&self, r: &Recorte) -> Vec<Segmento> {
        let hallados = buscar_segmentos(&r.imagen, self.escala * 72.0).into_iter();
        hallados.map(|s| s.escalar(1.0 / self.escala).desplazar(r.caja.x, r.caja.y)).collect()
    }

    fn casillas(&self, r: &Recorte, zona: &Rect) -> Vec<Control> {
        let hallados = buscar_casillas(&r.imagen, self.escala * 72.0).into_iter();
        let mover = |c: Rect| Rect { x: c.x + r.caja.x, y: c.y + r.caja.y, ..c };
        hallados.map(|c| Control { caja: mover(c.caja.escalar(1.0 / self.escala)), ..c }).filter(|c| zona.contiene(c.caja.centro())).collect()
    }
}

impl Nucleo {
    /// Lee solo una zona, en puntos de la página enderezada, como un bloque del tipo pedido.
    ///
    /// Es para las zonas que dibuja o cambia una persona, y para releer un dato que
    /// no salió bien. El bloque no lleva identificador.
    pub fn leer_zona(&self, pagina: &PaginaPreparada, zona: Rect, tipo: TipoBloque) -> Result<Bloque, ErrorNucleo> {
        let recorte = pagina.recorte(&zona);
        let palabras = self.palabras_en(pagina, &zona, &recorte)?;
        let segmentos = if tipo == TipoBloque::Tabla { pagina.segmentos(&recorte) } else { Vec::new() };
        Ok(bloque_en_zona(tipo, zona, palabras, &segmentos))
    }

    /// Vuelve a leer una zona sabiendo qué hay en ella.
    ///
    /// Como texto o como formulario puede dar varios bloques; de otra clase, da uno.
    pub fn leer_zona_como(&self, pagina: &PaginaPreparada, zona: Rect, clase: ClaseZona) -> Result<ZonaLeida, ErrorNucleo> {
        let tipo = match clase {
            ClaseZona::Bloque(tipo) => return Ok(ZonaLeida { bloques: vec![self.leer_zona(pagina, zona, tipo)?], controles: None }),
            c => c,
        };
        let recorte = pagina.recorte(&zona);
        let palabras = self.palabras_en(pagina, &zona, &recorte)?;
        let zonas = if palabras.is_empty() { Vec::new() } else { self.zonas_de(pagina)?.to_vec() };
        let (ancho, alto) = pagina.medidas();
        if tipo == ClaseZona::Texto {
            return Ok(ZonaLeida { bloques: texto_en_zona(zona, (ancho, alto), palabras, zonas), controles: None });
        }
        // Un impreso escaneado puede haber pasado entero por una imagen.
        let zonas = zonas.into_iter().filter(|z| z.tipo != TipoZona::Imagen && z.caja.dentro_de(&zona) > 0.5).collect();
        let segmentos = pagina.segmentos(&recorte);
        let bloques = montar(EntradaPagina { ancho, alto, palabras, zonas, segmentos: segmentos.clone(), imagenes: Vec::new() }).bloques;
        let mut controles = Vec::new();
        completar_controles(&mut controles, pagina.casillas(&recorte, &zona), &segmentos, &bloques, ancho);
        controles.retain(|c| zona.contiene(c.caja.centro()));
        Ok(ZonaLeida { bloques, controles: Some(controles) })
    }

    /// Vuelve a leer una tabla sin cambiar ninguna de sus líneas ni sus celdas unidas.
    pub fn releer_tabla(&self, pagina: &PaginaPreparada, caja: Rect, tabla: &Tabla) -> Result<Tabla, ErrorNucleo> {
        let palabras = self.palabras_en(pagina, &caja, &pagina.recorte(&caja))?;
        let mut nueva = tabla.clone();
        let partidas = palabras_partidas(&nueva, &palabras);
        repartir(&mut nueva, palabras);
        let cajas: Vec<Rect> = partidas.iter().map(|&i| nueva.celdas[i].caja).collect();
        for (i, lineas) in partidas.into_iter().zip(self.leer_celdas(pagina, &cajas)?) {
            if !lineas.is_empty() {
                nueva.celdas[i].lineas = lineas;
            }
        }
        Ok(nueva)
    }

    /// Lee unas celdas una a una, sin ver lo que hay al otro lado de sus bordes.
    pub fn leer_celdas(&self, pagina: &PaginaPreparada, cajas: &[Rect]) -> Result<Vec<Vec<Linea>>, ErrorNucleo> {
        cajas.iter().map(|c| self.leer_celda(pagina, c)).collect()
    }

    fn leer_celda(&self, pagina: &PaginaPreparada, celda: &Rect) -> Result<Vec<Linea>, ErrorNucleo> {
        if !pagina.palabras.is_empty() {
            return Ok(agrupar_en_lineas(pagina.palabras.iter().filter(|p| celda.contiene(p.caja.centro())).cloned().collect()));
        }
        // Un poco menos que la celda, para no coger sus propios bordes.
        let caja = celda.ampliar(-0.8);
        if caja.ancho < 2.0 || caja.alto < 2.0 {
            return Ok(Vec::new());
        }
        let recorte = recortar(&pagina.imagen, &caja.escalar(pagina.escala));
        if en_blanco(&recorte) {
            return Ok(Vec::new());
        }
        // El detector de texto necesita papel alrededor.
        let margen = (8.0 * pagina.escala) as u32;
        let mut hoja = RgbImage::from_pixel(recorte.width() + 2 * margen, recorte.height() + 2 * margen, papel(&recorte));
        imageops::replace(&mut hoja, &recorte, i64::from(margen), i64::from(margen));
        let mut palabras = self.leer(&hoja, pagina.escala)?;
        let m = margen as f32 / pagina.escala;
        for p in &mut palabras {
            (p.caja.x, p.caja.y) = (p.caja.x + caja.x - m, p.caja.y + caja.y - m);
        }
        if self.config.corregir {
            self.perfil().corregir_palabras(&mut palabras);
            ce_campos::comprobar_linea(&mut palabras);
        }
        Ok(agrupar_en_lineas(palabras))
    }

    fn palabras_en(&self, pagina: &PaginaPreparada, zona: &Rect, recorte: &Recorte) -> Result<Vec<Palabra>, ErrorNucleo> {
        let dentro = |p: &Palabra| zona.contiene(p.caja.centro());
        let mut palabras: Vec<Palabra> = pagina.palabras.iter().filter(|p| dentro(p)).cloned().collect();
        if palabras.is_empty() && !en_blanco(&recorte.imagen) {
            palabras = self.leer(&recorte.imagen, pagina.escala)?;
            palabras.iter_mut().for_each(|p| (p.caja.x, p.caja.y) = (p.caja.x + recorte.caja.x, p.caja.y + recorte.caja.y));
            // Al leer de nuevo, las cajas bailan un poco: lo del borde no se pierde.
            let margen = zona.ampliar(2.0);
            palabras.retain(|p| margen.contiene(p.caja.centro()));
            if self.config.corregir {
                self.perfil().corregir_palabras(&mut palabras);
                ce_campos::comprobar_linea(&mut palabras);
            }
        }
        Ok(palabras)
    }

    fn zonas_de<'a>(&self, pagina: &'a PaginaPreparada) -> Result<&'a [Zona], ErrorNucleo> {
        if pagina.zonas.get().is_none() {
            let detectadas = self.detector()?.detectar(&pagina.imagen)?;
            let _ = pagina.zonas.set(detectadas.into_iter().map(|z| Zona { caja: z.caja.escalar(1.0 / pagina.escala), ..z }).collect());
        }
        Ok(pagina.zonas.get().expect("se acaban de buscar"))
    }
}

/// Tono del papel: el de un píxel claro del recorte.
fn papel(recorte: &RgbImage) -> Rgb<u8> {
    let luz = |p: &Rgb<u8>| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]);
    let mut muestra: Vec<Rgb<u8>> = recorte.pixels().step_by(7).copied().collect();
    muestra.sort_by_key(luz);
    muestra.get(muestra.len() * 3 / 4).copied().unwrap_or(Rgb([255; 3]))
}

/// Repite en una página recién montada lo que se marcó en otra igual.
///
/// No vuelve a usar el OCR: reparte de otra manera las palabras ya leídas.
pub(crate) fn repetir(pagina: &mut Pagina, aprendidas: &[ZonaAprendida], segmentos: &[Segmento]) {
    let hoja = Rect { x: 0.0, y: 0.0, ancho: pagina.ancho, alto: pagina.alto };
    for z in aprendidas.iter().filter(|z| z.caja.dentro_de(&hoja) > 0.8) {
        if z.clase == ClaseZona::Formulario {
            ce_edicion::poner_controles(pagina, z.controles.iter().cloned());
            continue;
        }
        // En otro documento, la misma tabla puede tener más o menos filas.
        let hallada = pagina
            .bloques
            .iter()
            .filter(|b| b.tipo == TipoBloque::Tabla && (b.caja.y - z.caja.y).abs() < 25.0)
            .filter(|b| b.caja.solape_x(&z.caja) > 0.5 * b.caja.ancho.max(z.caja.ancho))
            .max_by(|a, b| a.caja.interseccion(&z.caja).total_cmp(&b.caja.interseccion(&z.caja)));
        let caja = match (&z.rejilla, hallada) {
            (Some(_), Some(b)) => Rect::desde_bordes(z.caja.x, b.caja.y.min(z.caja.y), z.caja.derecha(), b.caja.abajo()),
            _ => z.caja,
        };
        let palabras: Vec<Palabra> = pagina.bloques.iter().flat_map(Bloque::palabras).filter(|p| caja.contiene(p.caja.centro())).cloned().collect();
        // Si aquí no hay nada, el documento no era tan igual.
        if palabras.is_empty() && z.clase != ClaseZona::Bloque(TipoBloque::Imagen) {
            continue;
        }
        let bloques = match (z.clase, &z.rejilla) {
            (ClaseZona::Bloque(tipo), Some(r)) if r.xs.len() > 1 && r.ys.len() > 1 => {
                let (sitio, tabla) = match hallada.and_then(|b| Some((b.caja, b.tabla.clone()?))) {
                    Some(h) => h,
                    None => match bloque_en_zona(tipo, caja, palabras.clone(), segmentos) {
                        Bloque { caja, tabla: Some(t), .. } => (caja, t),
                        _ => continue,
                    },
                };
                let (caja, tabla) = con_rejilla(&tabla, sitio, &r.xs, &r.ys, &r.uniones, palabras);
                let base = bloque_en_zona(tipo, caja, Vec::new(), &[]);
                vec![Bloque { caja, tabla: Some(tabla), ..base }]
            }
            (ClaseZona::Bloque(tipo), _) => vec![bloque_en_zona(tipo, caja, palabras, segmentos)],
            _ => texto_en_zona(caja, (pagina.ancho, pagina.alto), palabras, Vec::new()),
        };
        ce_edicion::poner_zona(pagina, &caja, None, bloques, None);
    }
}
