//! Modo parecido: cada página del original es una sección con sus medidas.
//!
//! La página se corta por sus huecos en franjas y columnas, como una maqueta. Lo
//! que va uno debajo de otro son párrafos seguidos, con el espacio que había
//! entre ellos; lo que va al lado, columnas o una tabla invisible.

use super::paquete::Sitio;
use super::parrafo::{Formato, Region, comienzo, con_capital, tamano};
use super::xml::{hueco, vigesimas};
use super::{Creador, estilo, tabla};
use crate::aspecto::{PaginaVista, es_dibujo};
use ce_modelo::{Bloque, Linea, Palabra, Rect, TipoBloque};

/// Parte de la maqueta de una página.
enum Nodo {
    Bloque(usize),
    /// Columnas con los bloques de cada una.
    Columnas(Vec<Vec<usize>>),
}

pub struct Maqueta {
    /// Caja de cada bloque, algo encogida para que un roce no impida cortar.
    cajas: Vec<Rect>,
}

impl Maqueta {
    pub fn nueva(bloques: &[Bloque]) -> Self {
        let encoger = |b: &Bloque| {
            let alto = b.lineas.first().map_or(6.0, |l| 0.2 * l.caja.alto).min(0.3 * b.caja.alto);
            let lado = 2.0f32.min(0.2 * b.caja.ancho);
            Rect { x: b.caja.x + lado, y: b.caja.y + alto, ancho: b.caja.ancho - 2.0 * lado, alto: b.caja.alto - 2.0 * alto }
        };
        Self { cajas: bloques.iter().map(encoger).collect() }
    }

    /// Aparta los bloques que pisan a otros y no caben en ninguna franja.
    pub fn sueltos(&self, indices: &[usize]) -> Vec<usize> {
        let mut sueltos = Vec::new();
        for franja in self.separar(indices, true) {
            let columnas = self.separar(&franja, false);
            if columnas.len() > 1 {
                for c in columnas {
                    sueltos.extend(self.sueltos(&c));
                }
            } else if franja.len() > 1 {
                // El que molesta a más superficie se queda fuera y se prueba otra vez.
                let choque = |i: usize| franja.iter().filter(|&&j| j != i)
                    .map(|&j| self.cajas[i].solape_x(&self.cajas[j]).min(1.0) * self.cajas[i].solape_y(&self.cajas[j])).sum::<f32>();
                let peso = |i: usize| choque(i) / self.cajas[i].area().max(1.0);
                let Some(peor) = franja.iter().copied().max_by(|&a, &b| peso(a).total_cmp(&peso(b))) else { continue };
                sueltos.push(peor);
                let resto: Vec<usize> = franja.iter().copied().filter(|&i| i != peor).collect();
                sueltos.extend(self.sueltos(&resto));
            }
        }
        sueltos
    }

    /// Bloques encajados entre otros, que no se pueden poner encima, debajo ni al lado.
    fn encajados(&self, indices: &[usize]) -> Vec<usize> {
        let mut v = Vec::new();
        for franja in self.separar(indices, true) {
            let columnas = self.separar(&franja, false);
            if columnas.len() > 1 {
                v.extend(columnas.iter().flat_map(|c| self.encajados(c)));
            } else if franja.len() > 1 {
                v.extend(franja);
            }
        }
        v
    }

    /// Separa donde ningún bloque cruza, por filas o por columnas.
    fn separar(&self, indices: &[usize], por_filas: bool) -> Vec<Vec<usize>> {
        let lados = |i: usize| {
            let r = &self.cajas[i];
            if por_filas { (r.y, r.abajo()) } else { (r.x, r.derecha()) }
        };
        let mut orden = indices.to_vec();
        orden.sort_by(|&a, &b| lados(a).0.total_cmp(&lados(b).0));
        let mut grupos: Vec<Vec<usize>> = Vec::new();
        let mut hasta = f32::MIN;
        for i in orden {
            match grupos.last_mut() {
                Some(g) if lados(i).0 < hasta => g.push(i),
                _ => grupos.push(vec![i]),
            }
            hasta = hasta.max(lados(i).1);
        }
        grupos
    }

