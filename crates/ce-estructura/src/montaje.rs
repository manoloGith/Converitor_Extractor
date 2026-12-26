use crate::formularios::{Contexto, es_cuadricula, es_texto, hay_formulario, parejas, rasgos_imagen, recuadros, tramos};
use crate::imagen::Segmento;
use crate::lineas::{agrupar_en_lineas, alineacion};
use crate::tablas::{rellenar, tabla_sin_bordes, tablas_con_bordes};
use crate::zonas::{TipoZona, Zona};
use crate::orden::ordenar;
use serde::{Deserialize, Serialize};
use ce_modelo::{Alineacion, Bloque, Celda, Linea, Palabra, Rect, Tabla, TipoBloque, es_marca_lista};

/// Todo lo que se sabe de una página, en puntos y ya enderezado.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntradaPagina {
    pub ancho: f32,
    pub alto: f32,
    pub palabras: Vec<Palabra>,
    pub zonas: Vec<Zona>,
    pub segmentos: Vec<Segmento>,
    /// Fotos incrustadas en el PDF.
    pub imagenes: Vec<Rect>,
}

pub struct PaginaMontada {
    /// Bloques en orden de lectura, aún sin identificador.
    pub bloques: Vec<Bloque>,
    pub columnas: u32,
}

/// Une palabras, zonas y líneas dibujadas en bloques ordenados.
///
/// Ninguna palabra se pierde: las que quedan fuera de todas las zonas forman
/// sus propios bloques. Por eso también funciona sin detector de zonas.
pub fn montar(entrada: EntradaPagina) -> PaginaMontada {
    montar_anotando(entrada, &mut None)
}

/// Lo que se pregunta a los modelos al montar una página, para entrenarlos.
#[derive(Debug, Default, Serialize)]
pub struct Ejemplos {
    pub ancho: f32,
    pub alto: f32,
    /// Cajas de las palabras de cada tramo.
    pub tramos: Vec<Vec<Rect>>,
    pub parejas: Vec<(usize, usize, Vec<f32>)>,
    pub imagenes: Vec<(Rect, Vec<f32>)>,
}

pub fn ejemplos(entrada: EntradaPagina) -> Ejemplos {
    let mut notas = Some(Ejemplos { ancho: entrada.ancho, alto: entrada.alto, ..Default::default() });
    montar_anotando(entrada, &mut notas);
    notas.unwrap_or_default()
}

