//! Localiza las firmas: trazos a mano que no son texto, sello ni dibujo impreso.
//!
//! Primero se separa la tinta que no es texto leído y luego una IA muy pequeña, de 100
//! árboles de decisión, dice si cada trazo es de una firma. Solo se sabe que hay una
//! firma y dónde, no de quién es.

mod arboles;

use crate::imagen::{Segmento, Tinta};
use ce_modelo::{Bloque, CONFIANZA_DUDOSA, Control, Linea, Palabra, Rect, TipoBloque, TipoControl};
use image::{GrayImage, RgbImage, imageops};

/// Medidas de un trazo suelto con las que se decide si es una firma.
pub const MEDIDAS: usize = 28;

/// Zona con tinta que no es texto leído, en puntos, con sus medidas.
#[derive(Debug, Clone)]
pub struct Candidata {
    pub caja: Rect,
    pub medidas: [f32; MEDIDAS],
}

/// Lado de la casilla con la que se agrupan los trazos, en puntos.
const CASILLA: f32 = 1.5;

/// Medida que mira (-1 en una hoja), límite o valor, y nodos siguientes.
struct Nodo(i8, f32, u16, u16);

/// La página antes de quitarle el texto, para ver sobre qué está cada trazo.
struct Fondo<'a> {
    gris: &'a GrayImage,
    tinta: Tinta,
}

impl Fondo<'_> {
    /// Parte del fondo de una zona, en píxeles, que es de un mismo tono. En el papel es
    /// casi todo; en una foto o un dibujo, poco.
    fn liso(&self, zona: &Rect) -> f32 {
        const TONO: usize = 11;
        let limite = |v: f32, n: usize| (v.max(0.0) as usize).min(n);
        let (x0, x1) = (limite(zona.x, self.tinta.ancho), limite(zona.derecha(), self.tinta.ancho));
        let mut tonos = [0usize; 256];
        for y in limite(zona.y, self.tinta.alto)..limite(zona.abajo(), self.tinta.alto) {
            for x in (x0..x1).filter(|&x| !self.tinta.en(x, y)) {
                tonos[usize::from(self.gris.get_pixel(x as u32, y as u32).0[0])] += 1;
            }
        }
        let total: usize = tonos.iter().sum();
        let mut suma = 0;
        let mediana = tonos.iter().position(|n| {
            suma += n;
            suma * 2 >= total
        });
        let medio = mediana.unwrap_or(0);
        tonos[medio.saturating_sub(TONO)..=(medio + TONO).min(255)].iter().sum::<usize>() as f32 / total.max(1) as f32
    }
}

/// Probabilidad de que un trazo sea de una firma.
fn probabilidad(medidas: &[f32; MEDIDAS]) -> f32 {
    let suma: f32 = arboles::RAICES
        .iter()
        .map(|&raiz| {
            let mut nodo = &arboles::NODOS[raiz as usize];
            while let Ok(medida) = usize::try_from(nodo.0) {
                nodo = &arboles::NODOS[if medidas[medida] <= nodo.1 { nodo.2 } else { nodo.3 } as usize];
            }
            nodo.1
        })
        .sum();
    1.0 / (1.0 + (-arboles::BASE - suma).exp())
}

/// Busca las firmas de una página. `escala` son los píxeles por punto; las cajas, los
/// bloques y las líneas van en puntos.
pub fn buscar_firmas(imagen: &RgbImage, escala: f32, bloques: &[Bloque], segmentos: &[Segmento]) -> Vec<Control> {
    let mut trazos: Vec<(Rect, f32)> =
        candidatas(imagen, escala, bloques, segmentos).iter().map(|c| (c.caja, probabilidad(&c.medidas))).collect();
    trazos.sort_by(|a, b| b.1.total_cmp(&a.1));
    // Una firma se suele partir en varios trazos: los flojos solo cuentan junto a uno claro.
    let cabe = |r: &Rect| r.ancho < 260.0 && r.alto < 180.0;
    let mut firmas: Vec<(Rect, f32)> = Vec::new();
    for (caja, p) in trazos.into_iter().filter(|t| t.1 >= 0.3) {
        match firmas.iter_mut().find(|f| f.0.ampliar(9.0).interseccion(&caja) > 0.0 && cabe(&f.0.union(&caja))) {
            Some(f) => f.0 = f.0.union(&caja),
            None if p >= 0.5 => firmas.push((caja, p)),
            None => {}
        }
    }
    // Al crecer, dos partes de la misma firma pueden haberse encontrado.
    let mut i = 0;
    while i < firmas.len() {
        match (i + 1..firmas.len()).find(|&j| firmas[i].0.interseccion(&firmas[j].0) > 0.0 && cabe(&firmas[i].0.union(&firmas[j].0))) {
            Some(j) => {
                let otra = firmas.remove(j);
                firmas[i].0 = firmas[i].0.union(&otra.0);
                i = 0;
            }
            None => i += 1,
        }
    }
    firmas
        .into_iter()
        // Un rasgo suelto y pequeño no llega a firma.
        .filter(|(c, _)| c.ancho >= 28.0 && c.alto >= 12.0 || c.ancho.min(c.alto) >= 18.0)
        .map(|(caja, confianza)| Control { tipo: TipoControl::Firma, caja, nombre: String::new(), valor: String::new(), marcado: true, confianza })
        .collect()
}

