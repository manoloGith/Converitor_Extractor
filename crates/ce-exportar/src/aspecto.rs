//! Aspecto de la página medido en su imagen: letra, colores, líneas y fondos.
//!
//! El OCR dice qué pone y dónde; aquí se completa cómo está escrito, para que
//! los documentos exportados se parezcan al original.

use crate::imagenes::recortar;
use crate::metricas::{self, FUENTES};
use ce_estructura::imagen::{Segmento, buscar_segmentos};
use ce_modelo::{Bloque, Documento, Estilo, Linea, Pagina, Palabra, Rect, TipoBloque};
use image::{Rgb, RgbImage};
use std::collections::HashSet;

pub type Color = [u8; 3];

/// Una página con su aspecto.
pub struct PaginaVista {
    /// Todas las palabras llevan estilo, también las que vienen del OCR.
    pub pagina: Pagina,
    /// Líneas de base de los renglones, por la posición de su caja.
    bases: Vec<(Rect, f32)>,
    /// Palabras subrayadas, por su caja.
    subrayadas: HashSet<[u32; 4]>,
    /// Líneas dibujadas que no son de una tabla ni un subrayado.
    pub reglas: Vec<Regla>,
    /// Firmas, logotipos y demás dibujos que no son de ningún bloque.
    pub sueltos: Vec<(Rect, RecorteImagen)>,
    /// Color de fondo de cada bloque, si no es el del papel.
    pub fondos: Vec<Option<Color>>,
    /// Color de fondo de las celdas de cada bloque.
    pub fondos_celdas: Vec<Vec<Option<Color>>>,
    /// Bordes dibujados (arriba, abajo, izquierda, derecha) de cada celda.
    pub bordes: Vec<Vec<[bool; 4]>>,
    /// Recortes de las imágenes, por la posición de su bloque.
    pub recortes: Vec<Option<RecorteImagen>>,
    /// Dibujo de toda la página sin su texto, en las que tienen fondo de color.
    pub fondo: Option<RecorteImagen>,
}

/// Línea recta dibujada en la página.
pub struct Regla {
    pub segmento: Segmento,
    pub color: Color,
}

pub struct RecorteImagen {
    pub datos: Vec<u8>,
    pub extension: &'static str,
}

fn clave(r: &Rect) -> [u32; 4] {
    [r.x, r.y, r.ancho, r.alto].map(f32::to_bits)
}

impl PaginaVista {
    /// Línea de base de un renglón.
    pub fn base(&self, linea: &Linea) -> f32 {
        let medida = self.bases.iter().find(|(r, _)| *r == linea.caja).map(|(_, b)| *b);
        medida.unwrap_or(linea.caja.y + 0.8 * linea.caja.alto)
    }

    pub fn esta_subrayada(&self, p: &Palabra) -> bool {
        self.subrayadas.contains(&clave(&p.caja))
    }
}

/// Lo que se mide de una palabra antes de comparar con el resto del documento.
struct Medida {
    /// Principio y anchura de la tinta.
    x: f32,
    ancho: f32,
    /// Altura de las mayúsculas, si la palabra permite medirla.
    altura: Option<f32>,
    grosor: f32,
    color: Color,
    /// Los trazos verticales están inclinados, como en la cursiva.
    inclinada: bool,
}

/// Mide el aspecto de todo el documento. `imagen` da la imagen de cada página.
pub fn medir<E>(
    doc: &Documento,
    mut imagen: impl FnMut(&Pagina) -> Result<Option<RgbImage>, E>,
) -> Result<Vec<PaginaVista>, E> {
    let mut vistas = Vec::with_capacity(doc.paginas.len());
    let mut medidas = Vec::with_capacity(doc.paginas.len());
    for pagina in &doc.paginas {
        let (vista, medida) = medir_pagina(pagina, imagen(pagina)?);
        vistas.push(vista);
        medidas.push(medida);
    }
    dar_estilo(&mut vistas, &medidas);
    Ok(vistas)
}

/// Renglones de un bloque, incluidos los de sus celdas.
fn renglones(b: &Bloque) -> impl Iterator<Item = &Linea> {
    b.lineas.iter().chain(b.tabla.iter().flat_map(|t| &t.celdas).flat_map(|c| &c.lineas))
}