fn montar_anotando(entrada: EntradaPagina, notas: &mut Option<Ejemplos>) -> PaginaMontada {
    let EntradaPagina { ancho, alto, palabras, zonas, segmentos, imagenes } = entrada;
    let zonas = depurar(zonas, imagenes, ancho, alto);
    let mut bloques = Vec::new();

    // 1. Tablas dibujadas. Mandan sobre las zonas porque sus bordes son exactos.
    let mut resto = palabras;
    let mut cajas_tabla: Vec<Rect> = Vec::new();
    let segmentos: Vec<Segmento> = segmentos.into_iter().filter(|s| !es_trazo_de_letra(s, &resto)).collect();
    let recuadros = recuadros(&segmentos);
    let formulario = hay_formulario(&recuadros, &Rect { x: 0.0, y: 0.0, ancho, alto });
    for (caja, mut tabla) in tablas_con_bordes(&segmentos) {
        if es_maqueta(&caja, &zonas) || encierra_recuadros(&tabla, &recuadros) {
            continue;
        }
        let (dentro, fuera): (Vec<_>, Vec<_>) = resto.into_iter().partition(|p| caja.contiene(p.caja.centro()));
        resto = fuera;
        resto.extend(rellenar(&mut tabla, dentro));
        let con_texto = tabla.celdas.iter().filter(|c| !c.lineas.is_empty()).count();
        // La cuadrícula de un gráfico casi no tiene texto dentro.
        let es_dibujo = con_texto * 2 < tabla.celdas.len()
            && zonas.iter().any(|z| z.tipo == TipoZona::Imagen && caja.dentro_de(&z.caja) > 0.8);
        // Una sola fila puede ser texto resaltado o un rótulo: ha de verla también el modelo.
        let vista = zonas.iter().any(|z| z.tipo == TipoZona::Tabla && caja.dentro_de(&z.caja) > 0.5);
        let dudosa = tabla.filas == 1 && !zonas.is_empty() && !vista;
        if es_dibujo || dudosa || con_texto < 2 {
            resto.extend(tabla.celdas.into_iter().flat_map(|c| c.lineas).flat_map(|l| l.palabras));
            continue;
        }
        cajas_tabla.push(caja);
        bloques.push(bloque_tabla(caja, tabla, 1.0));
    }

    // Si los bordes solo abarcan una parte de la tabla, el resto se trata aparte.
    let zonas: Vec<Zona> = zonas.into_iter().flat_map(|z| sobrantes(z, &cajas_tabla)).collect();

    // 2. Cada palabra va a la zona más pequeña que la contiene.
    let zonas: Vec<Zona> = zonas
        .into_iter()
        .filter(|z| !cajas_tabla.iter().any(|t| z.caja.dentro_de(t) > 0.6))
        // Una «imagen» llena de tablas era un documento pegado dentro de otro.
        .filter(|z| {
            let tablas: f32 = cajas_tabla.iter().map(|t| t.interseccion(&z.caja)).sum();
            z.tipo != TipoZona::Imagen || tablas < 0.3 * z.caja.area()
        })
        .collect();
    // Un párrafo entre recuadros, o la línea de la firma, no son una imagen.
    let letra = mediana(resto.iter().map(|p| p.caja.alto).collect()).unwrap_or(10.0);
    let zonas: Vec<Zona> = zonas
        .into_iter()
        .filter(|z| {
            let dentro: Vec<Palabra> = resto.iter().filter(|p| z.caja.contiene(p.caja.centro())).cloned().collect();
            if z.tipo != TipoZona::Imagen || dentro.len() < 3 {
                return true;
            }
            let rasgos = rasgos_imagen(z, &dentro, letra, &segmentos, &recuadros, ancho);
            if let Some(n) = notas.as_mut() {
                n.imagenes.push((z.caja, rasgos.to_vec()));
            }
            !es_texto(&rasgos)
        })
        .collect();
    let zonas = con_cabecera(zonas, &resto);
    let mut por_zona: Vec<Vec<Palabra>> = vec![Vec::new(); zonas.len()];
    let mut sueltas = Vec::new();
    for p in resto {
        let destino = (0..zonas.len())
            .filter(|&i| zonas[i].caja.ampliar(2.0).contiene(p.caja.centro()))
            .min_by(|&a, &b| zonas[a].caja.area().total_cmp(&zonas[b].caja.area()));
        match destino {
            Some(i) => por_zona[i].push(p),
            None => sueltas.push(p),
        }
    }
    // El modelo a veces recorta el principio o el final de una línea.
    sueltas.retain(|p| {
        let vecina = (0..zonas.len()).find(|&i| {
            zonas[i].tipo != TipoZona::Imagen && por_zona[i].iter().any(|q| {
                let hueco = (p.caja.x - q.caja.derecha()).max(q.caja.x - p.caja.derecha());
                // La viñeta va separada de su renglón.
                let cerca = if p.texto == "•" && p.caja.x < q.caja.x {
                    hueco < 3.5 * q.caja.alto
                } else {
                    hueco < 0.6 * p.caja.alto
                };
                cerca && p.caja.solape_y(&q.caja) > 0.6 * p.caja.alto.min(q.caja.alto)
            })
        });
        if let Some(i) = vecina {
            por_zona[i].push(p.clone());
        }
        vecina.is_none()
    });

    // 3. En un formulario, los datos y las etiquetas se separan aunque estén en la misma zona.
    if formulario {
        let mut del_formulario = Vec::new();
        for (i, z) in zonas.iter().enumerate() {
            let suelta = match z.tipo {
                TipoZona::Texto | TipoZona::Titulo | TipoZona::TituloPrincipal => true,
                TipoZona::Tabla => hay_formulario(&recuadros, &z.caja) && !es_cuadricula(&recuadros, &z.caja),
                _ => false,
            };
            if suelta {
                del_formulario.extend(std::mem::take(&mut por_zona[i]).into_iter().map(|p| (p, Some(i))));
            }
        }
        del_formulario.extend(std::mem::take(&mut sueltas).into_iter().map(|p| (p, None)));
        let tramos = tramos(del_formulario, &recuadros, &segmentos);
        let parejas = parejas(&tramos);
        let contexto = Contexto::nuevo(&tramos, &zonas, &segmentos, ancho, &parejas);
        if let Some(n) = notas.as_mut() {
            n.tramos = tramos.iter().map(|t| t.palabras.iter().map(|p| p.caja).collect()).collect();
            n.parejas = parejas.iter().map(|&(a, b)| (a, b, contexto.rasgos(a, b).to_vec())).collect();
        }
        for grupo in contexto.agrupar(parejas) {
            let palabras: Vec<Palabra> = grupo.iter().flat_map(|&i| tramos[i].palabras.clone()).collect();
            let zona = grupo.iter().filter_map(|&i| tramos[i].zona).find(|&z| zonas[z].tipo != TipoZona::Tabla);
            match zona {
                Some(z) => bloques.extend(bloque_de_zona(&zonas[z], palabras)),
                None => bloques.extend(Rect::envolver(palabras.iter().map(|p| &p.caja)).map(|caja| bloque(TipoBloque::Parrafo, caja, 0.5, agrupar_en_lineas(palabras)))),
            }
        }
    }
    // 4. Un bloque por zona.
    for (zona, palabras) in zonas.iter().zip(por_zona) {
        if let Some(b) = bloque_de_zona(zona, palabras) {
            bloques.extend(separar_por_huecos(b));
        }
    }
    // 5. Lo que no cubre ninguna zona, por geometría.
    let cuerpo = altura_tipica(&bloques, &sueltas);
    bloques.extend(parrafos_sueltos(sueltas, cuerpo, alto));

    let (mut bloques, columnas) =
        if formulario { ordenar_por_filas(bloques, &recuadros, ancho, alto) } else { ordenar(bloques, ancho, alto) };
    revisar_notas(&mut bloques);
    marcar_listas(&mut bloques);
    let cuerpo_pagina = Rect::envolver(bloques.iter().filter(|b| !b.tipo.es_marginal()).map(|b| &b.caja))
        .unwrap_or(Rect { x: 0.0, y: 0.0, ancho, alto });
    for b in &mut bloques {
        // Un bloque de una columna se compara con ella y uno ancho, con toda la página.
        let espacio = if columnas > 1 && b.caja.ancho < 0.55 * cuerpo_pagina.ancho { b.caja } else { cuerpo_pagina };
        b.alineacion = alineacion(&b.lineas, &espacio);
        // Un dato y su etiqueta empiezan a la vez; el sitio que ocupan en la página no dice nada.
        if formulario && b.lineas.len() > 1 && recuadros.iter().any(|r| b.caja.dentro_de(r) > 0.6) {
            b.alineacion = Alineacion::Izquierda;
        }
    }
    PaginaMontada { bloques, columnas }
}

