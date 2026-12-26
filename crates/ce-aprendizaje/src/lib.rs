//! Aprendizaje local a partir de correcciones.
//!
//! Es una IA pequeña a propósito: ocupa un par de megas, aprende al instante y
//! casi no gasta CPU. Aprende cinco cosas:
//!
//! 1. **Palabras** mal leídas y su corrección.
//! 2. **Confusiones** de letras (`rn` por `m`), que junto con un diccionario
//!    español permiten proponer correcciones de palabras nuevas.
//! 3. **Cuándo fiarse** de una propuesta: lo decide una neurona ([`juez`]), que mira
//!    qué otras lecturas veía posibles el OCR y qué palabras hay al lado ([`contexto`]).
//! 4. **Tipos de bloque**: qué aspecto tienen los que se han cambiado.
//! 5. **Zonas marcadas** y líneas de tablas, para repetirlas en los documentos
//!    iguales ([`ZonaAprendida`]).
//!
//! El programa trae un aprendizaje [`base`](Perfil::con_base), entrenado con PDF
//! escaneados reales. Lo que corrige cada usuario se suma encima.
//!
//! Las palabras con cifras nunca se tocan: un importe o un NIF «corregido» por
//! parecido sería peor que uno mal leído. Todo cambio deja constancia del valor
//! anterior en `texto_ocr` o `tipo_detectado`.

mod alinear;
mod contexto;
mod juez;
mod lexico;
mod tipos;
mod zonas;

use alinear::{cambio_de_letras, parejas};
use ce_modelo::{Bloque, Documento, Lectura, OrigenTexto, Pagina, Palabra, TipoBloque};
use juez::{Juez, Propuesta, Senales};
pub use lexico::{cortes, sin_sentido};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::{fs, io, path::Path};
use tipos::EjemploTipo;
use zonas::PaginaAprendida;
pub use zonas::{ClaseZona, Rejilla, ZonaAprendida};

const VERSION_PERFIL: u32 = 2;
const MAX_VOCABULARIO: usize = 200_000;
const MAX_EJEMPLOS: usize = 2_000;
/// Probabilidad mínima para aplicar una corrección a una palabra nueva.
const SEGURIDAD: f32 = 0.7;
/// Cuánto más probable es que esté mal una palabra que no se conoce, a igual lectura.
const RECELO: f32 = 4.5;
/// Cuánto cambia el juez con cada corrección del usuario.
const PASO_USUARIO: f32 = 0.25;
/// Veces que cuenta cada confusión de letras que confirma el usuario.
const PESO_USUARIO: u32 = 5;
/// Por encima de esta frecuencia (log10) una palabra es demasiado corriente
/// para cambiarla siempre por haberla corregido una vez.
const CORRIENTE: f32 = -5.0;

/// Veces que una confusión de letras resultó cierta y falsa.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
struct Votos(u32, u32);

type Confusiones = BTreeMap<String, BTreeMap<String, Votos>>;

/// Lo aprendido. Se guarda en un archivo JSON que no sale del equipo.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Perfil {
    version: u32,
    /// Lectura del OCR → texto correcto → veces.
    palabras: BTreeMap<String, BTreeMap<String, u32>>,
    /// Letras leídas → letras correctas → votos.
    confusiones: Confusiones,
    /// Palabras que se sabe que están bien, en minúsculas.
    vocabulario: BTreeMap<String, u32>,
    juez: Juez,
    /// El que decide cuando no se sabe qué otras lecturas veía el OCR. Solo está en la
    /// base: lo que enseña el usuario se suma igual a los dos.
    juez_a_ciegas: Juez,
    tipos: Vec<EjemploTipo>,
    /// Lo que el usuario ha marcado en cada modelo de página.
    zonas: Vec<PaginaAprendida>,
    /// Aprendizaje que trae el programa. No se guarda con el del usuario.
    #[serde(skip)]
    base: Option<&'static Perfil>,
}

/// Una palabra revisada a mano, para entrenar.
#[derive(Debug, Clone, PartialEq)]
pub struct Ejemplo {
    pub leida: String,
    pub correcta: String,
    pub confianza: f32,
    pub entorno: Entorno,
}

/// Lo que ayuda a saber si una palabra está bien leída, además de ella misma.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entorno {
    /// Otras lecturas que veía posibles el OCR.
    lecturas: Vec<Lectura>,
    antes: Option<String>,
    despues: Option<String>,
    tildes: Tildes,
}