fn medir_pagina(pagina: &Pagina, imagen: Option<RgbImage>) -> (PaginaVista, Vec<Vec<Medida>>) {
    let n = pagina.bloques.len();
    let mut copia = pagina.clone();
    if imagen.is_some() {
        // Lo que no se puede escribir bien se deja como imagen, con su texto como descripción.
        for b in copia.bloques.iter_mut().filter(|b| b.tabla.is_none() && !b.lineas.is_empty() && sin_escribir(b)) {
            b.tipo = TipoBloque::Imagen;
        }
    }
    let pagina = &copia;
    let mut v = PaginaVista {
        pagina: pagina.clone(),
        bases: Vec::new(),
        subrayadas: HashSet::new(),
        reglas: Vec::new(),
        sueltos: Vec::new(),
        fondos: vec![None; n],
        fondos_celdas: vec![Vec::new(); n],
        bordes: vec![Vec::new(); n],
        recortes: (0..n).map(|_| None).collect(),
        fondo: None,
    };
    let sin_imagen = |p: &Palabra| Medida { x: p.caja.x, ancho: p.caja.ancho, altura: None, grosor: 0.0, color: [0; 3], inclinada: false };
    let Some(imagen) = imagen else {
        return (v, pagina.bloques.iter().map(|b| b.palabras().map(sin_imagen).collect()).collect());
    };
    let escala = imagen.width() as f32 / pagina.ancho;
    let lineas = buscar_segmentos(&imagen, escala * 72.0).into_iter().map(|s| s.escalar(1.0 / escala)).collect();
    let lienzo = Lienzo { escala, imagen: &imagen, lineas };

    let mut medidas = Vec::with_capacity(n);
    for b in &pagina.bloques {
        let mut del_bloque = Vec::new();
        let celdas = b.tabla.iter().flat_map(|t| &t.celdas).flat_map(|c| c.lineas.iter().map(|l| (l, Some(&c.caja))));
        for (l, celda) in b.lineas.iter().map(|l| (l, None)).chain(celdas) {
            let (base, palabras) = lienzo.medir_linea(l, celda);
            v.bases.push((l.caja, base));
            del_bloque.extend(palabras);
        }
        medidas.push(del_bloque);
    }
    // Un texto que casi no se distingue del fondo se deja en la imagen.
    for (b, m) in v.pagina.bloques.iter_mut().zip(&medidas) {
        if b.tabla.is_none() && !b.lineas.is_empty() && b.palabras().all(|p| p.estilo.is_none()) && m.iter().all(|m| m.grosor == 0.0) {
            b.tipo = TipoBloque::Imagen;
        }
    }
    ajustar_cajas(&mut v, &medidas);
    let pagina = &v.pagina.clone();

    let papel = lienzo.color_de_fondo(&Rect { x: 0.0, y: 0.0, ancho: pagina.ancho, alto: pagina.alto }, 7);
    let distinto = |c: Color| (0..3).any(|i| c[i].abs_diff(papel[i]) > 16).then_some(c);
    for (i, b) in pagina.bloques.iter().enumerate() {
        if let Some(t) = &b.tabla {
            v.fondos_celdas[i] = t.celdas.iter().map(|c| distinto(lienzo.color_de_fondo(&c.caja.ampliar(-1.5), 2))).collect();
        } else if !b.lineas.is_empty() {
            // En un papel con manchas, el color que más se repite puede ser el de la letra.
            let letra = mediana(&mut medidas[i].iter().map(|m| luz(&Rgb(m.color))).collect::<Vec<_>>());
            let legible = |c: &Color| letra.is_none_or(|l| (luz(&Rgb(*c)) - l).abs() > 60.0);
            v.fondos[i] = distinto(lienzo.color_de_fondo(&b.caja, 1)).filter(legible);
        }
    }

    clasificar_segmentos(&mut v, &lienzo.lineas, &lienzo, papel);
    let sueltos = lienzo.dibujos_sueltos(&v, papel);
    let mayor = sueltos.iter().map(Rect::area).fold(0.0, f32::max);
    let limpiar = |zona: &Rect| {
        let mut limpia = imagen.clone();
        for l in pagina.bloques.iter().filter(|b| !es_dibujo(b)).flat_map(renglones) {
            if l.caja.interseccion(zona) > 0.0 {
                lienzo.borrar(&mut limpia, &l.caja);
            }
        }
        limpia
    };
    let hoja = Rect { x: 0.0, y: 0.0, ancho: pagina.ancho, alto: pagina.alto };
    // Demasiadas líneas sueltas son los contornos de una foto.
    if lienzo.tiene_fondo(pagina, papel) || mayor > 0.35 * hoja.area() || v.reglas.len() > 60 {
        v.fondo = comprimir(limpiar(&hoja));
        v.fondos.fill(None);
        v.fondos_celdas.iter_mut().for_each(|f| f.fill(None));
        v.bordes.iter_mut().for_each(|b| b.fill([false; 4]));
        v.reglas.clear();
        return (v, medidas);
    }
    // Una línea dentro de un dibujo ya sale en él.
    v.reglas.retain(|r| !sueltos.iter().any(|z| caja_de(&r.segmento).dentro_de(z) > 0.8));
    for zona in sueltos {
        let recorte = recortar(&limpiar(&zona), pagina, &zona);
        // Si al quitar el texto no queda nada, era solo texto.
        if let Some(r) = recorte.filter(|r| lienzo.queda_dibujo(r, &zona, papel)).and_then(comprimir) {
            v.sueltos.push((zona, r));
        }
    }
    for (i, b) in pagina.bloques.iter().enumerate().filter(|(_, b)| es_dibujo(b)) {
        // El texto de otros bloques que quede encima va aparte: se borra del dibujo.
        let encima: Vec<&Linea> = pagina.bloques.iter().filter(|o| !es_dibujo(o)).flat_map(renglones)
            .filter(|l| b.caja.contiene(l.caja.centro())).collect();
        let recorte = if encima.is_empty() {
            recortar(&imagen, pagina, &b.caja)
        } else {
            let mut limpia = imagen.clone();
            encima.iter().for_each(|l| lienzo.borrar(&mut limpia, &l.caja));
            recortar(&limpia, pagina, &b.caja)
        };
        v.recortes[i] = recorte.and_then(comprimir);
    }
    (v, medidas)
}

/// Ajusta las cajas del OCR, que son aproximadas, a la tinta de cada palabra.
fn ajustar_cajas(v: &mut PaginaVista, medidas: &[Vec<Medida>]) {
    let mut bases = Vec::with_capacity(v.bases.len());
    let mut medida_base = v.bases.iter();
    for (b, medidas) in v.pagina.bloques.iter_mut().zip(medidas) {
        let celdas = b.tabla.iter_mut().flat_map(|t| &mut t.celdas).flat_map(|c| &mut c.lineas);
        let mut medidas = medidas.iter();
        for l in b.lineas.iter_mut().chain(celdas) {
            for (p, m) in l.palabras.iter_mut().zip(medidas.by_ref()) {
                if p.estilo.is_none() {
                    (p.caja.x, p.caja.ancho) = (m.x, m.ancho);
                }
            }
            let x = l.palabras.iter().map(|p| p.caja.x).fold(f32::MAX, f32::min);
            let derecha = l.palabras.iter().map(|p| p.caja.derecha()).fold(f32::MIN, f32::max);
            if derecha > x {
                (l.caja.x, l.caja.ancho) = (x, derecha - x);
            }
            bases.extend(medida_base.next().map(|(_, base)| (l.caja, *base)));
        }
    }
    v.bases = bases;
}

/// Caja de una línea dibujada, sin grosor.
fn caja_de(s: &Segmento) -> Rect {
    if s.horizontal {
        Rect { x: s.desde, y: s.posicion, ancho: s.hasta - s.desde, alto: 0.1 }
    } else {
        Rect { x: s.posicion, y: s.desde, ancho: 0.1, alto: s.hasta - s.desde }
    }
}

/// Texto en vertical o que el OCR no ha entendido.
fn sin_escribir(b: &Bloque) -> bool {
    let vertical = |p: &Palabra| {
        let limite = if p.texto.chars().count() >= 3 { 1.5 } else { 6.0 };
        p.caja.alto > limite * p.caja.ancho
    };
    let (total, verticales) = b.palabras().fold((0, 0), |(t, v), p| (t + 1, v + usize::from(vertical(p))));
    let mut confianzas: Vec<f32> = b.palabras().map(|p| p.confianza).collect();
    verticales * 2 > total || mediana(&mut confianzas).is_some_and(|c| c < 0.2)
}

/// Bloques que se exportan como imagen.
pub fn es_dibujo(b: &Bloque) -> bool {
    matches!(b.tipo, TipoBloque::Imagen | TipoBloque::Sello | TipoBloque::Formula)
}