/// Forma un solo bloque con lo que hay en una zona que ha marcado una persona.
///
/// El tipo y la caja son los que ella ha elegido. Si es una tabla en la que no se
/// distinguen columnas, queda con una sola y una fila por renglón.
pub fn bloque_en_zona(tipo: TipoBloque, caja: Rect, palabras: Vec<Palabra>, segmentos: &[Segmento]) -> Bloque {
    let mut b = if tipo == TipoBloque::Tabla {
        let segmentos: Vec<Segmento> = segmentos.iter().filter(|s| !es_trazo_de_letra(s, &palabras)).copied().collect();
        let dibujada = tablas_con_bordes(&segmentos)
            .into_iter()
            .filter(|(c, _)| c.interseccion(&caja) > 0.5 * caja.area())
            .max_by(|a, b| a.0.area().total_cmp(&b.0.area()));
        if let Some((borde, mut tabla)) = dibujada {
            rellenar(&mut tabla, palabras);
            bloque_tabla(borde, tabla, 1.0)
        } else {
            let texto = Rect::envolver(palabras.iter().map(|p| &p.caja)).unwrap_or(caja);
            let tabla = tabla_sin_bordes(texto, palabras).unwrap_or_else(|ps| una_columna(texto, ps));
            bloque_tabla(texto, tabla, 1.0)
        }
    } else {
        bloque(tipo, caja, 1.0, agrupar_en_lineas(palabras))
    };
    b.alineacion = alineacion(&b.lineas, &caja);
    b
}

/// Separa en títulos, párrafos y listas el texto de una zona que una persona ha marcado como texto.
///
/// Nunca salen tablas, imágenes ni encabezados, aunque el modelo de zonas los haya visto ahí.
pub fn texto_en_zona(caja: Rect, pagina: (f32, f32), palabras: Vec<Palabra>, zonas: Vec<Zona>) -> Vec<Bloque> {
    let de_texto = |t: TipoZona| {
        matches!(t, TipoZona::TituloPrincipal | TipoZona::Titulo | TipoZona::Texto | TipoZona::Leyenda | TipoZona::NotaPie)
    };
    let zonas = zonas.into_iter().filter(|z| de_texto(z.tipo) && z.caja.dentro_de(&caja) > 0.5).collect();
    let entrada = EntradaPagina { ancho: pagina.0, alto: pagina.1, palabras, zonas, segmentos: Vec::new(), imagenes: Vec::new() };
    let mut bloques = montar(entrada).bloques;
    for b in &mut bloques {
        if !matches!(b.tipo, TipoBloque::Titulo | TipoBloque::Lista | TipoBloque::Leyenda | TipoBloque::NotaPie) {
            b.tipo = TipoBloque::Parrafo;
        }
        b.confianza = 1.0;
    }
    if bloques.is_empty() {
        bloques.push(bloque(TipoBloque::Parrafo, caja, 1.0, Vec::new()));
    }
    bloques
}

fn una_columna(caja: Rect, palabras: Vec<Palabra>) -> Tabla {
    let lineas = agrupar_en_lineas(palabras);
    let n = lineas.len().max(1);
    // El borde entre dos filas va a mitad de camino entre sus renglones.
    let mut cortes = vec![caja.y];
    cortes.extend(lineas.windows(2).map(|w| (w[0].caja.abajo() + w[1].caja.y) / 2.0));
    cortes.push(caja.abajo());
    let mut lineas = lineas.into_iter();
    let celdas: Vec<Celda> = (0..n)
        .map(|i| Celda {
            fila: i as u32,
            columna: 0,
            filas_unidas: 1,
            columnas_unidas: 1,
            caja: Rect::desde_bordes(caja.x, cortes[i], caja.derecha(), cortes[i + 1]),
            alineacion: Alineacion::Izquierda,
            lineas: lineas.next().into_iter().collect(),
        })
        .collect();
    Tabla {
        filas: n as u32,
        columnas: 1,
        con_bordes: false,
        anchos: vec![caja.ancho],
        altos: celdas.iter().map(|c| c.caja.alto).collect(),
        celdas,
    }
}

