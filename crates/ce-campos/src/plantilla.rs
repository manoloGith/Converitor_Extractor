//! Campos marcados sobre un documento y plantillas para reutilizarlos.

use crate::TipoCampo;
use crate::alinear::{Ancla, ajustar, claves, elegir_anclas};
use crate::extraer::{dentro, tabla_en};
use crate::texto::{Ficha, buscar_frase, fichas, mismo_renglon, renglones};
use ce_modelo::{Documento, Pagina, Rect};
use serde::{Deserialize, Serialize};
use std::{io, path::Path};

/// Versión del formato JSON de las plantillas.
pub const VERSION_PLANTILLA: u32 = 1;

/// Recuadro del que se saca un dato.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Campo {
    pub nombre: String,
    pub tipo: TipoCampo,
    /// Página de la muestra, empezando en 1.
    pub pagina: u32,
    pub zona: Rect,
    /// Avisa si el dato falta.
    #[serde(default)]
    pub obligatorio: bool,
    /// Texto fijo que acompaña al dato, como «Total:». Lo rellena [`Plantilla::crear`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etiqueta: Option<Etiqueta>,
    /// En la muestra, el recuadro coge la frase o la tabla entera. En otro
    /// documento se sigue leyendo aunque el dato sea más largo que el recuadro.
    #[serde(default)]
    pub completo: bool,
    /// Primera palabra del renglón que sigue al dato en la muestra. Marca dónde
    /// termina un dato que en otro documento ocupa más renglones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hasta: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Etiqueta {
    pub texto: String,
    pub caja: Rect,
    /// La etiqueta está dentro del recuadro y hay que quitarla del dato.
    #[serde(default)]
    pub dentro: bool,
}

/// Campos de un tipo de documento, con lo necesario para encontrarlos en otros iguales.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plantilla {
    pub version_plantilla: u32,
    pub nombre: String,
    pub paginas: Vec<PaginaModelo>,
    pub campos: Vec<Campo>,
}

/// Página de la muestra: su tamaño y las palabras impresas que sirven de referencia.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaginaModelo {
    pub numero: u32,
    pub ancho: f32,
    pub alto: f32,
    pub anclas: Vec<Ancla>,
}

impl Campo {
    pub fn nuevo(nombre: impl Into<String>, tipo: TipoCampo, pagina: u32, zona: Rect) -> Self {
        Self { nombre: nombre.into(), tipo, pagina, zona, obligatorio: false, etiqueta: None, completo: false, hasta: None }
    }

    /// Busca la etiqueta y comprueba si el recuadro corta el texto.
    pub(crate) fn preparar(&mut self, pagina: &Pagina, fichas: &[Ficha]) {
        self.etiqueta = buscar_etiqueta(fichas, &self.zona);
        self.completo = if self.tipo == TipoCampo::Tabla {
            tabla_en(pagina, &self.zona).is_some_and(|b| b.caja.dentro_de(&self.zona) > 0.85)
        } else {
            let cogidas: Vec<&Ficha> = fichas.iter().filter(|f| dentro(&f.caja, &self.zona)).collect();
            !cogidas.is_empty() && cogidas.iter().all(|f| siguiente(fichas, f, &self.zona).is_none())
        };
        let cogidas = renglones(fichas.iter().filter(|f| dentro(&f.caja, &self.zona)));
        let debajo = cogidas.last().and_then(|u| renglon_debajo(fichas, u));
        self.hasta = debajo.map(|r| r[0].clave.clone()).filter(|c| !c.is_empty());
    }
}

/// Palabra que continúa la frase a la derecha, fuera del recuadro.
pub(crate) fn siguiente<'a>(fichas: &'a [Ficha], f: &Ficha, zona: &Rect) -> Option<&'a Ficha> {
    fichas
        .iter()
        .filter(|g| g.grupo == f.grupo && g.caja.x > f.caja.x && mismo_renglon(&g.caja, &f.caja))
        .min_by(|a, b| a.caja.x.total_cmp(&b.caja.x))
        .filter(|g| !g.fija && !dentro(&g.caja, zona) && g.caja.x - f.caja.derecha() < 0.7 * f.caja.alto)
}