/// PNG para dibujos de pocos colores y JPEG para fotos y escaneados.
fn comprimir(imagen: RgbImage) -> Option<RecorteImagen> {
    use image::codecs::{jpeg::JpegEncoder, png::PngEncoder};
    let colores: HashSet<Rgb<u8>> = imagen.pixels().step_by(5).copied().take(200_000).collect();
    let mut datos = Vec::new();
    let (extension, hecho) = if colores.len() < 300 {
        ("png", imagen.write_with_encoder(PngEncoder::new(&mut datos)))
    } else {
        ("jpeg", imagen.write_with_encoder(JpegEncoder::new_with_quality(&mut datos, 88)))
    };
    hecho.ok().map(|()| RecorteImagen { datos, extension })
}

struct Lienzo<'a> {
    imagen: &'a RgbImage,
    escala: f32,
    /// Líneas dibujadas en la página.
    lineas: Vec<Segmento>,
}

fn luz(p: &Rgb<u8>) -> f32 {
    0.3 * f32::from(p[0]) + 0.59 * f32::from(p[1]) + 0.11 * f32::from(p[2])
}

fn mediana(v: &mut [f32]) -> Option<f32> {
    let medio = v.len() / 2;
    (!v.is_empty()).then(|| *v.select_nth_unstable_by(medio, f32::total_cmp).1)
}