/// En las tablas apretadas, los palos de letras como la «N» parecen bordes, y los pies
/// de un renglón de letra pequeña, una línea de puntos.
fn es_trazo_de_letra(s: &Segmento, palabras: &[Palabra]) -> bool {
    if s.horizontal {
        let atraviesa = |c: &&Rect| s.posicion > c.y + 0.2 * c.alto && s.posicion < c.abajo() - 0.2 * c.alto;
        let comun = |c: &Rect| (s.hasta.min(c.derecha()) - s.desde.max(c.x)).max(0.0);
        let tapado: f32 = palabras.iter().map(|p| &p.caja).filter(atraviesa).map(comun).sum();
        return tapado > 0.7 * (s.hasta - s.desde);
    }
    palabras.iter().any(|p| {
        let (c, margen) = (&p.caja, 0.2 * p.caja.alto);
        let comun = s.hasta.min(c.abajo()) - s.desde.max(c.y);
        s.posicion > c.x + margen
            && s.posicion < c.derecha() - margen
            && comun > 0.6 * c.alto
            && s.hasta - s.desde < 1.8 * c.alto
    })
}

/// Un marco que encierra varios textos distintos es la maquetación de la página,
/// como en la portada de un diario, y no una tabla.
fn es_maqueta(caja: &Rect, zonas: &[Zona]) -> bool {
    let dentro = |z: &&Zona| z.caja.dentro_de(caja) > 0.7;
    let tabla: f32 = zonas.iter().filter(|z| z.tipo == TipoZona::Tabla).map(|z| caja.dentro_de(&z.caja)).sum();
    let otras = zonas.iter().filter(dentro).filter(|z| z.tipo != TipoZona::Tabla && z.confianza > 0.5).count();
    tabla < 0.4 && otras >= 3
}

/// Orden de lectura en el que los recuadros de una misma fila van seguidos.
fn ordenar_por_filas(bloques: Vec<Bloque>, recuadros: &[Rect], ancho: f32, alto: f32) -> (Vec<Bloque>, u32) {
    let mut recuadros = recuadros.to_vec();
    recuadros.sort_by(|a, b| a.x.total_cmp(&b.x));
    let mut filas: Vec<Rect> = Vec::new();
    for r in recuadros {
        let sigue = |f: &&mut Rect| (f.y - r.y).abs() < 4.0 && (f.abajo() - r.abajo()).abs() < 4.0 && r.x - f.derecha() < 40.0;
        match filas.iter_mut().find(sigue) {
            Some(f) => *f = f.union(&r),
            None => filas.push(r),
        }
    }
    // Cada fila se ordena como si fuera un solo bloque.
    let mut dentro: Vec<Vec<Bloque>> = vec![Vec::new(); filas.len()];
    let mut resto = Vec::new();
    for b in bloques {
        match filas.iter().position(|f| !b.tipo.es_marginal() && b.caja.dentro_de(f) > 0.6) {
            Some(i) => dentro[i].push(b),
            None => resto.push(b),
        }
    }
    for (i, bloques) in dentro.iter_mut().enumerate() {
        bloques.sort_by(|a, b| a.caja.x.total_cmp(&b.caja.x));
        if let Some(caja) = Rect::envolver(bloques.iter().map(|b| &b.caja)) {
            resto.push(Bloque { id: format!("fila {i}"), ..bloque(TipoBloque::Parrafo, caja, 1.0, Vec::new()) });
        }
    }
    let (ordenados, columnas) = ordenar(resto, ancho, alto);
    let fila = |b: &Bloque| b.id.strip_prefix("fila ").and_then(|i| i.parse::<usize>().ok());
    let salida = ordenados.into_iter().flat_map(|b| match fila(&b) {
        Some(i) => std::mem::take(&mut dentro[i]),
        None => vec![b],
    });
    (salida.collect(), columnas)
}

/// Una celda con varios recuadros dentro es el marco de un apartado de un formulario.
fn encierra_recuadros(tabla: &Tabla, recuadros: &[Rect]) -> bool {
    tabla.celdas.iter().any(|c| {
        let dentro: Vec<Rect> = recuadros.iter().filter(|r| r.dentro_de(&c.caja) > 0.95 && r.area() < 0.7 * c.caja.area()).copied().collect();
        hay_formulario(&dentro, &c.caja)
    })
}