/// Busca trazos que puedan ser una firma. `escala` son los píxeles por punto.
pub fn candidatas(imagen: &RgbImage, escala: f32, bloques: &[Bloque], segmentos: &[Segmento]) -> Vec<Candidata> {
    let gris = imageops::grayscale(imagen);
    let mut tinta = Tinta::nueva(&gris);
    let fondo = Fondo { gris: &gris, tinta: tinta.clone() };
    let (mut seguras, mut dudosas): (Vec<&Palabra>, Vec<&Palabra>) = (Vec::new(), Vec::new());
    for l in bloques.iter().flat_map(Bloque::todas_las_lineas) {
        if es_texto(l) { seguras.extend(&l.palabras) } else { dudosas.extend(&l.palabras) }
    }
    for p in &seguras {
        tinta.borrar(&p.caja.ampliar(0.5).escalar(escala));
    }
    // Los trazos rectos cortos pueden ser de la propia firma.
    for s in segmentos.iter().filter(|s| s.hasta - s.desde > 45.0) {
        let r = if s.horizontal {
            Rect::desde_bordes(s.desde, s.posicion, s.hasta, s.posicion)
        } else {
            Rect::desde_bordes(s.posicion, s.desde, s.posicion, s.hasta)
        };
        tinta.borrar(&r.ampliar(1.2).escalar(escala));
    }

    let (ancho, alto) = (imagen.width() as f32 / escala, imagen.height() as f32 / escala);
    let lado = (CASILLA * escala).max(1.0);
    let (columnas, filas) = ((tinta.ancho as f32 / lado).ceil() as usize, (tinta.alto as f32 / lado).ceil() as usize);
    let mut ocupadas = vec![0u16; columnas * filas];
    for y in 0..tinta.alto {
        for x in 0..tinta.ancho {
            if tinta.en(x, y) {
                let i = (y as f32 / lado) as usize * columnas + (x as f32 / lado) as usize;
                ocupadas[i] = ocupadas[i].saturating_add(1);
            }
        }
    }
    // Un píxel suelto es ruido del escáner.
    let minimo = (0.12 * lado * lado).max(2.0) as u16;
    grupos(&ocupadas, columnas, filas, minimo)
        .into_iter()
        .filter_map(|(x0, y0, x1, y1)| {
            let caja = Rect::desde_bordes(x0 as f32 * CASILLA, y0 as f32 * CASILLA, (x1 + 1) as f32 * CASILLA, (y1 + 1) as f32 * CASILLA);
            let cabe = (22.0..330.0).contains(&caja.ancho) && (9.0..230.0).contains(&caja.alto);
            cabe.then(|| Candidata { caja, medidas: medir(imagen, &tinta, &fondo, escala, &caja, (ancho, alto), bloques, &seguras, &dudosas) })
        })
        .collect()
}

/// Lo que el OCR lee con seguridad no es una firma. Se mira el renglón entero, porque una
/// palabra impresa suelta puede quedar dudosa por una sola letra o por no ser conocida.
fn es_texto(l: &Linea) -> bool {
    let suma: f32 = l.palabras.iter().map(|p| p.confianza).sum();
    l.palabras.iter().any(|p| p.estilo.is_some()) || suma >= CONFIANZA_DUDOSA * l.palabras.len() as f32
}