impl Lienzo<'_> {
    /// Zona en píxeles: desde y hasta, sin salirse de la imagen.
    fn pixeles(&self, r: &Rect) -> (u32, u32, u32, u32) {
        let (w, h) = self.imagen.dimensions();
        let p = |v: f32, tope: u32| ((v * self.escala).max(0.0) as u32).min(tope);
        (p(r.x, w), p(r.y, h), p(r.derecha(), w), p(r.abajo(), h))
    }

    /// Mide la línea de base de un renglón y el aspecto de sus palabras.
    ///
    /// `celda` es la de la tabla en la que está, para no medir sus bordes.
    fn medir_linea(&self, linea: &Linea, celda: Option<&Rect>) -> (f32, Vec<Medida>) {
        let e = self.escala;
        let alto = linea.caja.alto;
        let mut margen = Rect { x: linea.caja.x - 0.4 * alto, ancho: linea.caja.ancho + 0.8 * alto, ..linea.caja };
        if let Some(c) = celda.map(|c| c.ampliar(-1.5)).filter(|c| c.dentro_de(&margen) < 1.0 && c.solape_x(&margen) > 0.0 && c.solape_y(&margen) > 0.5 * alto) {
            margen = Rect::desde_bordes(margen.x.max(c.x), margen.y.max(c.y), margen.derecha().min(c.derecha()), margen.abajo().min(c.abajo()));
        }
        let (x0, y0, x1, y1) = self.pixeles(&margen);
        let sin_medir = || {
            let palabras = linea.palabras.iter().map(|p| Medida { x: p.caja.x, ancho: p.caja.ancho, altura: None, grosor: 0.0, color: [0; 3], inclinada: false });
            (linea.caja.y + 0.8 * alto, palabras.collect())
        };
        let (w, h) = ((x1.saturating_sub(x0)) as usize, (y1.saturating_sub(y0)) as usize);
        if w < 4 || h < 4 {
            return sin_medir();
        }
        let luces: Vec<f32> = (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))).map(|(x, y)| luz(self.imagen.get_pixel(x, y))).collect();
        let (papel, tinta) = papel_y_tinta(&luces);
        if (papel - tinta).abs() < 25.0 {
            return sin_medir();
        }
        // De 0 (papel) a 1 (tinta).
        let mut peso: Vec<f32> = luces.iter().map(|&v| ((v - papel) / (tinta - papel)).clamp(0.0, 1.0)).collect();
        // El borde de un recuadro no es parte de la letra.
        self.en_lineas((x0, y0, w, h), alto, |i| peso[i] = 0.0);
        let hay = |x: usize, y: usize| peso[y * w + x] > 0.5;

        // La línea de base es donde más baja la cantidad de tinta entre dos filas.
        let filas: Vec<f32> = (0..h).map(|y| (0..w).filter(|&x| hay(x, y)).count() as f32).collect();
        let caida = |y: usize| filas[y - 1] - filas.get(y).copied().unwrap_or(0.0) + 0.5 * (filas[y.saturating_sub(2)] - filas.get(y + 1).copied().unwrap_or(0.0));
        let base = (h * 11 / 20..=h).filter(|&y| y > 1).max_by(|&a, &b| caida(a).total_cmp(&caida(b))).unwrap_or(h * 4 / 5);
        let base = (y0 as f32 + base as f32) / e;

        let medidas = linea.palabras.iter().enumerate().map(|(i, p)| {
            // Hasta la mitad del hueco con la palabra de al lado.
            let izquierda = i.checked_sub(1).map_or(margen.x, |j| (linea.palabras[j].caja.derecha() + p.caja.x) / 2.0);
            let derecha = linea.palabras.get(i + 1).map_or(margen.derecha(), |q| (p.caja.derecha() + q.caja.x) / 2.0);
            let holgura = 0.35 * alto;
            let a = ((izquierda.max(p.caja.x - holgura) * e) as usize).saturating_sub(x0 as usize).min(w);
            let b = ((derecha.min(p.caja.derecha() + holgura) * e) as usize).saturating_sub(x0 as usize).clamp(a, w);
            let columnas: Vec<usize> = (a..b)
                // Una columna llena de arriba abajo es el borde de un recuadro.
                .filter(|&x| (1..=h * 9 / 10).contains(&(0..h).filter(|&y| hay(x, y)).count()))
                .collect();
            let (Some(&primera), Some(&ultima)) = (columnas.first(), columnas.last()) else {
                return Medida { x: p.caja.x, ancho: p.caja.ancho, altura: None, grosor: 0.0, color: [0; 3], inclinada: false };
            };
            // Con mayúsculas acentuadas o solo letras bajas no se sabe dónde acaba la letra.
            let medible = !p.texto.contains(['Á', 'É', 'Í', 'Ó', 'Ú', 'Ü', 'Ñ', '(', '/', '"'])
                && p.texto.contains(|c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || "bdhkl".contains(c));
            let techo = (0..h).find(|&y| (primera..=ultima).any(|x| hay(x, y)));
            // Si toca el borde de la zona es una raya o la letra de otro renglón.
            let altura = techo.filter(|t| medible && *t > 1).map(|t| base - (y0 as f32 + t as f32) / e).filter(|a| *a > 0.0);
            let (mut area, mut borde) = (0.0f32, 0.0f32);
            let mut colores = [const { Vec::new() }; 3];
            for y in 1..h {
                for x in primera.max(1)..=ultima {
                    let v = peso[y * w + x];
                    area += v;
                    borde += (v - peso[y * w + x - 1]).abs() + (v - peso[(y - 1) * w + x]).abs();
                    if v > 0.85 {
                        let px = self.imagen.get_pixel(x0 + x as u32, y0 + y as u32);
                        (0..3).for_each(|k| colores[k].push(f32::from(px[k])));
                    }
                }
            }
            // Un trazo largo de grosor g tiene 2/g de borde por cada píxel de tinta.
            let grosor = if borde > 0.0 { 2.0 * area / (borde * 0.785) / e } else { 0.0 };
            let color = colores.map(|mut c| mediana(&mut c).unwrap_or(0.0) as u8);
            // Al deshacer la inclinación de la letra, los palos quedan en pocas columnas.
            let nitidez = |pendiente: f32| -> f32 {
                let mut suma = vec![0.0f32; w + h];
                for y in 0..h {
                    for x in primera..=ultima {
                        let corrida = x as f32 + pendiente * y as f32;
                        suma[(corrida as usize).min(w + h - 1)] += peso[y * w + x];
                    }
                }
                suma.windows(2).map(|p| (p[1] - p[0]).powi(2)).sum()
            };
            let inclinada = p.texto.chars().count() >= 4 && nitidez(0.23) > 0.72 * nitidez(0.0);
            Medida { x: (x0 as usize + primera) as f32 / e, ancho: (ultima + 1 - primera) as f32 / e, altura, grosor, color, inclinada }
        });
        (base, medidas.collect())
    }

    /// Color más habitual de una zona, mirando uno de cada `paso` píxeles.
    fn color_de_fondo(&self, r: &Rect, paso: usize) -> Color {
        let (x0, y0, x1, y1) = self.pixeles(r);
        let mut veces = std::collections::HashMap::new();
        for y in (y0..y1).step_by(paso) {
            for x in (x0..x1).step_by(paso) {
                let p = self.imagen.get_pixel(x, y).0;
                let grupo: &mut (u32, [u32; 3]) = veces.entry(p.map(|c| c / 12)).or_default();
                grupo.0 += 1;
                (0..3).for_each(|k| grupo.1[k] += u32::from(p[k]));
            }
        }
        veces.values().max_by_key(|g| g.0).map_or([255; 3], |(n, suma)| suma.map(|s| (s / n) as u8))
    }

    /// Si buena parte de la página tiene color o dibujo fuera de sus imágenes y tablas.
    fn tiene_fondo(&self, pagina: &Pagina, papel: Color) -> bool {
        let de_color = |p: Color| {
            let (min, max) = (p.iter().min().unwrap_or(&0), p.iter().max().unwrap_or(&0));
            max - min > 50 || *max < 130
        };
        if de_color(papel) {
            return true;
        }
        let zonas: Vec<Rect> = pagina.bloques.iter().filter(|b| es_dibujo(b) || b.tabla.is_some()).map(|b| b.caja).collect();
        let paso = (self.imagen.width() / 150).max(1);
        let (mut total, mut color) = (0u32, 0u32);
        for y in (0..self.imagen.height()).step_by(paso as usize) {
            for x in (0..self.imagen.width()).step_by(paso as usize) {
                let punto = (x as f32 / self.escala, y as f32 / self.escala);
                // El borde de un escaneado suele llevar sombras.
                let borde = punto.0.min(pagina.ancho - punto.0) < 0.03 * pagina.ancho
                    || punto.1.min(pagina.alto - punto.1) < 0.03 * pagina.alto;
                if borde || zonas.iter().any(|z| z.contiene(punto)) {
                    continue;
                }
                total += 1;
                let vecinos = [(0, 0), (paso / 3, 0), (0, paso / 3), (paso / 3, paso / 3)];
                // La letra es fina: solo cuentan las manchas.
                color += u32::from(vecinos.iter().all(|(dx, dy)| {
                    let (x, y) = ((x + dx).min(self.imagen.width() - 1), (y + dy).min(self.imagen.height() - 1));
                    de_color(self.imagen.get_pixel(x, y).0)
                }));
            }
        }
        total > 0 && color * 100 > total * 12
    }

    /// Color de una línea dibujada: el más alejado del papel junto a su centro.
    fn color_de_linea(&self, s: &Segmento, papel: Color) -> Color {
        let mut canales = [const { Vec::new() }; 3];
        let (w, h) = self.imagen.dimensions();
        for i in 1..20 {
            let a = (s.desde + (s.hasta - s.desde) * i as f32 / 20.0) * self.escala;
            let vecinos = (-3..=3).map(|d| {
                let b = s.posicion * self.escala + d as f32;
                let (x, y) = if s.horizontal { (a, b) } else { (b, a) };
                self.imagen.get_pixel((x.max(0.0) as u32).min(w - 1), (y.max(0.0) as u32).min(h - 1)).0
            });
            let lejos = |c: &Color| (0..3).map(|k| u32::from(c[k].abs_diff(papel[k]))).sum::<u32>();
            if let Some(c) = vecinos.max_by_key(lejos) {
                (0..3).for_each(|k| canales[k].push(f32::from(c[k])));
            }
        }
        canales.map(|mut c| mediana(&mut c).unwrap_or(0.0) as u8)
    }

    /// Zonas con tinta que no es texto, ni tabla, ni imagen, ni línea: firmas,
    /// logotipos, recuadros de color.
    fn dibujos_sueltos(&self, v: &PaginaVista, papel: Color) -> Vec<Rect> {
        const LADO: f32 = 3.0;
        let p = &v.pagina;
        let (columnas, filas) = ((p.ancho / LADO) as usize, (p.alto / LADO) as usize);
        let mut tinta = vec![false; columnas * filas];
        let px = (LADO * self.escala) as u32;
        for f in 0..filas {
            for c in 0..columnas {
                let (x0, y0) = ((c as f32 * LADO * self.escala) as u32, (f as f32 * LADO * self.escala) as u32);
                let mut distintos = 0;
                for y in (y0..(y0 + px).min(self.imagen.height())).step_by(2) {
                    for x in (x0..(x0 + px).min(self.imagen.width())).step_by(2) {
                        let q = self.imagen.get_pixel(x, y).0;
                        distintos += u32::from((0..3).any(|k| q[k].abs_diff(papel[k]) > 60));
                    }
                }
                tinta[f * columnas + c] = distintos * 8 * 4 > px * px;
            }
        }
        let mut quitar = |r: Rect| {
            let limite = |v: f32, tope: usize| ((v / LADO).max(0.0) as usize).min(tope);
            for f in limite(r.y, filas)..limite(r.abajo() + LADO, filas) {
                for c in limite(r.x, columnas)..limite(r.derecha() + LADO, columnas) {
                    tinta[f * columnas + c] = false;
                }
            }
        };
        for b in &p.bloques {
            if es_dibujo(b) {
                quitar(b.caja.ampliar(3.0));
            } else if b.tabla.is_some() {
                // Lo que haya dibujado dentro de una celda grande sí cuenta.
                for c in b.tabla.iter().flat_map(|t| &t.celdas) {
                    let r = &c.caja;
                    if r.ancho < 50.0 || r.alto < 50.0 {
                        quitar(r.ampliar(2.0));
                    } else {
                        for (x, y, ancho, alto) in [(r.x, r.y, r.ancho, 0.1), (r.x, r.abajo(), r.ancho, 0.1), (r.x, r.y, 0.1, r.alto), (r.derecha(), r.y, 0.1, r.alto)] {
                            quitar(Rect { x, y, ancho, alto }.ampliar(3.0));
                        }
                    }
                }
            }
            renglones(b).for_each(|l| quitar(l.caja.ampliar(2.0)));
        }
        v.reglas.iter().for_each(|r| quitar(caja_de(&r.segmento).ampliar(1.5)));

        // Une las celdas vecinas, saltando huecos de hasta dos.
        let mut zonas = Vec::new();
        let mut pendientes = Vec::new();
        for inicio in 0..tinta.len() {
            if !std::mem::take(&mut tinta[inicio]) {
                continue;
            }
            pendientes.push(inicio);
            let (mut zona, mut cuantas) = (None::<Rect>, 0);
            while let Some(i) = pendientes.pop() {
                cuantas += 1;
                let (f, c) = (i / columnas, i % columnas);
                let r = Rect { x: c as f32 * LADO, y: f as f32 * LADO, ancho: LADO, alto: LADO };
                zona = Some(zona.map_or(r, |z| z.union(&r)));
                for g in f.saturating_sub(3)..(f + 4).min(filas) {
                    for d in c.saturating_sub(3)..(c + 4).min(columnas) {
                        if std::mem::take(&mut tinta[g * columnas + d]) {
                            pendientes.push(g * columnas + d);
                        }
                    }
                }
            }
            let Some(z) = zona else { continue };
            // Las manchas y las sombras del borde del escáner no son dibujos.
            let del_borde = z.x < 4.0 || z.y < 4.0 || z.derecha() > p.ancho - 7.0 || z.abajo() > p.alto - 7.0;
            let fina = z.ancho < 8.0 || z.alto < 8.0;
            let grande = z.area() > 0.1 * p.ancho * p.alto;
            if cuantas >= 10 && !fina && (!del_borde || grande) {
                zonas.push(z.ampliar(2.0));
            }
        }
        zonas
    }

    /// Recorre los píxeles de una zona, dada por su esquina, su ancho y su alto, que son de una
    /// línea dibujada: el lado de un recuadro y no el palo de una letra.
    fn en_lineas(&self, (x0, y0, w, h): (u32, u32, usize, usize), alto: f32, mut hacer: impl FnMut(usize)) {
        let grosor = (0.7 * self.escala).ceil() as i64;
        for s in self.lineas.iter().filter(|s| s.hasta - s.desde > 1.5 * alto) {
            let (origen_a, origen_b, tope_a, tope_b) = if s.horizontal { (y0, x0, h, w) } else { (x0, y0, w, h) };
            let fija = (s.posicion * self.escala) as i64 - i64::from(origen_a);
            let recorta = |v: f32| ((v * self.escala) as i64 - i64::from(origen_b)).clamp(0, tope_b as i64) as usize;
            for a in (fija - grosor).max(0)..(fija + grosor + 1).min(tope_a as i64) {
                for b in recorta(s.desde)..recorta(s.hasta) {
                    hacer(if s.horizontal { a as usize * w + b } else { b * w + a as usize });
                }
            }
        }
    }

    /// Si en el recorte de una zona hay algo más que líneas rectas, que van aparte.
    fn queda_dibujo(&self, recorte: &RgbImage, zona: &Rect, papel: Color) -> bool {
        let (w, h) = (recorte.width() as usize, recorte.height() as usize);
        let mut tinta: Vec<bool> = recorte.pixels().map(|q| (0..3).any(|k| q.0[k].abs_diff(papel[k]) > 60)).collect();
        let (x0, y0, ..) = self.pixeles(zona);
        self.en_lineas((x0, y0, w, h), 10.0, |i| tinta[i] = false);
        tinta.iter().filter(|t| **t).count() * 250 > w * h
    }

    /// Borra el texto de una zona y rellena cada letra con lo que tiene a los lados.
    ///
    /// Las líneas dibujadas se respetan: son los recuadros de los formularios.
    fn borrar(&self, imagen: &mut RgbImage, r: &Rect) {
        let alto = r.alto;
        let r = r.ampliar(0.15 * alto);
        let (x0, y0, x1, y1) = self.pixeles(&r);
        let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
        if w < 4 || h < 4 {
            return;
        }
        let luces: Vec<f32> = (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))).map(|(x, y)| luz(self.imagen.get_pixel(x, y))).collect();
        let (papel, tinta) = papel_y_tinta(&luces);
        let es_tinta: Vec<bool> = luces.iter().map(|v| (v - papel) / (tinta - papel) > 0.2).collect();
        // Se ensancha un poco para llevarse el borde difuminado de las letras.
        let m = (0.8 * self.escala).ceil() as usize;
        let mut tapar = vec![false; w * h];
        for (i, _) in es_tinta.iter().enumerate().filter(|(_, t)| **t) {
            let (x, y) = (i % w, i / w);
            for v in y.saturating_sub(m)..(y + m + 1).min(h) {
                tapar[v * w + x.saturating_sub(m)..v * w + (x + m + 1).min(w)].fill(true);
            }
        }
        self.en_lineas((x0, y0, w, h), alto, |i| tapar[i] = false);
        for y in 0..h {
            let mut x = 0;
            while x < w {
                if !tapar[y * w + x] {
                    x += 1;
                    continue;
                }
                let fin = (x..w).find(|&k| !tapar[y * w + k]).unwrap_or(w);
                let color = |x: usize| imagen.get_pixel(x0 + x as u32, y0 + y as u32).0;
                let papel = [papel as u8; 3];
                let izquierda = if x > 0 { color(x - 1) } else if fin < w { color(fin) } else { papel };
                let derecha = if fin < w { color(fin) } else { izquierda };
                for k in x..fin {
                    let f = (k - x + 1) as f32 / (fin - x + 1) as f32;
                    let mezcla = std::array::from_fn(|c| (f32::from(izquierda[c]) * (1.0 - f) + f32::from(derecha[c]) * f) as u8);
                    imagen.put_pixel(x0 + k as u32, y0 + y as u32, Rgb(mezcla));
                }
                x = fin;
            }
        }
    }
}