/// Renglón siguiente del mismo párrafo o celda.
pub(crate) fn renglon_debajo<'a>(fichas: &'a [Ficha], renglon: &[&Ficha]) -> Option<Vec<&'a Ficha>> {
    let u = *renglon.last()?;
    // El OCR puede dar cada renglón como un párrafo: valen si empiezan a la misma altura.
    let inicio = |grupo: usize| fichas.iter().filter(|f| f.grupo == grupo).map(|f| f.caja.x).fold(f32::MAX, f32::min);
    let borde = inicio(u.grupo);
    let mismo = |f: &Ficha| {
        f.grupo == u.grupo || (!f.en_celda && !u.en_celda && (inicio(f.grupo) - borde).abs() < 0.6 * u.caja.alto)
    };
    let debajo = fichas.iter().filter(|f| {
        let hueco = f.caja.y - u.caja.abajo();
        hueco > -0.5 * u.caja.alto && hueco < u.caja.alto && !mismo_renglon(&f.caja, &u.caja) && mismo(f)
    });
    renglones(debajo).into_iter().next()
}

/// Busca el texto fijo que nombra el dato: dentro del recuadro, a su izquierda o encima.
fn buscar_etiqueta(fichas: &[Ficha], zona: &Rect) -> Option<Etiqueta> {
    let crear = |f: &[&Ficha], dentro: bool| {
        let texto = f.iter().map(|f| f.texto.as_str()).collect::<Vec<_>>().join(" ");
        let letras = texto.chars().filter(|c| c.is_alphabetic()).count();
        let cifras = texto.chars().filter(char::is_ascii_digit).count();
        let caja = Rect::envolver(f.iter().map(|f| &f.caja))?;
        (letras >= 2 && letras > cifras).then_some(Etiqueta { texto, caja, dentro })
    };
    let filas = renglones(fichas.iter().filter(|f| dentro(&f.caja, zona)));
    let cogidas: usize = filas.iter().map(Vec::len).sum();
    if let Some(primera) = filas.first() {
        let fin = primera.iter().take(6).position(|f| f.texto.ends_with(':') && f.texto.len() > 1);
        if let Some(i) = fin.filter(|i| i + 1 < cogidas) {
            return crear(&primera[..=i], true);
        }
    }

    let guia = filas.first().map_or(*zona, |f| f[0].caja);
    // La etiqueta suele ir con el primer renglón, pero en una tabla queda centrada
    // junto a un dato de varios.
    let bloque = Rect::envolver(filas.iter().flatten().map(|f| &f.caja)).unwrap_or(*zona);
    let a_la_izquierda = |guia: &Rect| {
        let mut v: Vec<&Ficha> = fichas
            .iter()
            .filter(|f| !dentro(&f.caja, zona) && f.caja.centro().0 < zona.x.max(guia.x) && mismo_renglon(&f.caja, guia))
            .collect();
        v.sort_by(|a, b| b.caja.x.total_cmp(&a.caja.x));
        // Solo el renglón de la palabra más cercana.
        if let Some(&primera) = v.first() {
            v.retain(|f| mismo_renglon(&f.caja, &primera.caja));
        }
        v
    };
    let mut izquierda = a_la_izquierda(&guia);
    if izquierda.is_empty() {
        izquierda = a_la_izquierda(&bloque);
    }
    let hueco = izquierda.first().map_or(f32::MAX, |f| zona.x - f.caja.derecha());
    let frase = |v: Vec<&Ficha>| -> Vec<Ficha> {
        let mut salida: Vec<Ficha> = Vec::new();
        for f in v {
            let sigue = salida.last().is_none_or(|u| {
                u.grupo == f.grupo && u.caja.x - f.caja.derecha() < 0.8 * u.caja.alto && !f.texto.ends_with(':')
            });
            if !sigue || salida.len() == 6 {
                break;
            }
            salida.push(f.clone());
        }
        salida.reverse();
        salida
    };
    let izquierda = frase(izquierda);
    let izquierda = crear(&izquierda.iter().collect::<Vec<_>>(), false);

    let encima: Vec<&Ficha> = fichas
        .iter()
        .filter(|f| {
            let distancia = guia.y - f.caja.abajo();
            f.caja.solape_x(zona) > 0.0
                && !dentro(&f.caja, zona)
                && distancia > -0.5 * f.caja.alto
                && distancia < 1.5 * f.caja.alto.min(guia.alto)
                && f.caja.alto < 2.5 * guia.alto
                && !mismo_renglon(&f.caja, &guia)
        })
        .collect();
    let encima = renglones(encima).pop().and_then(|f| crear(&f[..f.len().min(6)], false));

    let con_dos_puntos = |e: &Option<Etiqueta>| e.as_ref().is_some_and(|e| e.texto.ends_with(':'));
    if con_dos_puntos(&izquierda) || encima.is_none() || (hueco < 40.0 && izquierda.is_some() && !con_dos_puntos(&encima)) {
        izquierda
    } else {
        encima
    }
}