    fn cortar(&self, indices: &[usize]) -> Vec<Nodo> {
        let mut nodos: Vec<Nodo> = Vec::new();
        for franja in self.separar(indices, true) {
            let columnas = self.separar(&franja, false);
            if columnas.len() == 1 {
                // Bloques encajados que no se pueden separar: por orden de altura.
                nodos.extend(franja.into_iter().map(Nodo::Bloque));
                continue;
            }
            // Franjas con los mismos huecos son las mismas columnas, aunque entre ellas
            // haya algo que solo ocupa una.
            if let Some(desde) = nodos.iter().rposition(|n| matches!(n, Nodo::Columnas(_))) {
                let cuantas = |n: &Nodo| if let Nodo::Columnas(c) = n { c.len() } else { 1 };
                let previas = nodos[desde..].iter().flat_map(|n| match n {
                    Nodo::Bloque(i) => vec![*i],
                    Nodo::Columnas(c) => c.concat(),
                });
                let unidas = self.separar(&previas.chain(columnas.concat()).collect::<Vec<_>>(), false);
                if unidas.len() == columnas.len() && unidas.len() == cuantas(&nodos[desde]) {
                    nodos.truncate(desde);
                    nodos.push(Nodo::Columnas(unidas));
                    continue;
                }
            }
            nodos.push(Nodo::Columnas(columnas));
        }
        nodos
    }

    /// Bloques que tienen otro al lado, salvo los de unas columnas de texto.
    pub fn al_lado(&self, indices: &[usize], son_de_texto: &dyn Fn(&[Vec<usize>]) -> bool) -> Vec<usize> {
        let mut v = Vec::new();
        for nodo in self.cortar(indices) {
            match nodo {
                Nodo::Columnas(c) if son_de_texto(&c) => v.extend(c.iter().flat_map(|c| self.al_lado(c, son_de_texto))),
                Nodo::Columnas(c) => v.extend(c.concat()),
                Nodo::Bloque(_) => {}
            }
        }
        v
    }

    /// Notas al margen: lo poco que va al lado de casi todo el texto de una franja.
    /// Sin ellas, ese texto no necesita ir en una tabla.
    pub fn al_margen(&self, indices: &[usize], palabras: &dyn Fn(usize) -> usize) -> Vec<usize> {
        let mut v = Vec::new();
        for nodo in self.cortar(indices) {
            let Nodo::Columnas(columnas) = nodo else { continue };
            let cuenta = |c: &Vec<usize>| c.iter().map(|&i| palabras(i)).sum::<usize>();
            let total: usize = columnas.iter().map(cuenta).sum();
            let Some(mayor) = columnas.iter().max_by_key(|c| cuenta(c)) else { continue };
            if total > 30 && cuenta(mayor) * 10 > total * 8 {
                v.extend(columnas.iter().filter(|c| *c != mayor).flatten());
                v.extend(self.al_margen(mayor, palabras));
            }
        }
        v
    }

    /// Bordes de cada columna dentro de la región.
    fn regiones(&self, columnas: &[Vec<usize>], region: Region) -> Vec<Region> {
        let izquierda = |c: &Vec<usize>| c.iter().map(|&i| self.cajas[i].x).fold(f32::MAX, f32::min);
        let derecha = |c: &Vec<usize>| c.iter().map(|&i| self.cajas[i].derecha()).fold(f32::MIN, f32::max);
        let mut bordes = vec![region.x];
        for par in columnas.windows(2) {
            let (a, b) = (derecha(&par[0]), izquierda(&par[1]));
            bordes.push((b - ((b - a) / 2.0).min(6.0)).max(bordes[bordes.len() - 1] + 2.0));
        }
        let fin = (region.x + region.ancho).max(derecha(&columnas[columnas.len() - 1])).max(bordes[bordes.len() - 1] + 2.0);
        bordes.push(fin);
        bordes.windows(2).map(|b| Region { x: b[0], ancho: b[1] - b[0] }).collect()
    }
}

/// Dónde empieza un bloque en Word.
fn arriba(v: &PaginaVista, b: &Bloque) -> f32 {
    if b.tabla.is_some() || es_dibujo(b) {
        return b.caja.y;
    }
    let inicio = match b.tipo {
        _ if con_capital(&b.lineas).is_some() => comienzo(v, &b.lineas[1..], false),
        TipoBloque::Lista => b.elementos_lista().first().and_then(|e| comienzo(v, e, false)),
        tipo => comienzo(v, &b.lineas, tipo == TipoBloque::Titulo),
    };
    inicio.unwrap_or(b.caja.y)
}