/// Luz del papel, que es la más habitual, y de la tinta, que es la más alejada
/// de ella: la letra también puede ser clara sobre un fondo oscuro.
fn papel_y_tinta(luces: &[f32]) -> (f32, f32) {
    let mut orden = luces.to_vec();
    orden.sort_unstable_by(f32::total_cmp);
    let papel = orden[orden.len() / 2];
    let (oscuro, claro) = (orden[orden.len() / 50], orden[orden.len() - 1 - orden.len() / 50]);
    (papel, if papel - oscuro >= claro - papel { oscuro } else { claro })
}

/// Reparte las líneas dibujadas entre bordes de tabla, subrayados y separadores.
fn clasificar_segmentos(v: &mut PaginaVista, segmentos: &[Segmento], lienzo: &Lienzo, papel: Color) {
    // Parte de un lado, de `a` a `b`, que cubren las líneas dibujadas.
    let cubierto = |horizontal: bool, posicion: f32, a: f32, b: f32| {
        let suma: f32 = segmentos
            .iter()
            .filter(|s| s.horizontal == horizontal && (s.posicion - posicion).abs() < 3.5)
            .map(|s| (s.hasta.min(b) - s.desde.max(a)).max(0.0))
            .sum();
        suma > 0.6 * (b - a)
    };
    for (i, b) in v.pagina.bloques.iter().enumerate() {
        let Some(t) = &b.tabla else { continue };
        v.bordes[i] = t.celdas.iter().map(|c| {
            let r = &c.caja;
            if t.con_bordes {
                return [true; 4];
            }
            [
                cubierto(true, r.y, r.x, r.derecha()),
                cubierto(true, r.abajo(), r.x, r.derecha()),
                cubierto(false, r.x, r.y, r.abajo()),
                cubierto(false, r.derecha(), r.y, r.abajo()),
            ]
        }).collect();
    }
    let bloques = &v.pagina.bloques;
    let hoja = (v.pagina.ancho, v.pagina.alto);
    let escaneada = bloques.iter().flat_map(Bloque::palabras).any(|p| p.confianza < 1.0);
    let escrito = Rect::envolver(bloques.iter().map(|b| &b.caja)).unwrap_or_default().ampliar(5.0);
    let mut reglas = Vec::new();
    let mut subrayadas = HashSet::new();
    for s in segmentos {
        let r = caja_de(s);
        if bloques.iter().any(|b| (b.tabla.is_some() || es_dibujo(b)) && r.dentro_de(&b.caja.ampliar(4.0)) > 0.7) {
            continue;
        }
        // Las bases de las letras de un renglón algo curvado parecen una línea corta.
        let en_texto = s.horizontal && bloques.iter().flat_map(renglones).any(|l| {
            let altura = (s.posicion - l.caja.y) / l.caja.alto;
            (0.1..0.75).contains(&altura) && l.caja.solape_x(&r) > 0.5 * r.ancho
                || altura < 1.1 && altura > 0.1 && r.ancho < 2.5 * l.caja.alto && l.caja.solape_x(&r) > 0.5 * r.ancho
                // Los remates de una letra de máquina se tocan justo en la línea de base.
                || (s.posicion - v.base(l)).abs() < 0.1 * l.caja.alto && r.ancho < 0.6 * l.caja.ancho && l.caja.solape_x(&r) > 0.9 * r.ancho
        });
        if en_texto {
            continue;
        }
        let encima: Vec<&Palabra> = bloques.iter().flat_map(renglones)
            .filter(|l| s.horizontal && s.posicion > l.caja.y + 0.6 * l.caja.alto && s.posicion < l.caja.abajo() + 0.2 * l.caja.alto)
            .flat_map(|l| &l.palabras)
            .filter(|p| p.caja.solape_x(&r) > 0.7 * p.caja.ancho)
            .collect();
        let con_texto = Rect::envolver(encima.iter().map(|p| &p.caja)).map_or(0.0, |c| c.solape_x(&r));
        // El lado de un recuadro tiene otra línea en alguna punta.
        let de_recuadro = segmentos.iter().any(|o| {
            o.horizontal != s.horizontal
                && (o.posicion - s.desde).abs().min((o.posicion - s.hasta).abs()) < 3.0
                && o.desde < s.posicion + 3.0 && o.hasta > s.posicion - 3.0
        });
        let trazo_de_letra = !s.horizontal && !de_recuadro
            && bloques.iter().any(|b| !b.lineas.is_empty() && r.dentro_de(&b.caja) > 0.8);
        // Sombras y dobleces del papel: en los bordes o sueltas fuera de lo escrito.
        let al_borde = {
            let (posicion, lado) = if s.horizontal { (s.posicion, hoja.1) } else { (s.posicion, hoja.0) };
            posicion.min(lado - posicion) < 0.025 * lado
        };
        let suelta = !escrito.contiene(r.centro()) && (!s.horizontal || r.ancho < 40.0);
        if escaneada && !de_recuadro && (al_borde || suelta) {
            continue;
        }
        if con_texto > 0.8 * r.ancho && s.horizontal && !de_recuadro {
            subrayadas.extend(encima.iter().map(|p| clave(&p.caja)));
        } else if trazo_de_letra {
            // Una raya vertical en medio de un texto es un trazo de letra o suciedad.
        } else {
            reglas.push(Regla { segmento: *s, color: tinta(lienzo.color_de_linea(s, papel)) });
        }
    }
    v.reglas = reglas;
    v.subrayadas = subrayadas;
}