/// Añade a cada tabla la fila de cabecera que el modelo ha dejado fuera, justo encima.
///
/// Es un renglón suelto con tres o más textos separados, sin nada más a su altura.
fn con_cabecera(mut zonas: Vec<Zona>, palabras: &[Palabra]) -> Vec<Zona> {
    for i in 0..zonas.len() {
        let t = zonas[i].caja;
        if zonas[i].tipo != TipoZona::Tabla {
            continue;
        }
        let ancha = t.ampliar(4.0);
        let Some(alto) = mediana(palabras.iter().filter(|p| ancha.contiene(p.caja.centro())).map(|p| p.caja.alto).collect()) else {
            continue;
        };
        let encima = |p: &&Palabra| {
            let (x, y) = p.caja.centro();
            y < t.y && y > t.y - 2.0 * alto && x > t.x - alto && x < t.derecha() + alto
        };
        let renglones = agrupar_en_lineas(palabras.iter().filter(encima).cloned().collect());
        let [cabecera] = renglones.as_slice() else { continue };
        let huecos = cabecera.palabras.windows(2).filter(|w| w[1].caja.x - w[0].caja.derecha() > alto).count();
        let caja = cabecera.caja.ampliar(1.0);
        let ocupadas = |z: &Zona| z.tipo != TipoZona::Tabla && z.caja.interseccion(&caja) > 0.3 * caja.area().min(z.caja.area());
        // Si forma parte de un texto de varios renglones, no es una cabecera.
        if huecos < 2 || zonas.iter().any(|z| ocupadas(z) && z.caja.alto > 2.5 * alto) {
            continue;
        }
        zonas.iter_mut().filter(|z| ocupadas(z)).for_each(|z| z.caja = Rect::default());
        zonas[i].caja = t.union(&caja);
    }
    zonas.retain(|z| z.caja.area() > 0.0);
    zonas
}

/// Partes de una zona de tabla que quedan por encima y por debajo de las ya resueltas.
fn sobrantes(zona: Zona, tablas: &[Rect]) -> Vec<Zona> {
    let Some(t) = tablas.iter().find(|t| zona.tipo == TipoZona::Tabla && t.dentro_de(&zona.caja) > 0.6) else {
        return vec![zona];
    };
    let parte = |y0: f32, y1: f32| {
        // Menos de una línea es solo el margen de la zona.
        (y1 - y0 > 8.0).then(|| Zona { caja: Rect::desde_bordes(zona.caja.x, y0, zona.caja.derecha(), y1), ..zona })
    };
    parte(zona.caja.y, t.y).into_iter().chain(parte(t.abajo(), zona.caja.abajo())).collect()
}

/// Quita zonas repetidas o metidas en otra y añade las fotos que el modelo no vio.
fn depurar(mut zonas: Vec<Zona>, imagenes: Vec<Rect>, ancho: f32, alto: f32) -> Vec<Zona> {
    let area_pagina = ancho * alto;
    // Tiras pegadas al borde: la sombra que deja el escáner.
    let sombra = |c: &Rect| {
        (c.ancho < 0.04 * ancho && (c.x < 4.0 || c.derecha() > ancho - 4.0) && c.alto > 3.0 * c.ancho)
            || (c.alto < 0.03 * alto && (c.y < 4.0 || c.abajo() > alto - 4.0) && c.ancho > 3.0 * c.alto)
    };
    zonas.retain(|z| z.tipo != TipoZona::Imagen || !sombra(&z.caja));
    for caja in imagenes {
        let parte = caja.area() / area_pagina;
        // Las muy pequeñas son adornos y las que llenan la página, el propio escaneado.
        let vista = zonas.iter().any(|z| caja.dentro_de(&z.caja) > 0.5 || z.caja.dentro_de(&caja) > 0.5);
        if (0.002..0.8).contains(&parte) && !vista {
            zonas.push(Zona { tipo: TipoZona::Imagen, caja, confianza: 1.0 });
        }
    }
    zonas.sort_by(|a, b| b.confianza.total_cmp(&a.confianza));
    let mut buenas: Vec<Zona> = Vec::new();
    for z in zonas {
        // Una «imagen» del tamaño de la página es el fondo del escaneado.
        let fondo = z.tipo == TipoZona::Imagen && z.caja.area() > 0.8 * area_pagina;
        let repetida = buenas.iter().any(|b| z.caja.dentro_de(&b.caja) > 0.7 || b.caja.dentro_de(&z.caja) > 0.9);
        if !fondo && !repetida {
            buenas.push(z);
        }
    }
    buenas
}

fn bloque(tipo: TipoBloque, caja: Rect, confianza: f32, lineas: Vec<Linea>) -> Bloque {
    Bloque {
        id: String::new(),
        tipo,
        tipo_detectado: None,
        caja,
        confianza,
        nivel: None,
        alineacion: Alineacion::Izquierda,
        lineas,
        tabla: None,
        archivo_imagen: None,
    }
}