/// Si el documento pone las tildes, en logaritmo: negativo es que no. Muchos no las
/// ponen en las mayúsculas, y hay que dejarlos como están.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Tildes {
    minusculas: f32,
    mayusculas: f32,
}

impl Tildes {
    fn de<'a>(palabras: impl Iterator<Item = &'a Palabra>) -> Self {
        // Palabras con tilde y sin la que deberían llevar, en minúsculas y en mayúsculas.
        let mut cuenta = [[0.5f32; 2]; 2];
        for p in palabras.filter(|p| p.confianza >= CLARA) {
            let nucleo = separar_signos(&p.texto).1;
            if nucleo.chars().count() < 4 || !solo_letras(nucleo) {
                continue;
            }
            let clase = usize::from(!nucleo.chars().any(char::is_lowercase));
            let minusculas = nucleo.to_lowercase();
            if juez::sin_tildes(&minusculas) != minusculas {
                cuenta[clase][0] += 1.0;
            } else if !lexico::en_diccionario(&minusculas) && lexico::solo_falta_tilde(&minusculas) {
                cuenta[clase][1] += 1.0;
            }
        }
        let [minusculas, mayusculas] = cuenta.map(|[con, sin]| (con / sin).ln());
        Self { minusculas, mayusculas }
    }
}

impl Entorno {
    /// El entorno de cada palabra de un texto seguido.
    fn de(texto: &[&Palabra], i: usize, tildes: Tildes) -> Self {
        let vecina = |i: Option<usize>| i.and_then(|i| texto.get(i)).map(|p| p.texto.as_str());
        let p = texto[i];
        Self {
            lecturas: p.lecturas.clone(),
            antes: contexto::antes(vecina(i.checked_sub(1)), &p.texto),
            despues: contexto::despues(&p.texto, vecina(Some(i + 1))),
            tildes,
        }
    }

    /// Los entornos de las palabras de una página, dada como textos seguidos.
    pub fn de_pagina(textos: &[Vec<&Palabra>]) -> Vec<Vec<Self>> {
        let tildes = Tildes::de(textos.iter().flatten().copied());
        textos.iter().map(|t| (0..t.len()).map(|i| Self::de(t, i, tildes)).collect()).collect()
    }

    /// Logaritmo de cuánto más probable es `nueva` según el OCR. `None` si no lo dijo.
    fn ventaja(&self, nueva: &str, confianza: f32) -> Option<f32> {
        if confianza >= SIN_DUDA {
            return Some(VENTAJA_MINIMA);
        }
        let ultima = self.lecturas.iter().map(|l| l.ventaja).reduce(f32::min)?;
        let suya = self.lecturas.iter().filter(|l| separar_signos(&l.texto).1 == nueva).map(|l| l.ventaja).reduce(f32::max);
        // Si no está entre las que dio, es menos probable que todas ellas.
        Some(suya.unwrap_or(ultima.min(0.0) - 2.0).max(VENTAJA_MINIMA))
    }

    fn encaje(&self, palabra: &str) -> f32 {
        let palabra = palabra.to_lowercase();
        let antes = self.antes.as_ref().map_or(0.0, |a| contexto::afinidad(a, &palabra));
        antes + self.despues.as_ref().map_or(0.0, |d| contexto::afinidad(&palabra, d))
    }
}

/// Lo que ha aportado una corrección.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Aprendido {
    pub palabras: usize,
    pub tipos: usize,
    /// Zonas marcadas y tablas con las líneas cambiadas.
    pub zonas: usize,
}

/// Con esta confianza el OCR no da otras lecturas, porque no tiene dudas.
const SIN_DUDA: f32 = 0.9995;
/// Confianza a partir de la cual una palabra sirve para saber cómo escribe el documento.
const CLARA: f32 = 0.99;
/// Ventaja, en logaritmo, que se da a lo que el OCR no ve posible.
const VENTAJA_MINIMA: f32 = -12.0;

/// Una corrección posible, con las letras que cambia y sus señales para el juez.
struct Candidata {
    letras: (String, String),
    nueva: String,
    senales: Senales,
}