/// Tamaño de letra y error relativo al suponer una fuente.
///
/// Compara la anchura medida de cada palabra con la que tendría.
fn ajustar(palabras: &[(&str, f32)], fuente: &str, negrita: bool) -> Option<(f32, f32)> {
    let mut tamanos: Vec<f32> = palabras
        .iter()
        // La tinta no llega a los bordes de la primera y la última letra.
        .filter_map(|(t, medido)| Some(medido / (metricas::ancho(t, fuente, negrita)? - 0.1)))
        .collect();
    let tamano = mediana(&mut tamanos)?;
    let mut errores: Vec<f32> = tamanos.iter().map(|t| (t / tamano - 1.0).abs()).collect();
    Some((tamano, mediana(&mut errores)?))
}

/// Palabras que sirven para medir: las cortas y los signos tienen mucho error.
fn medibles<'a>(b: &'a Bloque, medidas: &[Medida]) -> Vec<(&'a str, f32)> {
    b.palabras()
        .zip(medidas)
        .filter(|(p, _)| p.texto.chars().count() >= 4 && p.texto.chars().all(char::is_alphanumeric) && p.confianza > 0.7)
        .map(|(p, m)| (p.texto.as_str(), m.ancho))
        .collect()
}

/// Da estilo a las palabras que no lo tienen, comparando todo el documento.
fn dar_estilo(vistas: &mut [PaginaVista], medidas: &[Vec<Vec<Medida>>]) {
    let sin_estilo = |b: &Bloque| b.palabras().any(|p| p.estilo.is_none());
    let bloques = || vistas.iter().zip(medidas).flat_map(|(v, m)| v.pagina.bloques.iter().zip(m));

    // Fuente del documento: la que mejor explica la anchura de sus palabras.
    let error_total = |fuente: &str| -> f32 {
        bloques().filter(|(b, _)| sin_estilo(b)).filter_map(|(b, m)| {
            let palabras = medibles(b, m);
            let (_, error) = ajustar(&palabras, fuente, false)?;
            (palabras.len() >= 5).then_some(error * palabras.len() as f32)
        }).sum()
    };
    let fuente_doc = FUENTES.into_iter().map(|f| (f, error_total(f))).min_by(|a, b| a.1.total_cmp(&b.1)).map_or(FUENTES[0], |f| f.0);

    // Grosor normal del trazo, para reconocer la negrita.
    let mut grosores: Vec<(f32, f32)> = bloques()
        .filter(|(b, _)| matches!(b.tipo, TipoBloque::Parrafo | TipoBloque::Lista | TipoBloque::Tabla) && sin_estilo(b))
        .filter_map(|(b, m)| Some((ajustar(&medibles(b, m), fuente_doc, false)?.0, m)))
        .flat_map(|(t, m)| m.iter().filter(|m| m.grosor > 0.0).map(move |m| (m.grosor, t)))
        .collect();
    grosores.sort_by(|a, b| (a.0 / a.1).total_cmp(&(b.0 / b.1)));
    let (grosor, tamano) = grosores.get(grosores.len() / 2).copied().unwrap_or((f32::MAX, 1.0));
    let trazo = Trazo { grosor, tamano };

    struct Letra {
        fuente: &'static str,
        tamano: f32,
        negritas: Vec<bool>,
        cursiva: bool,
        color: Color,
        peso: usize,
    }
    let mut letras: Vec<Vec<Option<Letra>>> = Vec::new();
    for (v, medidas) in vistas.iter().zip(medidas) {
        let de_pagina = v.pagina.bloques.iter().zip(medidas).map(|(b, m)| {
            if !sin_estilo(b) {
                return None;
            }
            let palabras = medibles(b, m);
            let altura = || {
                let mut altos: Vec<f32> = b.palabras().map(|p| p.caja.alto).collect();
                0.68 * mediana(&mut altos).unwrap_or(14.0)
            };
            let provisional = ajustar(&palabras, fuente_doc, false).map_or_else(altura, |a| a.0);
            let negritas = negritas(b, m, &trazo, provisional);
            let casi_todo = negritas.iter().filter(|n| **n).count() * 2 > negritas.len();
            let mut fuente = fuente_doc;
            let propia = ajustar(&palabras, fuente_doc, casi_todo);
            // Solo se aparta de la fuente del documento con pruebas claras.
            if palabras.len() >= 15 && let Some((_, error)) = propia {
                let otra = FUENTES.into_iter().filter_map(|f| Some((f, ajustar(&palabras, f, casi_todo)?.1))).min_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((f, e)) = otra && e < 0.7 * error {
                    fuente = f;
                }
            }
            let mut tamano = ajustar(&palabras, fuente, casi_todo).map_or_else(altura, |a| a.0);
            // Si la anchura y la altura no cuadran, la letra es estrecha o está
            // espaciada: manda la altura y la anchura se corrige al escribir.
            let mut alturas: Vec<f32> = m.iter().filter_map(|m| m.altura).collect();
            if b.tabla.is_none() && alturas.len() * 4 >= m.len() && let Some(a) = mediana(&mut alturas) {
                let por_altura = a / metricas::altura_mayuscula(fuente);
                if !(0.84..1.16).contains(&(tamano / por_altura)) {
                    tamano = por_altura;
                }
            }
            // Un rótulo con adornos parece más alto de lo que es.
            let mut altos: Vec<f32> = b.lineas.iter().map(|l| l.caja.alto).collect();
            let tope = mediana(&mut altos).unwrap_or(200.0);
            let tamano = tamano.min(tope).clamp(4.0, 200.0);
            let color = std::array::from_fn(|k| {
                let mut c: Vec<f32> = m.iter().filter(|m| m.grosor > 0.0).map(|m| f32::from(m.color[k])).collect();
                mediana(&mut c).unwrap_or(0.0) as u8
            });
            Some(Letra { fuente, tamano, negritas, cursiva: es_cursiva(b, m), color: tinta(color), peso: b.palabras().map(|p| p.texto.len()).sum() })
        });
        letras.push(de_pagina.collect());
    }

    // Los tamaños casi iguales son el mismo: en un escaneado nunca salen idénticos.
    let mut pesos: Vec<(f32, usize)> = letras.iter().flatten().flatten().map(|l| (l.tamano, l.peso)).collect();
    let mut tamanos: Vec<f32> = Vec::new();
    while let Some(centro) = pesos
        .iter()
        .map(|&(t, _)| (t, pesos.iter().filter(|(u, _)| (u / t - 1.0).abs() < 0.08).map(|p| p.1).sum::<usize>()))
        .max_by_key(|p| p.1)
        .map(|p| p.0)
    {
        tamanos.push(centro);
        pesos.retain(|(u, _)| (u / centro - 1.0).abs() >= 0.08);
    }

    for ((v, letras), medidas) in vistas.iter_mut().zip(letras).zip(medidas) {
        for ((b, letra), medidas) in v.pagina.bloques.iter_mut().zip(letras).zip(medidas) {
            if let Some(l) = letra {
                let comun = tamanos.iter().find(|t| (l.tamano / **t - 1.0).abs() < 0.08).copied().unwrap_or(l.tamano);
                let en_hexadecimal = |c: Color| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
                let color = en_hexadecimal(l.color);
                let por_renglon = tamanos_por_renglon(b, medidas, l.fuente, comun);
                for (((p, negrita), m), tamano) in b.palabras_mut().zip(l.negritas).zip(medidas).zip(por_renglon) {
                    let distancia: u32 = (0..3).map(|k| u32::from(tinta(m.color)[k].abs_diff(l.color[k]))).sum();
                    let propio = distancia > 110 && m.grosor > 0.0 && p.texto.chars().count() >= 3;
                    p.estilo.get_or_insert_with(|| Estilo {
                        fuente: l.fuente.into(),
                        tamano: (tamano * 2.0).round() / 2.0,
                        negrita,
                        cursiva: l.cursiva,
                        color: if propio { en_hexadecimal(tinta(m.color)) } else { color.clone() },
                    });
                }
            }
            nombrar_fuentes(b);
        }
    }
}