fn bloque_tabla(caja: Rect, tabla: Tabla, confianza: f32) -> Bloque {
    Bloque { tabla: Some(tabla), ..bloque(TipoBloque::Tabla, caja, confianza, Vec::new()) }
}

fn bloque_de_zona(zona: &Zona, palabras: Vec<Palabra>) -> Option<Bloque> {
    let caja_texto = Rect::envolver(palabras.iter().map(|p| &p.caja));
    let tipo = match zona.tipo {
        TipoZona::Imagen => {
            return Some(bloque(TipoBloque::Imagen, zona.caja, zona.confianza, agrupar_en_lineas(palabras)));
        }
        TipoZona::Tabla => match tabla_sin_bordes(caja_texto?, palabras) {
            Ok(t) => return Some(bloque_tabla(caja_texto?, t, zona.confianza)),
            // No se distinguen columnas: se conserva el texto como párrafo.
            Err(ps) => return Some(bloque(TipoBloque::Parrafo, caja_texto?, 0.3, agrupar_en_lineas(ps))),
        },
        TipoZona::Sello => TipoBloque::Sello,
        TipoZona::TituloPrincipal | TipoZona::Titulo => TipoBloque::Titulo,
        TipoZona::Texto => TipoBloque::Parrafo,
        TipoZona::Leyenda => TipoBloque::Leyenda,
        TipoZona::Encabezado => TipoBloque::Encabezado,
        TipoZona::Pie => TipoBloque::Pie,
        TipoZona::NumeroPagina => TipoBloque::NumeroPagina,
        TipoZona::NotaPie => TipoBloque::NotaPie,
        TipoZona::Formula => TipoBloque::Formula,
    };
    // Un sello o una fórmula interesan aunque no se haya leído su texto.
    let caja = match (caja_texto, tipo) {
        (Some(c), TipoBloque::Sello | TipoBloque::Formula) => c.union(&zona.caja),
        (None, TipoBloque::Sello | TipoBloque::Formula) => zona.caja,
        (c, _) => c?,
    };
    let mut b = bloque(tipo, caja, zona.confianza, agrupar_en_lineas(palabras));
    b.nivel = (zona.tipo == TipoZona::TituloPrincipal).then_some(1);
    Some(b)
}

/// Divide un título o un párrafo si entre dos de sus líneas hay un hueco grande.
fn separar_por_huecos(b: Bloque) -> Vec<Bloque> {
    if !matches!(b.tipo, TipoBloque::Titulo | TipoBloque::Parrafo) {
        return vec![b];
    }
    let mut partes: Vec<Vec<Linea>> = Vec::new();
    for l in b.lineas.iter().cloned() {
        match partes.last_mut() {
            Some(p) if l.caja.y - p[p.len() - 1].caja.abajo() < 1.8 * l.caja.alto => p.push(l),
            _ => partes.push(vec![l]),
        }
    }
    if partes.len() < 2 {
        return vec![b];
    }
    partes
        .into_iter()
        .filter_map(|lineas| {
            let caja = Rect::envolver(lineas.iter().map(|l| &l.caja))?;
            Some(Bloque { caja, lineas, ..b.clone() })
        })
        .collect()
}

fn mediana(mut v: Vec<f32>) -> Option<f32> {
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied()
}

/// Altura habitual de una línea del texto corrido.
fn altura_tipica(bloques: &[Bloque], sueltas: &[Palabra]) -> f32 {
    let en_parrafos = bloques.iter().filter(|b| b.tipo == TipoBloque::Parrafo).flat_map(|b| &b.lineas);
    let alturas: Vec<f32> = en_parrafos.map(|l| l.caja.alto).collect();
    mediana(alturas)
        .or_else(|| mediana(sueltas.iter().map(|p| p.caja.alto).collect()))
        .unwrap_or(10.0)
}