/// Las columnas de un artículo, no los datos sueltos de un formulario.
pub fn son_columnas_de_texto(v: &PaginaVista, columnas: &[Vec<usize>]) -> bool {
    columnas.len() <= 4 && columnas.iter().all(|c| {
        let largas = c.iter().flat_map(|&i| &v.pagina.bloques[i].lineas).filter(|l| l.palabras.len() >= 4).count();
        largas >= 6
    })
}

/// Bloques cortos que van unos al lado de otros, como «Nombre … Fecha», en
/// renglones separados con tabuladores. Devuelve también el primero de ellos.
///
/// No responde si algún texto ocupa varios renglones seguidos: en ese caso hace
/// falta una tabla para que siga siendo un párrafo.
fn en_filas(v: &PaginaVista, columnas: &[Vec<usize>]) -> Option<(usize, Vec<Linea>)> {
    let bloques = &v.pagina.bloques;
    let mut filas: Vec<(f32, f32, Vec<Linea>)> = Vec::new();
    for &i in columnas.iter().flatten() {
        let b = &bloques[i];
        if b.tabla.is_some() || es_dibujo(b) || b.tipo == TipoBloque::Lista || b.lineas.len() > 3 {
            return None;
        }
        for l in &b.lineas {
            let (base, letra) = (v.base(l), tamano(l));
            match filas.iter_mut().find(|f| (f.0 - base).abs() < 0.35 * letra.min(f.1)) {
                Some(f) => f.2.push(l.clone()),
                None => filas.push((base, letra, vec![l.clone()])),
            }
        }
    }
    let solos = filas.iter().filter(|f| f.2.len() < columnas.len()).count();
    let varias = columnas.iter().flatten().any(|&i| bloques[i].lineas.len() > 1);
    if filas.len() > 4 || varias && solos > 0 {
        return None;
    }
    filas.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Renglones que casi se pisan no pueden ir seguidos.
    if filas.windows(2).any(|f| f[1].0 - f[0].0 < 0.8 * f[1].1) {
        return None;
    }
    // Dos textos casi pegados no se separarían con un tabulador.
    if filas.iter().any(|f| f.2.iter().any(|l| f.2.iter().any(|m| m.caja.x > l.caja.x && m.caja.x - l.caja.derecha() < 2.6 * f.1))) {
        return None;
    }
    let unir = |(base, _, lineas): (f32, f32, Vec<Linea>)| {
        let mut palabras: Vec<Palabra> = lineas.into_iter().flat_map(|l| l.palabras).collect();
        palabras.sort_by(|a, b| a.caja.x.total_cmp(&b.caja.x));
        let caja = Rect::envolver(palabras.iter().map(|p| &p.caja)).unwrap_or_default();
        // A esta altura, la línea de base calculada es la medida.
        Linea { caja: Rect { y: base - 0.8 * caja.alto, ..caja }, palabras }
    };
    Some((columnas[0][0], filas.into_iter().map(unir).collect()))
}

/// Medidas de la página que comparten todas sus secciones.
struct Hoja {
    region: Region,
    arriba: f32,
    abajo: f32,
    encabezado: f32,
    pie: f32,
    /// Referencias al encabezado y al pie, y número de página.
    primera: String,
    numero: String,
}