/// Recorre los cambios de una sola letra: otra en su lugar, una de más o una de menos.
///
/// Las que faltan o sobran se dan junto a una vecina, como en las confusiones.
fn una_letra(leida: &str, probar: &mut impl FnMut(usize, &str, &str)) {
    const LETRAS: &str = "abcdefghijklmnopqrstuvwxyzáéíóúüñ";
    let mayusculas = !leida.chars().any(char::is_lowercase);
    let letras: Vec<(usize, char)> = leida.char_indices().collect();
    for (k, &(i, c)) in letras.iter().enumerate() {
        let actual = &leida[i..i + c.len_utf8()];
        let grande = mayusculas || (k == 0 && c.is_uppercase());
        for l in LETRAS.chars() {
            let nueva = if grande { l.to_uppercase().next().unwrap_or(l) } else { l };
            probar(i, actual, &nueva.to_string());
            probar(i, actual, &format!("{c}{}", if mayusculas { nueva } else { l }));
        }
        if let Some(&(j, siguiente)) = letras.get(k + 1) {
            let par = &leida[i..j + siguiente.len_utf8()];
            probar(i, par, actual);
        }
    }
}

/// Separa los signos que rodean a la palabra: `«casa»,` → (`«`, `casa`, `»,`).
fn separar_signos(t: &str) -> (&str, &str, &str) {
    let nucleo = t.trim_matches(|c: char| !c.is_alphanumeric());
    if nucleo.is_empty() {
        return (t, "", "");
    }
    let i = t.find(nucleo).unwrap_or(0);
    (&t[..i], nucleo, &t[i + nucleo.len()..])
}

/// «art1culo»: una palabra en la que se ha colado una cifra, y no un código.
fn cifra_colada(t: &str) -> bool {
    let cifras = t.chars().filter(char::is_ascii_digit).count();
    cifras == 1 && t.chars().count() >= 4 && t.chars().all(|c| c.is_alphabetic() || c.is_ascii_digit())
}

/// Indica si `nueva` es `leida` sin su primera o su última letra, y esa letra sobra de verdad.
///
/// Solo sobran las que se leen de una mancha o de una raya, y las repetidas. En los demás
/// casos es una palabra cortada, o dos pegadas: «derechosy», «TÍTULOI». Las dos van en
/// minúsculas: «OMañana» tampoco es «mañana», sino el nombre de una casilla redonda.
fn pierde_un_extremo(leida: &str, nueva: &str) -> bool {
    let raya = |c: char| matches!(c, 'l' | 'i');
    let mut letras = leida.chars();
    if let Some(primera) = letras.next()
        && letras.as_str() == nueva
    {
        return !raya(primera) && !nueva.starts_with(primera);
    }
    let mut letras = leida.chars();
    letras.next_back().is_some_and(|ultima| letras.as_str() == nueva && !nueva.ends_with(ultima))
}

fn solo_letras(t: &str) -> bool {
    // «Nº» y «1ª» no son palabras, aunque para Unicode sean letras.
    !t.is_empty() && t.chars().all(|c| (c.is_alphabetic() && !matches!(c, 'º' | 'ª')) || c == '-')
}

impl Perfil {
    /// Perfil nuevo que parte de lo que ya sabe el programa.
    pub fn con_base() -> Self {
        static BASE: OnceLock<Perfil> = OnceLock::new();
        let base = BASE.get_or_init(|| serde_json::from_str(include_str!("../datos/base.json")).expect("base válida"));
        Self { base: Some(base), ..Self::default() }
    }