/// Propone nombre y tipo para un recuadro recién dibujado.
pub fn sugerir(doc: &Documento, pagina: u32, zona: Rect) -> Campo {
    let mut campo = Campo::nuevo("Campo", TipoCampo::Texto, pagina, zona);
    let Some(p) = doc.paginas.iter().find(|p| p.numero == pagina) else { return campo };
    let fichas = fichas(p);
    if tabla_en(p, &zona).is_some_and(|b| b.tabla.as_ref().is_some_and(|t| filas_y_columnas(t, &zona))) {
        campo.tipo = TipoCampo::Tabla;
        campo.nombre = "Tabla".into();
        campo.preparar(p, &fichas);
        return campo;
    }
    campo.preparar(p, &fichas);
    if let Some(e) = &campo.etiqueta {
        let nombre = e.texto.trim().trim_end_matches([':', '.', ' ']);
        let corto: String = nombre.chars().take(60).collect();
        if !corto.is_empty() {
            campo.nombre = corto;
        }
    }
    let texto = crate::extraer::leer_en(p, &fichas, &campo).texto;
    campo.tipo = TipoCampo::Texto;
    // Solo se propone un tipo si el dato ocupa casi todo el recuadro.
    use TipoCampo::*;
    let orden = [Correo, Iban, Nif, Fecha, Telefono, Importe, Numero];
    for tipo in orden {
        let una_palabra_mas = texto.split_whitespace().count();
        if una_palabra_mas > tipo.palabras() + 1 {
            continue;
        }
        let Some(r) = tipo.exacto(&texto.replace('\n', " ")).filter(|r| r.aviso.is_none()) else { continue };
        let decimales = r.valor.rsplit_once('.').is_some_and(|(_, d)| d.len() == 2);
        // Un código como «00123» no es una cantidad.
        let codigo = texto.starts_with('0') && !r.valor.starts_with('0');
        if (tipo == Importe && !decimales && !texto.contains(['€', '$'])) || (tipo == Numero && codigo) {
            continue;
        }
        campo.tipo = tipo;
        break;
    }
    campo
}

/// El recuadro abarca al menos dos filas y dos columnas de la tabla.
fn filas_y_columnas(tabla: &ce_modelo::Tabla, zona: &Rect) -> bool {
    let cogidas: Vec<_> = tabla.celdas.iter().filter(|c| dentro(&c.caja, zona)).collect();
    let varias = |f: fn(&ce_modelo::Celda) -> u32| cogidas.windows(2).any(|w| f(w[0]) != f(w[1]));
    varias(|c| c.fila) && varias(|c| c.columna)
}