/// Cajas, en casillas, de los trazos separados menos de unos 5 puntos.
fn grupos(ocupadas: &[u16], columnas: usize, filas: usize, minimo: u16) -> Vec<(usize, usize, usize, usize)> {
    const HUECO: usize = 3;
    let hay = |i: usize| ocupadas[i] >= minimo;
    let mut visto = vec![false; ocupadas.len()];
    let mut salida = Vec::new();
    let mut pendientes = Vec::new();
    for inicio in 0..ocupadas.len() {
        if visto[inicio] || !hay(inicio) {
            continue;
        }
        visto[inicio] = true;
        pendientes.push(inicio);
        let (mut x0, mut y0, mut x1, mut y1) = (columnas, filas, 0, 0);
        while let Some(i) = pendientes.pop() {
            let (x, y) = (i % columnas, i / columnas);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            for v in y.saturating_sub(HUECO)..=(y + HUECO).min(filas - 1) {
                for u in x.saturating_sub(HUECO)..=(x + HUECO).min(columnas - 1) {
                    let j = v * columnas + u;
                    if !visto[j] && hay(j) {
                        visto[j] = true;
                        pendientes.push(j);
                    }
                }
            }
        }
        salida.push((x0, y0, x1, y1));
    }
    salida
}

#[allow(clippy::too_many_arguments)]
fn medir(
    imagen: &RgbImage,
    tinta: &Tinta,
    fondo: &Fondo,
    escala: f32,
    caja: &Rect,
    (ancho, alto): (f32, f32),
    bloques: &[Bloque],
    seguras: &[&Palabra],
    dudosas: &[&Palabra],
) -> [f32; MEDIDAS] {
    let px = caja.escalar(escala);
    let (x0, y0) = (px.x as usize, px.y as usize);
    let (x1, y1) = ((px.derecha() as usize).min(tinta.ancho), (px.abajo() as usize).min(tinta.alto));
    let en = |x: usize, y: usize| x < tinta.ancho && y < tinta.alto && tinta.en(x, y);
    let (mut area, mut borde_h, mut borde_v, mut diagonal) = (0usize, 0usize, 0usize, 0usize);
    let (mut color, mut azul, mut luz, mut luz2) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut cruces_fila = 0usize;
    let mut filas_con_tinta = 0usize;
    let mut por_fila = vec![0usize; y1.saturating_sub(y0)];
    let mut por_columna = vec![0usize; x1.saturating_sub(x0)];
    for y in y0..y1 {
        let mut antes = false;
        let mut cruces = 0;
        for x in x0..x1 {
            let hay = en(x, y);
            if hay && !antes {
                cruces += 1;
            }
            antes = hay;
            // Contorno: dónde cambia a la derecha, abajo o en diagonal.
            let (d, b) = (en(x + 1, y) != hay, en(x, y + 1) != hay);
            borde_v += usize::from(d);
            borde_h += usize::from(b);
            diagonal += usize::from(d && b);
            if hay {
                area += 1;
                por_fila[y - y0] += 1;
                por_columna[x - x0] += 1;
                let [r, g, b] = imagen.get_pixel(x as u32, y as u32).0.map(f32::from);
                let (mayor, menor) = (r.max(g).max(b), r.min(g).min(b));
                color += (mayor - menor) / 255.0;
                azul += (b - r) / 255.0;
                let l = (r + g + b) / 765.0;
                luz += l;
                luz2 += l * l;
            }
        }
        cruces_fila += cruces;
        filas_con_tinta += usize::from(cruces > 0);
    }
    let n = area.max(1) as f32;
    let contorno = (borde_h + borde_v).max(1) as f32;
    let (trazos, mayor) = trazos(tinta, (x0, y0, x1, y1));
    let puntos = |v: f32| v / escala;
    let parte = |t: &dyn Fn(TipoBloque) -> bool| {
        bloques.iter().filter(|b| t(b.tipo)).map(|b| b.caja.interseccion(caja)).sum::<f32>() / caja.area().max(1.0)
    };
    let leidas: Vec<&&Palabra> = dudosas.iter().filter(|p| caja.contiene(p.caja.centro())).collect();
    let letras: usize = leidas.iter().map(|p| p.texto.chars().filter(|c| c.is_alphanumeric()).count()).sum();
    let confianza = leidas.iter().map(|p| p.confianza).sum::<f32>() / leidas.len().max(1) as f32;
    // Lo que tiene debajo y alrededor: el nombre del que firma, «Firma», «Fdo.».
    let debajo = Rect { x: caja.x, y: caja.abajo() - 0.3 * caja.alto, ancho: caja.ancho, alto: 0.3 * caja.alto + 25.0 };
    let con_debajo = seguras.iter().filter(|p| debajo.interseccion(&p.caja) > 0.0).count();
    let entorno = Rect::desde_bordes(caja.x - 70.0, caja.y - 30.0, caja.derecha() + 40.0, caja.abajo() + 35.0);
    let clave = seguras.iter().any(|p| entorno.contiene(p.caja.centro()) && nombra_firma(&p.texto));
    let tapadas = seguras.iter().map(|p| p.caja.interseccion(caja)).sum::<f32>() / caja.area().max(1.0);
    let mayor_hueco = |v: &[usize]| v.split(|&n| n > 0).map(<[usize]>::len).max().unwrap_or(0) as f32 / v.len().max(1) as f32;
    let media_luz = luz / n;
    [
        caja.ancho,
        caja.alto,
        caja.ancho / caja.alto,
        n / ((x1 - x0) * (y1 - y0)).max(1) as f32,
        // Grosor medio del trazo.
        puntos(2.0 * n / contorno),
        borde_h as f32 / contorno,
        diagonal as f32 / contorno,
        contorno / (caja.ancho * caja.alto * escala),
        trazos as f32,
        mayor,
        cruces_fila as f32 / filas_con_tinta.max(1) as f32,
        color / n,
        azul / n,
        media_luz,
        (luz2 / n - media_luz * media_luz).max(0.0).sqrt(),
        caja.centro().0 / ancho,
        caja.centro().1 / alto,
        parte(&|t| t == TipoBloque::Imagen),
        parte(&|t| t == TipoBloque::Sello),
        parte(&|t| t == TipoBloque::Tabla),
        letras as f32,
        confianza,
        con_debajo as f32,
        f32::from(u8::from(clave)),
        tapadas,
        mayor_hueco(&por_fila).max(mayor_hueco(&por_columna)),
        // Los recortes y manchas de los bordes, y las fotos, no son firmas.
        caja.x.min(caja.y).min(ancho - caja.derecha()).min(alto - caja.abajo()),
        fondo.liso(&caja.ampliar(6.0).escalar(escala)),
    ]
}