    /// Lee el perfil del usuario. Si el archivo no existe, empieza uno nuevo.
    pub fn cargar(ruta: impl AsRef<Path>) -> io::Result<Self> {
        match fs::read_to_string(ruta) {
            Ok(json) => {
                let mut perfil: Self = serde_json::from_str(&json)?;
                if perfil.version > VERSION_PERFIL {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "el perfil de aprendizaje es de una versión más nueva del programa",
                    ));
                }
                perfil.juez.descartar_si_es_antiguo();
                Ok(Self { base: Self::con_base().base, ..perfil })
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::con_base()),
            Err(e) => Err(e),
        }
    }

    pub fn guardar(&self, ruta: impl AsRef<Path>) -> io::Result<()> {
        let ruta = ruta.as_ref();
        if let Some(carpeta) = ruta.parent() {
            fs::create_dir_all(carpeta)?;
        }
        // Se escribe aparte y se renombra: un corte de luz no estropea lo aprendido.
        let temporal = ruta.with_extension("tmp");
        let perfil = Self { version: VERSION_PERFIL, ..self.clone() };
        fs::write(&temporal, serde_json::to_string(&perfil)?)?;
        fs::rename(temporal, ruta)
    }

    /// Aprende de un documento comparándolo con su versión corregida.
    ///
    /// Los bloques se emparejan por su identificador. Solo cuentan las páginas
    /// en las que el usuario ha cambiado algo: las demás quizá no las ha mirado.
    /// Del texto digital no se aprenden palabras, solo tipos de bloque y zonas.
    pub fn aprender(&mut self, original: &Documento, corregido: &Documento) -> Aprendido {
        let mut total = Aprendido::default();
        for antes in &original.paginas {
            let Some(despues) = corregido.paginas.iter().find(|p| p.numero == antes.numero) else { continue };
            let pares: Vec<(&Bloque, &Bloque)> = antes
                .bloques
                .iter()
                .filter_map(|a| Some((a, despues.bloques.iter().find(|b| b.id == a.id)?)))
                .collect();
            // En el texto digital no hay errores de lectura: cambiarlo es otra redacción.
            let digital = antes.origen == OrigenTexto::Digital;
            let cambia = |(a, b): &(&Bloque, &Bloque)| {
                a.tipo != b.tipo || !digital && !a.palabras().map(|p| &p.texto).eq(b.palabras().map(|p| &p.texto))
            };
            // Las zonas nuevas no tienen identificador de antes: se emparejan por su sitio.
            let nuevos = despues.bloques.iter().filter(|b| antes.bloques.iter().all(|a| a.id != b.id));
            for b in nuevos {
                let suyo = |a: &&Bloque| a.caja.dentro_de(&b.caja) > 0.6 && pares.iter().all(|(p, _)| p.id != a.id);
                for a in antes.bloques.iter().filter(suyo) {
                    total.tipos += usize::from(self.aprender_tipo(a, antes, b.tipo) && a.tipo != b.tipo);
                }
            }
            total.zonas += zonas::aprender(&mut self.zonas, antes, despues);
            if !pares.iter().any(cambia) {
                continue;
            }
            for (a, b) in pares {
                if a.tipo != b.tipo {
                    total.tipos += 1;
                }
                self.aprender_tipo(a, antes, b.tipo);
                let (pa, pb): (Vec<&Palabra>, Vec<&Palabra>) = (a.palabras().collect(), if digital { a } else { b }.palabras().collect());
                for (i, j) in parejas(&pa, &pb, |x, y| x.texto == y.texto) {
                    let leida = pa[i].texto_ocr.as_deref().unwrap_or(&pa[i].texto);
                    let cuenta = self.aprender_palabra(leida, &pb[j].texto, pa[i].confianza);
                    total.palabras += usize::from(cuenta && pa[i].texto != pb[j].texto);
                }
                self.observar(pb.iter().map(|p| p.texto.as_str()));
            }
        }
        total
    }

    /// Aprende de una palabra revisada, también si estaba bien leída.
    /// Devuelve `false` si no es utilizable.
    pub fn aprender_palabra(&mut self, leida: &str, correcta: &str, confianza: f32) -> bool {
        let (_, leida, _) = separar_signos(leida);
        let (_, correcta, _) = separar_signos(correcta);
        // Si el OCR leyó una cifra donde hay una letra también sirve; lo que no se
        // aprende es a cambiar cifras por otras cifras.
        if leida.is_empty() || !solo_letras(correcta) {
            return false;
        }
        let candidatas = self.candidatas(leida, confianza, &Entorno::default());
        let (senales, buena) = respuesta(&candidatas, correcta);
        self.juez.ajustar(self.base.map(|b| &b.juez_a_ciegas), &senales, buena, PASO_USUARIO);
        self.votar(leida, correcta);
        if leida != correcta || self.palabras.contains_key(leida) {
            *self.palabras.entry(leida.into()).or_default().entry(correcta.into()).or_default() += 1;
        }
        true
    }

    /// Apunta qué confusiones ha confirmado o desmentido una palabra revisada.
    fn votar(&mut self, leida: &str, correcta: &str) {
        if let Some((a, b)) = self.tentacion(leida, correcta) {
            self.confusiones.entry(a).or_default().entry(b).or_default().1 += 1;
        }
        if leida != correcta
            && let Some((a, b)) = cambio_de_letras(leida, correcta)
        {
            self.confusiones.entry(a).or_default().entry(b).or_default().0 += 1;
        }
    }

    /// Las letras de la propuesta más corriente, si es equivocada.
    fn tentacion(&self, leida: &str, correcta: &str) -> Option<(String, String)> {
        let uso = |c: &Candidata| {
            let minusculas = c.nueva.to_lowercase();
            juez::frecuencia(&minusculas, self.vocabulario.get(&minusculas).copied().unwrap_or(0))
        };
        let mejor = self.candidatas(leida, 0.0, &Entorno::default()).into_iter().max_by(|a, b| uso(a).total_cmp(&uso(b)))?;
        (mejor.nueva != correcta).then_some(mejor.letras)
    }

    /// Entrena desde cero las confusiones y el juez con palabras revisadas.
    ///
    /// Es para preparar el aprendizaje base; no guarda ninguna de las palabras.
    pub fn entrenar(&mut self, ejemplos: &[Ejemplo]) {
        let limpios: Vec<(&str, &str, &Ejemplo)> = ejemplos
            .iter()
            .map(|e| (separar_signos(&e.leida).1, separar_signos(&e.correcta).1, e))
            .filter(|(_, correcta, _)| solo_letras(correcta))
            .collect();
        // Primero solo las confusiones ciertas: las falsas dependen de conocerlas todas.
        for (leida, correcta, _) in &limpios {
            if let Some((a, b)) = (leida != correcta).then(|| cambio_de_letras(leida, correcta)).flatten() {
                self.confusiones.entry(a).or_default().entry(b).or_default().0 += 1;
            }
        }
        // Las que se han visto una sola vez son casi siempre casualidad.
        self.confusiones.values_mut().for_each(|d| d.retain(|_, v| v.0 > 1));
        self.confusiones.retain(|_, d| !d.is_empty());
        let falsas: Vec<_> = limpios.iter().filter_map(|(l, c, _)| self.tentacion(l, c)).collect();
        for (a, b) in falsas {
            if let Some(v) = self.confusiones.get_mut(&a).and_then(|d| d.get_mut(&b)) {
                v.1 += 1;
            }
        }
        // Lo que corrige el usuario llega sin las demás lecturas del OCR: hace falta otro
        // juez que sepa decidir sin ellas.
        let casos = |entorno: fn(&Ejemplo) -> Entorno| -> Vec<(Vec<Senales>, Option<usize>)> {
            // Las que no traen las lecturas del OCR solo sirven para las confusiones.
            let leidas = limpios.iter().filter(|(_, _, e)| e.confianza >= SIN_DUDA || !e.entorno.lecturas.is_empty());
            let respuestas = leidas.map(|(leida, correcta, e)| respuesta(&self.candidatas(leida, e.confianza, &entorno(e)), correcta));
            respuestas.filter(|(senales, _)| !senales.is_empty()).collect()
        };
        let (completos, a_ciegas) = (casos(|e| e.entorno.clone()), casos(|e| Entorno { lecturas: Vec::new(), ..e.entorno.clone() }));
        self.juez.entrenar(&completos);
        self.juez_a_ciegas.entrenar(&a_ciegas);
    }

    fn aprender_tipo(&mut self, bloque: &Bloque, pagina: &Pagina, correcto: TipoBloque) -> bool {
        let Some(e) = EjemploTipo::nuevo(bloque, pagina, correcto) else { return false };
        if self.tipos.len() >= MAX_EJEMPLOS {
            self.tipos.remove(0);
        }
        self.tipos.push(e);
        true
    }

    /// Lo que el usuario ha marcado en otra página igual, colocado en esta.
    pub fn zonas_para(&self, pagina: &Pagina) -> Vec<ZonaAprendida> {
        zonas::para(&self.zonas, pagina)
    }

    /// Añade al vocabulario palabras que se sabe que están bien escritas.
    pub fn observar<'a>(&mut self, palabras: impl IntoIterator<Item = &'a str>) {
        for p in palabras {
            let (_, p, _) = separar_signos(p);
            if p.chars().count() < 3 || !solo_letras(p) {
                continue;
            }
            let p = p.to_lowercase();
            if self.vocabulario.len() < MAX_VOCABULARIO || self.vocabulario.contains_key(&p) {
                *self.vocabulario.entry(p).or_default() += 1;
            }
        }
    }

    /// Propone una corrección para una palabra leída por el OCR.
    pub fn corregir(&self, palabra: &str, confianza: f32) -> Option<String> {
        self.revisar(palabra, confianza, &Entorno::default()).0
    }

    /// La corrección de una palabra, si es segura, y si no, la probabilidad de que
    /// haya que cambiarla.
    fn revisar(&self, palabra: &str, confianza: f32, entorno: &Entorno) -> (Option<String>, f32) {
        let (antes, nucleo, despues) = separar_signos(palabra);
        if let Some(nuevo) = self.de_memoria(nucleo) {
            return (Some(format!("{antes}{nuevo}{despues}")), 1.0);
        }
        // Si el usuario ya ha revisado esta lectura, manda lo que dijo.
        if self.palabras.contains_key(nucleo) {
            return (None, 0.0);
        }
        match self.proponer_en(palabra, confianza, entorno) {
            Some((nueva, p)) if p >= SEGURIDAD => (Some(nueva), p),
            Some((_, p)) => (None, p),
            None => (None, 0.0),
        }
    }

    fn de_memoria(&self, leida: &str) -> Option<String> {
        let opciones = self.palabras.get(leida)?;
        let (mejor, votos) = opciones.iter().max_by_key(|(_, n)| **n)?;
        // Una palabra que existe no se cambia siempre por haberla corregido una vez.
        let otros = opciones.values().sum::<u32>() - votos;
        let minusculas = leida.to_lowercase();
        let existe = self.vocabulario.contains_key(&minusculas)
            || lexico::frecuencia(&minusculas).is_some_and(|f| f > CORRIENTE);
        (mejor != leida && *votos > otros && !existe).then(|| mejor.clone())
    }

    fn conocida(&self, palabra: &str) -> bool {
        let minusculas = palabra.to_lowercase();
        self.vocabulario.contains_key(&minusculas) || lexico::uso(&minusculas).is_some()
    }

    /// Confianza final de una palabra: baja si tiene letras de sobra para conocerla y no se conoce.
    fn recelar(&self, palabra: &str, confianza: f32) -> f32 {
        let (_, nucleo, _) = separar_signos(palabra);
        if nucleo.chars().count() < 3 || !solo_letras(nucleo) || self.conocida(nucleo) {
            return confianza;
        }
        confianza / (confianza + RECELO * (1.0 - confianza))
    }

    /// La mejor corrección posible de una palabra y la probabilidad de que acierte.
    ///
    /// Sirve también para sugerir cambios dudosos sin aplicarlos.
    pub fn proponer(&self, leida: &str, confianza: f32) -> Option<(String, f32)> {
        self.proponer_en(leida, confianza, &Entorno::default())
    }

    /// Como [`Self::proponer`], sabiendo además qué hay alrededor de la palabra.
    pub fn proponer_en(&self, palabra: &str, confianza: f32, entorno: &Entorno) -> Option<(String, f32)> {
        let (antes, leida, despues) = separar_signos(palabra);
        let candidatas = self.candidatas(leida, confianza, entorno);
        let senales: Vec<Senales> = candidatas.iter().map(|c| c.senales).collect();
        let a_ciegas = confianza < SIN_DUDA && entorno.lecturas.is_empty();
        fn elegir(p: &Perfil, a_ciegas: bool) -> &Juez {
            if a_ciegas { &p.juez_a_ciegas } else { &p.juez }
        }
        let probabilidades = match self.base {
            Some(base) => self.juez.probabilidades(Some(elegir(base, a_ciegas)), &senales),
            None => elegir(self, a_ciegas).probabilidades(None, &senales),
        };
        let (mejor, p) = candidatas.into_iter().zip(probabilidades).max_by(|a, b| a.1.total_cmp(&b.1))?;
        // «nive!» es «nivel», y no «nivel!»: el signo era la letra que falta.
        let letras = |t: &str| t.chars().count();
        let otra = entorno.lecturas.iter().find(|l| separar_signos(&l.texto).1 == mejor.nueva);
        if let Some(l) = otra.filter(|l| letras(&mejor.nueva) > letras(leida) && letras(&l.texto) == letras(palabra)) {
            return Some((l.texto.clone(), p));
        }
        Some((format!("{antes}{}{despues}", mejor.nueva), p))
    }

    /// Palabras conocidas que podrían ser la correcta: otras lecturas del OCR, y las que
    /// salen de deshacer una confusión de letras o de cambiar una sola letra.
    fn candidatas(&self, leida: &str, confianza: f32, entorno: &Entorno) -> Vec<Candidata> {
        let letras = leida.chars().count();
        if letras < 2 || !(solo_letras(leida) || cifra_colada(leida)) {
            return Vec::new();
        }
        let uso = |t: &str| self.vocabulario.get(t).copied().unwrap_or(0);
        let en_minusculas = leida.to_lowercase();
        let existe = uso(&en_minusculas) > 0 || lexico::en_diccionario(&en_minusculas);
        if existe && confianza >= SIN_DUDA {
            return Vec::new();
        }
        let vale = |nueva: &str| {
            let minusculas = nueva.to_lowercase();
            // «Secretaría» no pasa a «Secretaria» sin más pruebas: si ha leído una tilde y
            // así existe, está.
            let quita_tilde = entorno.lecturas.is_empty() && self.conocida(&en_minusculas) && minusculas == juez::sin_tildes(leida);
            minusculas != en_minusculas && solo_letras(nueva) && self.conocida(&minusculas) && !quita_tilde && !pierde_un_extremo(&en_minusculas, &minusculas)
        };
        let mut halladas: BTreeMap<String, (String, String)> = BTreeMap::new();
        let tiene_minusculas = leida.chars().any(char::is_lowercase);
        for l in &entorno.lecturas {
            let nueva = separar_signos(&l.texto).1;
            let mezcla = tiene_minusculas && nueva.chars().skip(1).any(char::is_uppercase);
            // «MERCADO1» lleva una llamada a una nota: la cifra se cambia, pero no se quita.
            let falta_cifra = !solo_letras(leida) && nueva.chars().count() < letras;
            if nueva.chars().count() > 1 && !mezcla && !falta_cifra && vale(nueva) {
                halladas.insert(nueva.into(), cambio_de_letras(leida, nueva).unwrap_or_default());
            }
        }
        // Si la palabra existe y el OCR ha dicho entre cuáles duda, no hay más que buscar.
        if letras >= 3 && solo_letras(leida) && (!existe || entorno.lecturas.is_empty()) {
            let mut probar = |i: usize, a: &str, b: &str| {
                // «caracterIzados»: dentro de una palabra en minúsculas no va una mayúscula.
                let b = &if i > 0 && tiene_minusculas { b.to_lowercase() } else { b.to_string() };
                let nueva = format!("{}{b}{}", &leida[..i], &leida[i + a.len()..]);
                if vale(&nueva) {
                    halladas.entry(nueva).or_insert_with(|| (a.into(), b.clone()));
                }
            };
            for origen in [Some(self), self.base].into_iter().flatten() {
                for (a, destinos) in &origen.confusiones {
                    for (i, _) in leida.match_indices(a.as_str()) {
                        destinos.keys().for_each(|b| probar(i, a, b));
                    }
                }
            }
            una_letra(leida, &mut probar);
        }

        let encaje = entorno.encaje(leida);
        let candidata = |(nueva, letras): (String, (String, String))| {
            let Votos(ciertas, falsas) = self.votos(&letras.0, &letras.1);
            let senales = Propuesta {
                leida,
                nueva: &nueva,
                confianza,
                votos: (ciertas, falsas),
                usos: (uso(&en_minusculas), uso(&nueva.to_lowercase())),
                ventaja: entorno.ventaja(&nueva, confianza),
                encaje: entorno.encaje(&nueva) - encaje,
                tildes: if tiene_minusculas { entorno.tildes.minusculas } else { entorno.tildes.mayusculas },
            }
            .senales();
            Candidata { letras, nueva, senales }
        };
        halladas.into_iter().map(candidata).collect()
    }

    fn votos(&self, a: &str, b: &str) -> Votos {
        let de = |p: &Perfil| p.confusiones.get(a).and_then(|d| d.get(b)).copied().unwrap_or_default();
        let (mios, suyos) = (de(self), self.base.map(de).unwrap_or_default());
        // Lo que corrige una persona es de sus documentos y vale más que lo aprendido de otros.
        let peso = if self.base.is_some() { PESO_USUARIO } else { 1 };
        Votos(peso * mios.0 + suyos.0, peso * mios.1 + suyos.1)
    }

    /// Aplica lo aprendido a un documento recién analizado.
    ///
    /// El texto digital no se toca. Si cambia algún tipo de bloque devuelve
    /// `true`, y entonces hay que volver a numerar el documento.
    pub fn aplicar(&self, doc: &mut Documento) -> bool {
        let mut cambian_tipos = false;
        let ejemplos: Vec<&EjemploTipo> =
            self.base.iter().flat_map(|b| &b.tipos).chain(&self.tipos).collect();
        for pagina in &mut doc.paginas {
            let nuevos: Vec<Option<TipoBloque>> =
                pagina.bloques.iter().map(|b| tipos::predecir(&ejemplos, b, pagina)).collect();
            for (b, nuevo) in pagina.bloques.iter_mut().zip(nuevos) {
                if let Some(t) = nuevo {
                    b.tipo_detectado.get_or_insert(b.tipo);
                    b.tipo = t;
                    cambian_tipos = true;
                }
            }
            if pagina.origen == OrigenTexto::Digital
                || !lexico::parece_espanol(pagina.bloques.iter().flat_map(Bloque::palabras).map(|p| p.texto.as_str()))
            {
                continue;
            }
            let tildes = Tildes::de(pagina.bloques.iter().flat_map(Bloque::palabras));
            for bloque in &mut pagina.bloques {
                // Cada celda de una tabla es un texto aparte.
                let celdas = bloque.tabla.iter_mut().flat_map(|t| &mut t.celdas).map(|c| &mut c.lineas);
                for lineas in std::iter::once(&mut bloque.lineas).chain(celdas) {
                    let mut palabras: Vec<&mut Palabra> = lineas.iter_mut().flat_map(|l| &mut l.palabras).collect();
                    self.corregir_texto(&mut palabras, tildes);
                }
            }
        }
        cambian_tipos
    }

    /// Corrige palabras seguidas leídas por el OCR y ajusta su confianza. Las que llevan estilo son digitales y no se tocan.
    pub fn corregir_palabras<'a>(&self, palabras: impl IntoIterator<Item = &'a mut Palabra>) {
        let mut palabras: Vec<&mut Palabra> = palabras.into_iter().collect();
        let tildes = Tildes::de(palabras.iter().map(|p| &**p));
        self.corregir_texto(&mut palabras, tildes);
    }

    fn corregir_texto(&self, palabras: &mut [&mut Palabra], tildes: Tildes) {
        let mut cortada = false;
        for i in 0..palabras.len() {
            // Los trozos de una palabra partida con guion no están en ningún diccionario.
            let parte = palabras[i].texto.ends_with('-');
            let trozo = std::mem::replace(&mut cortada, parte) || parte;
            if trozo || palabras[i].estilo.is_some() {
                continue;
            }
            let cerca: Vec<&Palabra> = palabras[i.saturating_sub(1)..].iter().take(3).map(|p| &**p).collect();
            let entorno = Entorno::de(&cerca, i.min(1), tildes);
            let p = &mut *palabras[i];
            let (nueva, probabilidad) = self.revisar(&p.texto, p.confianza, &entorno);
            match nueva {
                Some(nueva) => p.texto_ocr = Some(std::mem::replace(&mut p.texto, nueva)),
                // No es tan seguro como para cambiarla, pero sí para avisar.
                None => p.confianza = p.confianza.min(1.0 - probabilidad),
            }
            p.confianza = self.recelar(&p.texto, p.confianza);
        }
    }

    pub fn resumen(&self) -> String {
        format!(
            "{} palabras corregidas, {} confusiones de letras, {} ejemplos de bloques, {} zonas marcadas y {} palabras de vocabulario",
            self.palabras.len(),
            self.confusiones.values().map(BTreeMap::len).sum::<usize>(),
            self.tipos.len(),
            zonas::cuantas(&self.zonas),
            self.vocabulario.len()
        )
    }
}

/// Las señales de unas candidatas y cuál es la correcta, si lo es alguna.
fn respuesta(candidatas: &[Candidata], correcta: &str) -> (Vec<Senales>, Option<usize>) {
    (candidatas.iter().map(|c| c.senales).collect(), candidatas.iter().position(|c| c.nueva == correcta))
}

#[cfg(test)]
mod pruebas;