/// Forma bloques con palabras que no pertenecen a ninguna zona.
fn parrafos_sueltos(palabras: Vec<Palabra>, cuerpo: f32, alto_pagina: f32) -> Vec<Bloque> {
    // Una línea se corta donde hay un hueco grande: son columnas o datos distintos.
    let mut lineas: Vec<Linea> = Vec::new();
    for linea in agrupar_en_lineas(palabras) {
        let limite = 1.6 * linea.caja.alto;
        let mut trozo: Vec<Palabra> = Vec::new();
        for p in linea.palabras {
            if trozo.last().is_some_and(|q| p.caja.x - q.caja.derecha() > limite) {
                lineas.extend(agrupar_en_lineas(std::mem::take(&mut trozo)));
            }
            trozo.push(p);
        }
        lineas.extend(agrupar_en_lineas(trozo));
    }
    let mut grupos: Vec<Vec<Linea>> = Vec::new();
    for l in lineas {
        let sigue = |g: &Vec<Linea>| {
            let u = &g[g.len() - 1].caja;
            let parecida = (l.caja.alto / u.alto).max(u.alto / l.caja.alto) < 1.3;
            let marca = l.palabras.first().is_some_and(|p| es_marca_lista(&p.texto));
            parecida && !marca
                && l.caja.y - u.abajo() < 0.7 * u.alto
                && l.caja.solape_x(u) > 0.5 * l.caja.ancho.min(u.ancho)
        };
        match grupos.iter_mut().rev().find(|g| sigue(g)) {
            Some(g) => g.push(l),
            None => grupos.push(vec![l]),
        }
    }
    grupos
        .into_iter()
        .filter_map(|g| {
            let caja = Rect::envolver(g.iter().map(|l| &l.caja))?;
            let letra = mediana(g.iter().map(|l| l.caja.alto).collect())?;
            let negrita = g.iter().flat_map(|l| &l.palabras).all(|p| p.estilo.as_ref().is_some_and(|e| e.negrita));
            let ultima = g.last().map(Linea::texto).unwrap_or_default();
            let corto = g.len() <= 2 && !ultima.ends_with(['.', ',', ';', ':']);
            let tipo = if caja.abajo() < 0.06 * alto_pagina && g.len() <= 2 {
                TipoBloque::Encabezado
            } else if caja.y > 0.94 * alto_pagina && g.len() <= 2 {
                TipoBloque::Pie
            } else if corto && (letra > 1.25 * cuerpo || negrita) {
                TipoBloque::Titulo
            } else {
                TipoBloque::Parrafo
            };
            Some(bloque(tipo, caja, 0.5, g))
        })
        .collect()
}

/// Una nota al pie con texto normal por debajo no es una nota al pie.
fn revisar_notas(bloques: &mut [Bloque]) {
    let cuerpo: Vec<Rect> = bloques
        .iter()
        .filter(|b| matches!(b.tipo, TipoBloque::Parrafo | TipoBloque::Titulo | TipoBloque::Tabla | TipoBloque::Lista))
        .map(|b| b.caja)
        .collect();
    for b in bloques.iter_mut().filter(|b| b.tipo == TipoBloque::NotaPie) {
        if cuerpo.iter().any(|c| c.y >= b.caja.abajo() && c.solape_x(&b.caja) > 0.3 * b.caja.ancho) {
            b.tipo = TipoBloque::Parrafo;
        }
    }
}