/// Tamaño de cada palabra: el del bloque, salvo en los renglones que son
/// claramente mayores o menores, como en un rótulo. En una tabla tienen que serlo mucho
/// más, para que las celdas no salgan desiguales por un error de medida.
fn tamanos_por_renglon(b: &Bloque, medidas: &[Medida], fuente: &str, comun: f32) -> Vec<f32> {
    let mut medidas = medidas.iter();
    let mut salida = Vec::with_capacity(medidas.len());
    for l in renglones(b) {
        let n = l.palabras.len();
        let suyas: Vec<&Medida> = medidas.by_ref().take(n).collect();
        let mut alturas: Vec<f32> = suyas.iter().filter_map(|m| m.altura).collect();
        let letras: usize = l.palabras.iter().map(|p| p.texto.chars().count()).sum();
        // Con una sola palabra acentuada no hay altura: se calcula por su anchura.
        let mut anchos: Vec<f32> = l.palabras.iter().zip(&suyas)
            .filter(|(p, _)| p.texto.chars().count() >= 4 && p.texto.chars().all(char::is_alphanumeric))
            .filter_map(|(p, m)| Some(m.ancho / (metricas::ancho(&p.texto, fuente, false)? - 0.1)))
            .collect();
        let propio = mediana(&mut alturas).map(|a| (a / metricas::altura_mayuscula(fuente)).min(l.caja.alto))
            .or_else(|| mediana(&mut anchos).map(|a| a.min(0.8 * l.caja.alto)));
        let parecidos = if b.tabla.is_some() { 0.5..1.8 } else { 0.75..1.3 };
        let distinto = propio.filter(|t| letras >= 4 && !parecidos.contains(&(t / comun)));
        salida.extend(std::iter::repeat_n(distinto.unwrap_or(comun), n));
    }
    salida
}