/// «Firma», «Fdo.», «Firmado».
fn nombra_firma(texto: &str) -> bool {
    let t = texto.to_lowercase();
    t.contains("firma") || t.contains("fdo") || t.contains("atentamente")
}

/// Cuántos trazos separados hay y qué parte de la tinta tiene el mayor.
fn trazos(tinta: &Tinta, (x0, y0, x1, y1): (usize, usize, usize, usize)) -> (usize, f32) {
    let (w, h) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
    let mut visto = vec![false; w * h];
    let mut pendientes = Vec::new();
    let (mut cuantos, mut mayor, mut total) = (0, 0, 0);
    for inicio in 0..w * h {
        if visto[inicio] || !tinta.en(x0 + inicio % w, y0 + inicio / w) {
            continue;
        }
        visto[inicio] = true;
        pendientes.push(inicio);
        let mut area = 0;
        while let Some(i) = pendientes.pop() {
            area += 1;
            let (x, y) = (i % w, i / w);
            for v in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for u in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let j = v * w + u;
                    if !visto[j] && tinta.en(x0 + u, y0 + v) {
                        visto[j] = true;
                        pendientes.push(j);
                    }
                }
            }
        }
        total += area;
        mayor = mayor.max(area);
        cuantos += usize::from(area >= 6);
    }
    (cuantos, mayor as f32 / total.max(1) as f32)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use image::Luma;

    #[test]
    fn distingue_el_papel_de_una_foto() {
        let zona = Rect { x: 10.0, y: 10.0, ancho: 80.0, alto: 40.0 };
        let liso = |gris: GrayImage| Fondo { gris: &gris, tinta: Tinta::nueva(&gris) }.liso(&zona);
        // Papel gris con un trazo oscuro, que no cuenta como fondo.
        let papel = GrayImage::from_fn(100, 60, |x, y| Luma([if x.abs_diff(2 * y) < 2 { 30 } else { 190 }]));
        assert!(liso(papel) > 0.95);
        // Un degradado, como los de las fotos.
        assert!(liso(GrayImage::from_fn(100, 60, |x, _| Luma([(x * 2) as u8]))) < 0.4);
    }
}