/// Convierte en listas los párrafos con viñetas o números y une los seguidos.
fn marcar_listas(bloques: &mut Vec<Bloque>) {
    let empieza = |b: &Bloque| {
        b.lineas.first().and_then(|l| l.palabras.first()).is_some_and(|p| es_marca_lista(&p.texto))
    };
    let mut salida: Vec<Bloque> = Vec::with_capacity(bloques.len());
    for mut b in std::mem::take(bloques) {
        if b.tipo == TipoBloque::Parrafo && empieza(&b) {
            b.tipo = TipoBloque::Lista;
            if let Some(a) = salida.last_mut()
                && a.tipo == TipoBloque::Lista
                && (a.caja.x - b.caja.x).abs() < 25.0
                && b.caja.y - a.caja.abajo() < 2.0 * b.lineas[0].caja.alto
            {
                a.caja = a.caja.union(&b.caja);
                a.confianza = a.confianza.min(b.confianza);
                a.lineas.append(&mut b.lineas);
                continue;
            }
        }
        salida.push(b);
    }
    for b in salida.iter_mut().filter(|b| b.tipo == TipoBloque::Lista) {
        // Un solo elemento numerado es una cláusula o una nota, no una lista.
        let numerado = b.lineas[0].palabras[0].texto.chars().any(char::is_alphanumeric);
        if numerado && b.elementos_lista().len() == 1 {
            b.tipo = TipoBloque::Parrafo;
        }
    }
    *bloques = salida;
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn texto(t: &str, x: f32, y: f32, alto: f32) -> Vec<Palabra> {
        let mut x = x;
        t.split(' ')
            .map(|t| {
                let caja = Rect { x, y, ancho: 0.5 * alto * t.chars().count() as f32, alto };
                x = caja.derecha() + 0.3 * alto;
                Palabra { texto: t.into(), caja, confianza: 1.0, estilo: None, texto_ocr: None, lecturas: vec![] }
            })
            .collect()
    }
    fn entrada(palabras: Vec<Palabra>, zonas: Vec<Zona>) -> EntradaPagina {
        EntradaPagina { ancho: 600.0, alto: 800.0, palabras, zonas, segmentos: vec![], imagenes: vec![] }
    }

    #[test]
    fn sin_detector_no_se_pierde_texto() {
        let mut p = texto("Informe anual", 50.0, 60.0, 22.0);
        p.extend(texto("Primera línea del texto que sigue", 50.0, 110.0, 10.0));
        p.extend(texto("y segunda línea del párrafo.", 50.0, 124.0, 10.0));
        p.extend(texto("• uno", 60.0, 160.0, 10.0));
        p.extend(texto("• dos", 60.0, 175.0, 10.0));
        p.extend(texto("7", 300.0, 780.0, 8.0));
        let b = montar(entrada(p, vec![])).bloques;
        let tipos: Vec<_> = b.iter().map(|b| b.tipo).collect();
        assert_eq!(tipos, [TipoBloque::Titulo, TipoBloque::Parrafo, TipoBloque::Lista, TipoBloque::Pie]);
        assert_eq!(b[1].texto(), "Primera línea del texto que sigue y segunda línea del párrafo.");
        assert_eq!(b[2].texto(), "• uno\n• dos");
    }

    #[test]
    fn un_formulario_se_lee_por_filas() {
        let (mut segmentos, mut p) = (Vec::new(), Vec::new());
        for (fila, textos) in [["NOMBRE:", "APELLIDO:", "EDAD:"], ["CALLE:", "PUEBLO:", "PAIS:"]].iter().enumerate() {
            for (columna, t) in textos.iter().enumerate() {
                let r = Rect { x: 50.0 + 150.0 * columna as f32, y: 100.0 + 40.0 * fila as f32, ancho: 140.0, alto: 28.0 };
                for (horizontal, posicion, desde, hasta) in
                    [(true, r.y, r.x, r.derecha()), (true, r.abajo(), r.x, r.derecha()), (false, r.x, r.y, r.abajo()), (false, r.derecha(), r.y, r.abajo())]
                {
                    segmentos.push(Segmento { horizontal, posicion, desde, hasta });
                }
                p.extend(texto(t, r.x + 3.0, r.y + 2.0, 8.0));
            }
        }
        p.extend(texto("Un párrafo que ocupa todo el ancho de la página y va debajo.", 50.0, 200.0, 10.0));
        let b = montar(EntradaPagina { segmentos, ..entrada(p, vec![]) }).bloques;
        let textos: Vec<String> = b.iter().take(6).map(|b| b.texto()).collect();
        assert_eq!(textos, ["NOMBRE:", "APELLIDO:", "EDAD:", "CALLE:", "PUEBLO:", "PAIS:"]);
    }

    #[test]
    fn una_zona_marcada_como_tabla_siempre_es_tabla() {
        let caja = Rect { x: 40.0, y: 90.0, ancho: 300.0, alto: 60.0 };
        let mut p = texto("un renglón corrido", 50.0, 100.0, 10.0);
        p.extend(texto("y otro más", 50.0, 120.0, 10.0));
        let b = bloque_en_zona(TipoBloque::Tabla, caja, p.clone(), &[]);
        let t = b.tabla.as_ref().unwrap();
        assert_eq!((t.filas, t.columnas, t.altos.len()), (2, 1, 2));
        assert_eq!(b.texto(), "un renglón corrido\ny otro más");
        assert!(bloque_en_zona(TipoBloque::Tabla, caja, vec![], &[]).tabla.is_some());
        let parrafo = bloque_en_zona(TipoBloque::Parrafo, caja, p, &[]);
        assert_eq!((parrafo.caja, parrafo.lineas.len()), (caja, 2));
    }

    #[test]
    fn une_los_apartados_romanos_en_una_lista() {
        let renglones = ["I. Copia del título;", "II. Copia de la cédula;", "III.- Identificación."];
        let p = renglones.iter().enumerate().flat_map(|(i, t)| texto(t, 60.0 - 4.0 * i as f32, 100.0 + 15.0 * i as f32, 10.0));
        let b = montar(entrada(p.collect(), vec![])).bloques;
        assert_eq!(b.iter().map(|b| (b.tipo, b.elementos_lista().len())).collect::<Vec<_>>(), [(TipoBloque::Lista, 3)]);
    }

    #[test]
    fn una_nota_con_texto_debajo_es_un_parrafo() {
        let zona = |tipo, y: f32| Zona { tipo, caja: Rect::desde_bordes(48.0, y, 300.0, y + 14.0), confianza: 0.9 };
        let mut p = texto("Pago antes del curso", 50.0, 402.0, 10.0);
        p.extend(texto("Entidad y cuenta de ingreso", 50.0, 502.0, 10.0));
        p.extend(texto("Nota de verdad", 50.0, 702.0, 10.0));
        let zonas = vec![zona(TipoZona::NotaPie, 400.0), zona(TipoZona::Texto, 500.0), zona(TipoZona::NotaPie, 700.0)];
        let tipos: Vec<_> = montar(entrada(p, zonas)).bloques.iter().map(|b| b.tipo).collect();
        assert_eq!(tipos, [TipoBloque::Parrafo, TipoBloque::Parrafo, TipoBloque::NotaPie]);
    }

    #[test]
    fn recupera_la_palabra_que_la_zona_recorta() {
        let zona = Zona { tipo: TipoZona::Texto, caja: Rect::desde_bordes(48.0, 98.0, 100.0, 112.0), confianza: 0.9 };
        let b = montar(entrada(texto("hasta el final", 50.0, 100.0, 10.0), vec![zona])).bloques;
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].texto(), "hasta el final");
    }
}