/// Cambia las fuentes del PDF que Word no tendrá por la más parecida que sí.
fn nombrar_fuentes(b: &mut Bloque) {
    let mut elegidas: Vec<(String, String)> = Vec::new();
    for p in b.palabras() {
        let Some(e) = &p.estilo else { continue };
        if elegidas.iter().any(|(f, _)| *f == e.fuente) {
            continue;
        }
        let nombre = metricas::nombre_en_word(&e.fuente).unwrap_or_else(|| {
            let palabras: Vec<(&str, f32)> = b.palabras()
                .filter(|q| q.estilo.as_ref().is_some_and(|x| x.fuente == e.fuente) && q.texto.chars().count() >= 3)
                .map(|q| (q.texto.as_str(), q.caja.ancho))
                .collect();
            FUENTES.into_iter()
                .filter_map(|f| Some((f, ajustar(&palabras, f, e.negrita)?.1)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map_or(FUENTES[0], |f| f.0)
        });
        elegidas.push((e.fuente.clone(), nombre.to_string()));
    }
    for e in b.palabras_mut().filter_map(|p| p.estilo.as_mut()) {
        if let Some((_, nombre)) = elegidas.iter().find(|(f, _)| *f == e.fuente) {
            e.fuente.clone_from(nombre);
        }
    }
}

/// Si casi todas las palabras largas del bloque están inclinadas.
fn es_cursiva(b: &Bloque, medidas: &[Medida]) -> bool {
    let largas = b.palabras().zip(medidas).filter(|(p, _)| p.texto.chars().filter(|c| c.is_alphabetic()).count() >= 4);
    let (total, inclinadas) = largas.fold((0, 0), |(t, i), (_, m)| (t + 1, i + usize::from(m.inclinada)));
    b.tabla.is_none() && total >= 2 && inclinadas * 3 >= total * 2
}

/// Grosor del trazo de la letra normal de un documento y su tamaño.
struct Trazo {
    grosor: f32,
    tamano: f32,
}

impl Trazo {
    /// Cuántas veces es más grueso un trazo que el de la letra normal.
    ///
    /// Al cambiar de tamaño el grosor solo cambia la mitad: el escáner ensancha
    /// lo mismo todas las letras, así que en las pequeñas pesa más.
    fn relativo(&self, grosor: f32, tamano: f32) -> f32 {
        grosor / (self.grosor * (0.5 + 0.5 * tamano / self.tamano))
    }
}

/// Decide qué palabras van en negrita por el grosor de su trazo.
fn negritas(b: &Bloque, medidas: &[Medida], trazo: &Trazo, tamano: f32) -> Vec<bool> {
    let largos: Vec<usize> = b.palabras().map(|p| p.texto.chars().count()).collect();
    // El conjunto de un bloque se mide mejor que cada palabra, y un título suele ir en negrita.
    let mut todos: Vec<f32> = largos.iter().zip(medidas).filter(|(l, m)| **l >= 3 && m.grosor > 0.0)
        .map(|(_, m)| trazo.relativo(m.grosor, tamano)).collect();
    let limite = if b.tipo == TipoBloque::Titulo { 1.03 } else { 1.22 };
    if b.tabla.is_none() && mediana(&mut todos).is_some_and(|m| m > limite) {
        return vec![true; largos.len()];
    }
    let gruesa = |m: &Medida| trazo.relativo(m.grosor, tamano) > 1.25;
    // Una palabra corta se mide mal: sigue a la anterior.
    let mut anterior = false;
    let mut salida: Vec<bool> = largos.iter().zip(medidas).map(|(&l, m)| {
        if l >= 3 {
            anterior = gruesa(m);
        }
        anterior
    }).collect();
    // Unas pocas letras sueltas en negrita son ruido.
    let mut i = 0;
    while i < salida.len() {
        let fin = (i..salida.len()).find(|&j| salida[j] != salida[i]).unwrap_or(salida.len());
        if salida[i] && largos[i..fin].iter().sum::<usize>() < 5 {
            salida[i..fin].fill(false);
        }
        i = fin;
    }
    salida
}

/// El negro de un escaneado es gris oscuro: se deja en negro.
fn tinta(c: Color) -> Color {
    let (min, max) = (c.iter().min().copied().unwrap_or(0), c.iter().max().copied().unwrap_or(0));
    if max < 150 && max - min < 45 { [0; 3] } else { c }
}
