//! Modo parecido: cada página del original es una sección con sus medidas.
//!
//! La página se corta por sus huecos en franjas y columnas, como una maqueta. Lo
//! que va uno debajo de otro son párrafos seguidos, con el espacio que había
//! entre ellos; lo que va al lado, columnas o una tabla invisible.

use super::paquete::Sitio;
use super::parrafo::{Formato, Region, tamano};
use super::xml::{hueco, vigesimas};
use super::{Creador, estilo, tabla};
use crate::aspecto::{PaginaVista, es_dibujo};
use ce_modelo::{Bloque, Linea, Rect, TipoBloque};

/// Parte de la maqueta de una página.
enum Nodo {
    Bloque(usize),
    /// Columnas con los bloques de cada una.
    Columnas(Vec<Vec<usize>>),
}

struct Maqueta {
    /// Caja de cada bloque, algo encogida para que un roce no impida cortar.
    cajas: Vec<Rect>,
}

impl Maqueta {
    fn nueva(bloques: &[Bloque]) -> Self {
        let encoger = |b: &Bloque| {
            let alto = b.lineas.first().map_or(6.0, |l| 0.2 * l.caja.alto).min(0.3 * b.caja.alto);
            let lado = 2.0f32.min(0.2 * b.caja.ancho);
            Rect { x: b.caja.x + lado, y: b.caja.y + alto, ancho: b.caja.ancho - 2.0 * lado, alto: b.caja.alto - 2.0 * alto }
        };
        Self { cajas: bloques.iter().map(encoger).collect() }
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
            // Dos franjas seguidas con los mismos huecos son las mismas columnas.
            if let Some(Nodo::Columnas(previas)) = nodos.last_mut() {
                let juntas: Vec<usize> = previas.iter().chain(&columnas).flatten().copied().collect();
                let unidas = self.separar(&juntas, false);
                if unidas.len() == previas.len() && unidas.len() == columnas.len() {
                    *previas = unidas;
                    continue;
                }
            }
            nodos.push(Nodo::Columnas(columnas));
        }
        nodos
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

/// Dónde empieza el primer renglón, contando el espacio que Word deja encima.
fn arriba(v: &PaginaVista, b: &Bloque) -> f32 {
    b.lineas.first().filter(|_| b.tabla.is_none() && !es_dibujo(b)).map_or(b.caja.y, |l: &Linea| v.base(l) - 0.96 * tamano(l))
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
            s += &self.pagina(v, hay_marginales, i + 1 == vistas.len());
        }
        s
    }

    fn pagina(&mut self, v: &PaginaVista, hay_marginales: bool, ultima: bool) -> String {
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
            let (contenido, fin) = self.marginal(v, &maqueta, &cabeza, region, inicio(&cabeza));
            hoja.encabezado = if cabeza.is_empty() { 0.0 } else { inicio(&cabeza) };
            cursor = if cabeza.is_empty() { 0.0 } else { fin };
            hoja.primera += &self.paquete.marginal(contenido, false);
            let (contenido, fin) = self.marginal(v, &maqueta, &pies, region, inicio(&pies));
            hoja.pie = if pies.is_empty() { 0.0 } else { (p.alto - fin).max(0.0) };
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
            self.anclados += &self.paquete.regla(&caja, r.color);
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
            cuerpo.iter().partition(|&&i| es_dibujo(&p.bloques[i]) && (v.fondo.is_some() || pisa(i)));
        for i in fijos {
            if let Some(recorte) = &v.recortes[i] {
                let b = &p.bloques[i];
                self.anclados += &self.paquete.imagen(recorte, &b.caja, &b.texto(), Sitio::Fijo { detras: true });
            }
        }

        let inicio = seguidos.iter().map(|&i| arriba(v, &p.bloques[i])).fold(f32::MAX, f32::min);
        cursor = if seguidos.is_empty() { cursor } else { inicio.max(cursor) }.max(0.0);
        hoja.arriba = cursor;

        // El cuerpo, en una o varias secciones si hay columnas.
        let nodos = maqueta.cortar(&seguidos);
        let mut partes: Vec<(String, String)> = vec![(String::new(), String::new())];
        for nodo in nodos {
            match nodo {
                Nodo::Columnas(columnas) if self.son_columnas_de_texto(v, &columnas) => {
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

    fn seccion(&self, v: &PaginaVista, h: &Hoja, primera: bool, columnas: &str) -> String {
        let p = &v.pagina;
        let (referencias, clase, numero) =
            if primera { (h.primera.as_str(), "nextPage", h.numero.as_str()) } else { ("", "continuous", "") };
        let orientacion = if p.ancho > p.alto { " w:orient=\"landscape\"" } else { "" };
        let derecha = p.ancho - h.region.x - h.region.ancho;
        format!(
            "<w:sectPr>{referencias}<w:type w:val=\"{clase}\"/><w:pgSz w:w=\"{}\" w:h=\"{}\"{orientacion}/>\
             <w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"{}\" w:footer=\"{}\" w:gutter=\"0\"/>{numero}{columnas}</w:sectPr>",
            vigesimas(p.ancho), vigesimas(p.alto), vigesimas(h.arriba), vigesimas(derecha), vigesimas(h.abajo),
            vigesimas(h.region.x), vigesimas(h.encabezado), vigesimas(h.pie)
        )
    }

    /// Contenido de un encabezado o un pie y la altura a la que acaba.
    fn marginal(&mut self, v: &PaginaVista, m: &Maqueta, ids: &[usize], region: Region, inicio: f32) -> (String, f32) {
        if ids.is_empty() {
            return (hueco(0.0, ""), 0.0);
        }
        let mut cursor = inicio;
        let nodos = m.cortar(ids);
        let mut xml = self.nodos(v, m, nodos, region, &mut cursor);
        if !xml.ends_with("</w:p>") {
            xml += &hueco(0.0, "");
        }
        (xml, cursor)
    }

    /// Las columnas de un artículo, no los datos sueltos de un formulario.
    fn son_columnas_de_texto(&self, v: &PaginaVista, columnas: &[Vec<usize>]) -> bool {
        columnas.len() <= 4 && columnas.iter().all(|c| {
            let largas = c.iter().flat_map(|&i| &v.pagina.bloques[i].lineas).filter(|l| l.palabras.len() >= 4).count();
            largas >= 6
        })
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
                    s += &(tabla::inicio(&anchos, 0.0) + &tabla::fila(*cursor - inicio, &celdas) + "</w:tbl>");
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
        hueco(alto, &anclados)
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
            let antes = vigesimas(b.caja.y - *cursor).max(0);
            *cursor += antes as f32 / 20.0 + b.caja.alto;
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
        self.renglones(v, &b.lineas, &formato, region, cursor)
    }
}