impl Plantilla {
    /// Crea una plantilla a partir de los recuadros marcados en un documento de muestra.
    ///
    /// Guarda también palabras de la muestra que quedan fuera de los recuadros,
    /// para reconocer el impreso y recolocar las zonas.
    pub fn crear(nombre: impl Into<String>, muestra: &Documento, mut campos: Vec<Campo>) -> Self {
        let mut paginas = Vec::new();
        for p in &muestra.paginas {
            let fichas = fichas(p);
            let mut zonas = Vec::new();
            for c in campos.iter_mut().filter(|c| c.pagina == p.numero) {
                c.preparar(p, &fichas);
                // La etiqueta sí es fija, aunque se haya metido en el recuadro.
                zonas.push(c.zona);
            }
            let anclas = elegir_anclas(&fichas, &zonas);
            paginas.push(PaginaModelo { numero: p.numero, ancho: p.ancho, alto: p.alto, anclas });
        }
        Self { version_plantilla: VERSION_PLANTILLA, nombre: nombre.into(), paginas, campos }
    }

    /// Quita las referencias que no aparecen en otro documento del mismo tipo,
    /// como el nombre o la dirección del cliente de la muestra.
    ///
    /// Con uno o dos documentos basta para reconocer mejor el impreso. No cambia
    /// nada si el documento no se parece; devuelve si ha cambiado algo.
    pub fn afinar(&mut self, doc: &Documento) -> bool {
        let mut cambia = false;
        let campos = &mut self.campos;
        for m in &mut self.paginas {
            let mejor = doc
                .paginas
                .iter()
                .filter_map(|p| ajustar(&m.anclas, &fichas(p), p.alto))
                .max_by(|a, b| a.parecido.total_cmp(&b.parecido));
            let Some(a) = mejor.filter(|a| a.parecido >= 0.3) else { continue };
            // Un texto de al lado que cambia de un documento a otro no era una etiqueta.
            let todas: Vec<Vec<Ficha>> = doc.paginas.iter().map(fichas).collect();
            for c in campos.iter_mut().filter(|c| c.pagina == m.numero) {
                let frase = c.etiqueta.as_ref().map(|e| claves(&e.texto));
                let falta = |f: &Vec<String>| todas.iter().all(|t| buscar_frase(&renglones(t), f).is_empty());
                if frase.is_some_and(|f| falta(&f)) {
                    c.etiqueta = None;
                    cambia = true;
                }
            }
            let halladas = a.halladas.iter().filter(|h| **h).count();
            if halladas >= 10 && halladas < m.anclas.len() {
                let mut h = a.halladas.iter();
                m.anclas.retain(|_| *h.next().expect("una por ancla"));
                cambia = true;
            }
        }
        cambia
    }

    pub fn a_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("la plantilla siempre se puede escribir en JSON")
    }

    pub fn desde_json(json: &str) -> io::Result<Self> {
        let p: Self = serde_json::from_str(json)?;
        if p.version_plantilla != VERSION_PLANTILLA {
            let texto = format!("versión de plantilla {} no admitida", p.version_plantilla);
            return Err(io::Error::new(io::ErrorKind::InvalidData, texto));
        }
        Ok(p)
    }

    pub fn guardar(&self, ruta: impl AsRef<Path>) -> io::Result<()> {
        std::fs::write(ruta, self.a_json())
    }

    pub fn cargar(ruta: impl AsRef<Path>) -> io::Result<Self> {
        Self::desde_json(&std::fs::read_to_string(ruta)?)
    }
}

/// Elige la plantilla que corresponde a un documento y cuánto se parece, de 0 a 1.
pub fn elegir<'a>(plantillas: &'a [Plantilla], doc: &Documento) -> Option<(&'a Plantilla, f32)> {
    let parecido = |p: &'a Plantilla| (p, p.parecido(doc));
    plantillas.iter().map(parecido).filter(|(_, n)| *n >= PARECIDO_MINIMO).max_by(|a, b| a.1.total_cmp(&b.1))
}

/// Por debajo, se considera que el documento es de otro tipo.
pub(crate) const PARECIDO_MINIMO: f32 = 0.25;