impl Creador<'_> {
    pub fn paginas(&mut self, vistas: &[PaginaVista]) -> String {
        let hay_marginales = vistas.iter().any(|v| v.pagina.bloques.iter().any(|b| b.tipo.es_marginal()));
        let mut s = String::new();
        for (i, v) in vistas.iter().enumerate() {
            self.plan = self.elegir(v, hay_marginales);
            s += &self.pagina(v, hay_marginales, i + 1 == vistas.len());
        }
        s
    }

    pub fn pagina(&mut self, v: &PaginaVista, hay_marginales: bool, ultima: bool) -> String {
        let p = &v.pagina;
        let maqueta = Maqueta::nueva(&p.bloques);
        let visible = |b: &Bloque| !b.lineas.is_empty() || b.tabla.is_some() || es_dibujo(b);
        let todos: Vec<usize> = (0..p.bloques.len()).filter(|&i| visible(&p.bloques[i])).collect();

        // Encabezados y pies, salvo los que quedan metidos entre el texto.
        let limites = |de_cuerpo: &dyn Fn(usize) -> bool| {
            let cajas = todos.iter().filter(|&&i| de_cuerpo(i)).map(|&i| p.bloques[i].caja);
            cajas.fold((p.alto, 0.0f32), |(a, b), c| (a.min(c.y), b.max(c.abajo())))
        };
        let (techo, suelo) = limites(&|i| !p.bloques[i].tipo.es_marginal());
        let en_medio = p.alto / 2.0;
        let es_encabezado = |b: &Bloque| b.tipo.es_marginal() && b.caja.y < en_medio && b.caja.abajo() <= techo + 2.0;
        let es_pie = |b: &Bloque| b.tipo.es_marginal() && b.caja.y >= en_medio && b.caja.y >= suelo - 2.0;
        let (cabeza, resto): (Vec<usize>, Vec<usize>) = todos.into_iter().partition(|&i| es_encabezado(&p.bloques[i]));
        let (pies, cuerpo): (Vec<usize>, Vec<usize>) = resto.into_iter().partition(|&i| es_pie(&p.bloques[i]));

        // Márgenes: los del texto que hay en la página.
        let cajas = cabeza.iter().chain(&pies).chain(&cuerpo).map(|&i| &p.bloques[i].caja);
        let ocupado = Rect::envolver(cajas).unwrap_or(Rect { x: 57.0, y: 57.0, ancho: p.ancho - 114.0, alto: p.alto - 114.0 });
        let x = ocupado.x.clamp(0.0, 0.8 * p.ancho);
        let region = Region { x, ancho: (ocupado.derecha().min(p.ancho) - x).max(20.0) };

        let mut hoja = Hoja { region, arriba: 0.0, abajo: 0.0, encabezado: 0.0, pie: 0.0, primera: String::new(), numero: String::new() };
        let mut cursor = 0.0;
        if hay_marginales {
            let inicio = |ids: &[usize]| ids.iter().map(|&i| arriba(v, &p.bloques[i])).fold(f32::MAX, f32::min).max(0.0);
            let (fijos, seguidos): (Vec<usize>, Vec<usize>) = cabeza.iter().partition(|&&i| self.plan.fijos[i]);
            let (contenido, fin) = self.marginal(v, &maqueta, &fijos, &seguidos, region, inicio(&seguidos));
            hoja.encabezado = if seguidos.is_empty() { 0.0 } else { inicio(&seguidos) };
            cursor = fin;
            hoja.primera += &self.paquete.marginal(contenido, false);
            let (fijos, seguidos): (Vec<usize>, Vec<usize>) = pies.iter().partition(|&&i| self.plan.fijos[i]);
            let (contenido, fin) = self.marginal(v, &maqueta, &fijos, &seguidos, region, inicio(&seguidos));
            hoja.pie = if seguidos.is_empty() { 0.0 } else { (p.alto - fin).max(0.0) };
            hoja.primera += &self.paquete.marginal(contenido, true);
            let numero = p.bloques.iter().filter(|b| b.tipo == TipoBloque::NumeroPagina)
                .flat_map(Bloque::palabras).find_map(|p| p.texto.parse::<u32>().ok());
            if let Some(n) = numero {
                hoja.numero = format!("<w:pgNumType w:start=\"{n}\"/>");
            }
        }

        // Dibujos fijos: el fondo, las líneas y lo que pisa a otros bloques.
        if let Some(fondo) = &v.fondo {
            let papel = Rect { x: 0.0, y: 0.0, ancho: p.ancho, alto: p.alto };
            self.anclados += &self.paquete.imagen(fondo, &papel, "Fondo de la página", Sitio::Fijo { detras: true });
        }
        for r in &v.reglas {
            let s = &r.segmento;
            let caja = if s.horizontal {
                Rect::desde_bordes(s.desde, s.posicion, s.hasta, s.posicion)
            } else {
                Rect::desde_bordes(s.posicion, s.desde, s.posicion, s.hasta)
            };
            if s.horizontal {
                // Si pega con un párrafo, será su borde.
                self.reglas.push((caja, r.color));
            } else {
                self.anclados += &self.paquete.regla(&caja, r.color);
            }
        }
        for (caja, recorte) in &v.sueltos {
            self.anclados += &self.paquete.imagen(recorte, caja, "", Sitio::Fijo { detras: true });
        }
        let pisa = |i: usize| {
            let a = &p.bloques[i].caja;
            p.bloques[i].tipo == TipoBloque::Sello || cuerpo.iter().chain(&cabeza).chain(&pies)
                .any(|&j| j != i && a.interseccion(&p.bloques[j].caja) > 0.05 * a.area().min(p.bloques[j].caja.area()))
        };
        let (fijos, seguidos): (Vec<usize>, Vec<usize>) =
            cuerpo.iter().partition(|&&i| self.plan.fijos[i] || es_dibujo(&p.bloques[i]) && pisa(i));
        // Una imagen metida entre el texto se ancla: seguida, lo empujaría hacia abajo.
        let (encajadas, seguidos): (Vec<usize>, Vec<usize>) = {
            let encajados = maqueta.encajados(&seguidos);
            seguidos.into_iter().partition(|i| es_dibujo(&p.bloques[*i]) && encajados.contains(i))
        };
        for i in fijos.into_iter().chain(encajadas) {
            let dibujo = self.fijo(v, i);
            self.anclados += &dibujo;
        }

        let inicio = seguidos.iter().map(|&i| arriba(v, &p.bloques[i])).fold(f32::MAX, f32::min);
        cursor = if seguidos.is_empty() { cursor } else { inicio.max(cursor) }.max(0.0);
        hoja.arriba = cursor;

        // El cuerpo, en una o varias secciones si hay columnas.
        let nodos = maqueta.cortar(&seguidos);
        let mut partes: Vec<(String, String)> = vec![(String::new(), String::new())];
        for nodo in nodos {
            match nodo {
                Nodo::Columnas(columnas) if son_columnas_de_texto(v, &columnas) => {
                    let regiones = maqueta.regiones(&columnas, region);
                    let (contenido, fin) = self.columnas(v, &maqueta, &columnas, &regiones, cursor);
                    cursor = fin;
                    let mut cols = format!("<w:cols w:num=\"{}\" w:equalWidth=\"0\">", columnas.len());
                    for r in &regiones {
                        cols += &format!("<w:col w:w=\"{}\" w:space=\"0\"/>", vigesimas(r.ancho));
                    }
                    partes.push((contenido, cols + "</w:cols>"));
                    partes.push(Default::default());
                }
                nodo => {
                    let xml = self.nodos(v, &maqueta, vec![nodo], region, &mut cursor);
                    let ultima = partes.last_mut().expect("siempre hay una");
                    ultima.0 += &xml;
                }
            }
        }
        self.medidas.fin = cursor / p.alto;
        for (caja, color) in std::mem::take(&mut self.reglas) {
            self.anclados += &self.paquete.regla(&caja, color);
        }
        // Sitio libre por debajo, para que un pequeño error no pase a otra página.
        hoja.abajo = (p.alto - cursor - 20.0).clamp(0.0, 36.0);
        if !self.anclados.is_empty() {
            let anclados = std::mem::take(&mut self.anclados);
            partes[0].0.insert_str(0, &hueco(0.0, &anclados));
        }
        let ultimo = partes.len() - 1;
        partes.retain({
            let mut i = 0;
            move |(xml, _)| {
                i += 1;
                !xml.is_empty() || (ultimo == 0 && i == 1)
            }
        });
        let total = partes.len();
        let mut s = String::new();
        for (i, (xml, cols)) in partes.into_iter().enumerate() {
            let seccion = self.seccion(v, &hoja, i == 0, &cols);
            s += &xml;
            if ultima && i + 1 == total {
                if !xml.ends_with("</w:p>") {
                    s += &hueco(0.0, "");
                }
                s += &seccion;
            } else {
                s += &hueco(0.0, "").replace("</w:pPr>", &format!("{seccion}</w:pPr>"));
            }
        }
        s
    }

    /// Un bloque que no ocupa sitio entre los demás.
    fn fijo(&mut self, v: &PaginaVista, i: usize) -> String {
        let b = &v.pagina.bloques[i];
        if !es_dibujo(b) {
            return self.cuadro(v, i);
        }
        let Some(recorte) = &v.recortes[i] else { return String::new() };
        self.paquete.imagen(recorte, &b.caja, &b.texto(), Sitio::Fijo { detras: true })
    }

    /// Un bloque en un cuadro de texto colocado donde estaba.
    fn cuadro(&mut self, v: &PaginaVista, i: usize) -> String {
        let b = &v.pagina.bloques[i];
        let margen = 4.0 + 0.04 * b.caja.ancho;
        let y = arriba(v, b).min(b.caja.y);
        let mut caja = Rect { x: b.caja.x - margen, y, ancho: b.caja.ancho + 2.0 * margen, alto: 0.0 };
        // Los dibujos fijos de la página no pueden ir dentro del cuadro.
        let anclados = std::mem::take(&mut self.anclados);
        let reglas = std::mem::take(&mut self.reglas);
        let mut cursor = y;
        let mut contenido = self.bloque(v, i, Region { x: caja.x, ancho: caja.ancho }, &mut cursor);
        if !contenido.ends_with("</w:p>") {
            contenido += &hueco(0.0, "");
        }
        caja.alto = b.caja.abajo().max(cursor) - y + 6.0;
        self.anclados = anclados;
        self.reglas = reglas;
        self.paquete.cuadro(&caja, &contenido)
    }

    fn seccion(&self, v: &PaginaVista, h: &Hoja, primera: bool, columnas: &str) -> String {
        let p = &v.pagina;
        let (referencias, clase, numero) =
            if primera { (h.primera.as_str(), "nextPage", h.numero.as_str()) } else { ("", "continuous", "") };
        let orientacion = if p.ancho > p.alto { " w:orient=\"landscape\"" } else { "" };
        let derecha = p.ancho - h.region.x - h.region.ancho;
        // Con márgenes negativos, un encabezado o un pie que crezca no empuja el texto.
        let (arriba, abajo) = (-vigesimas(h.arriba).max(1), -vigesimas(h.abajo).max(1));
        format!(
            "<w:sectPr>{referencias}<w:type w:val=\"{clase}\"/><w:pgSz w:w=\"{}\" w:h=\"{}\"{orientacion}/>\
             <w:pgMar w:top=\"{arriba}\" w:right=\"{}\" w:bottom=\"{abajo}\" w:left=\"{}\" w:header=\"{}\" w:footer=\"{}\" w:gutter=\"0\"/>{numero}{columnas}</w:sectPr>",
            vigesimas(p.ancho), vigesimas(p.alto), vigesimas(derecha),
            vigesimas(h.region.x), vigesimas(h.encabezado), vigesimas(h.pie)
        )
    }

    /// Contenido de un encabezado o un pie y la altura a la que acaba.
    fn marginal(&mut self, v: &PaginaVista, m: &Maqueta, fijos: &[usize], seguidos: &[usize], region: Region, inicio: f32) -> (String, f32) {
        let fijos: String = fijos.iter().map(|&i| self.fijo(v, i)).collect();
        if seguidos.is_empty() {
            return (hueco(0.0, &fijos), 0.0);
        }
        self.anclados = fijos;
        let mut cursor = inicio;
        let nodos = m.cortar(seguidos);
        let mut xml = self.nodos(v, m, nodos, region, &mut cursor);
        if !xml.ends_with("</w:p>") {
            xml += &hueco(0.0, "");
        }
        (xml, cursor)
    }

    fn columnas(&mut self, v: &PaginaVista, m: &Maqueta, columnas: &[Vec<usize>], regiones: &[Region], cursor: f32) -> (String, f32) {
        let (mut s, mut fin) = (String::new(), cursor);
        for (n, (ids, region)) in columnas.iter().zip(regiones).enumerate() {
            let mut propio = cursor;
            if n > 0 {
                s += &hueco(0.0, "<w:r><w:br w:type=\"column\"/></w:r>");
            }
            // Al principio de una columna, Word no respeta el espacio anterior.
            let techo = ids.iter().map(|&i| arriba(v, &v.pagina.bloques[i])).fold(f32::MAX, f32::min);
            if techo - propio > 0.5 {
                s += &hueco(techo - propio, "");
                propio = techo;
            }
            let nodos = m.cortar(ids);
            s += &self.nodos(v, m, nodos, *region, &mut propio);
            fin = fin.max(propio);
        }
        (s, fin)
    }

    fn nodos(&mut self, v: &PaginaVista, m: &Maqueta, nodos: Vec<Nodo>, region: Region, cursor: &mut f32) -> String {
        let mut s = String::new();
        for nodo in nodos {
            match nodo {
                Nodo::Bloque(i) => s += &self.bloque(v, i, region, cursor),
                Nodo::Columnas(columnas) => {
                    if let Some((modelo, filas)) = en_filas(v, &columnas) {
                        let formato = Formato { estilo: estilo(&v.pagina.bloques[modelo]), ..Default::default() };
                        s += &self.renglones(v, &filas, &formato, region, cursor);
                        continue;
                    }
                    self.medidas.tablas += 1;
                    let regiones = m.regiones(&columnas, region);
                    let bloques = &v.pagina.bloques;
                    let techo = columnas.iter().flatten().map(|&i| arriba(v, &bloques[i])).fold(f32::MAX, f32::min);
                    s += &self.antes_de_tabla(techo, cursor);
                    let inicio = *cursor;
                    let mut celdas = String::new();
                    for (ids, r) in columnas.iter().zip(&regiones) {
                        let mut propio = inicio;
                        let dentro = m.cortar(ids);
                        let contenido = self.nodos(v, m, dentro, *r, &mut propio);
                        celdas += &tabla::celda(r.ancho, "", &contenido);
                        *cursor = cursor.max(propio);
                    }
                    let anchos: Vec<f32> = regiones.iter().map(|r| r.ancho).collect();
                    s += &(tabla::inicio(&anchos, 0.0) + &tabla::fila(*cursor - inicio, false, &celdas) + "</w:tbl>");
                }
            }
        }
        s
    }

    /// Baja hasta la altura de una tabla y la separa de otra que hubiera antes.
    fn antes_de_tabla(&mut self, techo: f32, cursor: &mut f32) -> String {
        let anclados = std::mem::take(&mut self.anclados);
        let alto = (techo - *cursor).max(0.05);
        *cursor += alto;
        self.medidas.huecos += alto;
        hueco(alto * self.plan.huecos, &anclados)
    }

    fn bloque(&mut self, v: &PaginaVista, i: usize, region: Region, cursor: &mut f32) -> String {
        let b = &v.pagina.bloques[i];
        if let Some(t) = &b.tabla {
            let techo = t.celdas.iter().map(|c| c.caja.y).fold(b.caja.y + b.caja.alto, f32::min);
            let previo = self.antes_de_tabla(techo, cursor);
            *cursor += t.altos.iter().sum::<f32>();
            return previo + &self.tabla(v, i, t, region, None);
        }
        if es_dibujo(b) {
            let Some(recorte) = &v.recortes[i] else { return String::new() };
            let antes = (b.caja.y - *cursor).max(0.0);
            *cursor += antes + b.caja.alto;
            self.medidas.huecos += antes;
            let antes = vigesimas(antes * self.plan.huecos);
            let dibujo = self.paquete.imagen(recorte, &b.caja, &b.texto(), Sitio::EnLinea);
            let anclados = std::mem::take(&mut self.anclados);
            return format!(
                "<w:p><w:pPr><w:spacing w:before=\"{antes}\" w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/>\
                 <w:ind w:left=\"{}\" w:right=\"-200\"/><w:rPr><w:sz w:val=\"2\"/></w:rPr></w:pPr>{anclados}{dibujo}</w:p>",
                vigesimas(b.caja.x - region.x)
            );
        }
        let formato = Formato {
            estilo: estilo(b),
            alineacion: b.alineacion,
            fondo: v.fondos[i],
            unido: b.tipo == TipoBloque::Titulo,
            lista: b.tipo == TipoBloque::Lista,
            numero_pagina: b.tipo == TipoBloque::NumeroPagina,
            suelo: None,
        };
        if b.tipo == TipoBloque::Lista {
            return b.elementos_lista().iter().map(|e| self.renglones(v, e, &formato, region, cursor)).collect();
        }
        let Some((capital, resto)) = con_capital(&b.lineas) else {
            return self.renglones(v, &b.lineas, &formato, region, cursor);
        };
        let antes = comienzo(v, &resto, false).map_or(0.0, |y| (y - *cursor).max(0.0));
        *cursor += antes;
        hueco(antes, "") + &self.capital(v, capital, &resto, region) + &self.renglones(v, &resto, &formato, region, cursor)
    }
}
