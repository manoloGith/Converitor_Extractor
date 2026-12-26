//! Aprendizaje local a partir de correcciones.
//!
//! Es una IA pequeña a propósito: ocupa un par de megas, aprende al instante y
//! casi no gasta CPU. Aprende cinco cosas:
//!
//! 1. **Palabras** mal leídas y su corrección.
//! 2. **Confusiones** de letras (`rn` por `m`), que junto con un vocabulario
//!    español permiten proponer correcciones de palabras nuevas.
//! 3. **Cuándo fiarse** de una propuesta: lo decide una neurona ([`juez`]).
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
mod juez;
mod lexico;
mod tipos;
mod zonas;

use alinear::{cambio_de_letras, parejas};
use ce_modelo::{Bloque, Documento, OrigenTexto, Pagina, Palabra, TipoBloque};
use juez::{Juez, Propuesta, Senales};
pub use lexico::{cortes, sin_sentido};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::{fs, io, path::Path};
use tipos::EjemploTipo;
use zonas::PaginaAprendida;
pub use zonas::{ClaseZona, Rejilla, ZonaAprendida};

const VERSION_PERFIL: u32 = 1;
const MAX_VOCABULARIO: usize = 200_000;
const MAX_EJEMPLOS: usize = 2_000;
/// Probabilidad mínima para aplicar una corrección a una palabra nueva.
const SEGURIDAD: f32 = 0.8;
/// Cuánto más probable es que esté mal una palabra que no se conoce, a igual lectura.
const RECELO: f32 = 4.5;
/// Cuánto cambia el juez con cada corrección del usuario.
const PASO_USUARIO: f32 = 0.05;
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
}

/// Lo que ha aportado una corrección.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Aprendido {
    pub palabras: usize,
    pub tipos: usize,
    /// Zonas marcadas y tablas con las líneas cambiadas.
    pub zonas: usize,
}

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

fn solo_letras(t: &str) -> bool {
    !t.is_empty() && t.chars().all(|c| c.is_alphabetic() || c == '-')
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
                let perfil: Self = serde_json::from_str(&json)?;
                if perfil.version > VERSION_PERFIL {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "el perfil de aprendizaje es de una versión más nueva del programa",
                    ));
                }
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
        for c in self.candidatas(leida, confianza) {
            let acierta = c.nueva == correcta;
            self.juez.ajustar(self.base.map(|b| &b.juez), &c.senales, acierta, PASO_USUARIO);
        }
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
        let mejor = self.candidatas(leida, 0.0).into_iter().max_by(|a, b| uso(a).total_cmp(&uso(b)))?;
        (mejor.nueva != correcta).then_some(mejor.letras)
    }

    /// Entrena desde cero las confusiones y el juez con palabras revisadas.
    ///
    /// Es para preparar el aprendizaje base; no guarda ninguna de las palabras.
    pub fn entrenar(&mut self, ejemplos: &[Ejemplo]) {
        let limpios: Vec<(&str, &str, f32)> = ejemplos
            .iter()
            .map(|e| (separar_signos(&e.leida).1, separar_signos(&e.correcta).1, e.confianza))
            .filter(|(leida, correcta, _)| solo_letras(leida) && solo_letras(correcta))
            .collect();
        // Primero solo las confusiones ciertas: las falsas dependen de conocerlas todas.
        for (leida, correcta, _) in &limpios {
            if let Some((a, b)) = (leida != correcta).then(|| cambio_de_letras(leida, correcta)).flatten() {
                self.confusiones.entry(a).or_default().entry(b).or_default().0 += 1;
            }
        }
        let falsas: Vec<_> = limpios.iter().filter_map(|(l, c, _)| self.tentacion(l, c)).collect();
        for (a, b) in falsas {
            self.confusiones.entry(a).or_default().entry(b).or_default().1 += 1;
        }
        let casos: Vec<(Senales, bool)> = limpios
            .iter()
            .flat_map(|(l, c, conf)| self.candidatas_sin_contarse(l, c, *conf))
            .collect();
        for vuelta in 0..400 {
            let paso = 0.1 / (1.0 + vuelta as f32 / 40.0);
            for (senales, acierta) in &casos {
                self.juez.ajustar(None, senales, *acierta, paso);
            }
            self.juez.moderar(0.002);
        }
    }

    /// Señales de cada propuesta, quitando el voto que dio la propia palabra.
    fn candidatas_sin_contarse(&self, leida: &str, correcta: &str, confianza: f32) -> Vec<(Senales, bool)> {
        self.propuestas(leida, confianza, |nueva, v| {
            if nueva == correcta { Votos(v.0.saturating_sub(1), v.1) } else { Votos(v.0, v.1.saturating_sub(1)) }
        })
        .into_iter()
        .map(|c| (c.senales, c.nueva == correcta))
        .collect()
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
        let (antes, nucleo, despues) = separar_signos(palabra);
        let nuevo = self.de_memoria(nucleo).or_else(|| self.por_parecido(nucleo, confianza))?;
        Some(format!("{antes}{nuevo}{despues}"))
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

    fn por_parecido(&self, leida: &str, confianza: f32) -> Option<String> {
        // Si el usuario ya ha revisado esta lectura, manda lo que dijo.
        if self.palabras.contains_key(leida) || self.vocabulario.contains_key(&leida.to_lowercase()) {
            return None;
        }
        // «Secretaría» no pasa a «Secretaria»: si ha leído una tilde y así existe, está.
        let quita_tilde = |nueva: &str| {
            self.conocida(leida) && nueva.to_lowercase() == juez::sin_tildes(leida) && nueva.to_lowercase() != leida.to_lowercase()
        };
        self.proponer(leida, confianza).filter(|(nueva, p)| *p >= SEGURIDAD && !quita_tilde(nueva)).map(|(nueva, _)| nueva)
    }

    fn conocida(&self, palabra: &str) -> bool {
        let minusculas = palabra.to_lowercase();
        self.vocabulario.contains_key(&minusculas) || lexico::frecuencia(&minusculas).is_some()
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
        let base = self.base.map(|b| &b.juez);
        self.candidatas(leida, confianza)
            .into_iter()
            .map(|c| (c.nueva, self.juez.probabilidad(base, &c.senales)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }

    fn candidatas(&self, leida: &str, confianza: f32) -> Vec<Candidata> {
        self.propuestas(leida, confianza, |_, v| v)
    }

    /// Palabras conocidas que salen de deshacer una confusión de letras o de
    /// cambiar una sola letra.
    fn propuestas(&self, leida: &str, confianza: f32, ajuste: impl Fn(&str, Votos) -> Votos) -> Vec<Candidata> {
        if leida.chars().count() < 3 || !solo_letras(leida) {
            return Vec::new();
        }
        let uso = |t: &str| self.vocabulario.get(t).copied().unwrap_or(0);
        let mut halladas: BTreeMap<String, (String, String)> = BTreeMap::new();
        let tiene_minusculas = leida.chars().any(char::is_lowercase);
        let mut probar = |i: usize, a: &str, b: &str| {
            // «caracterIzados»: dentro de una palabra en minúsculas no va una mayúscula.
            let b = &if i > 0 && tiene_minusculas { b.to_lowercase() } else { b.to_string() };
            let nueva = format!("{}{b}{}", &leida[..i], &leida[i + a.len()..]);
            let minusculas = nueva.to_lowercase();
            if minusculas != leida.to_lowercase() && (uso(&minusculas) > 0 || lexico::frecuencia(&minusculas).is_some()) {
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

        let uso_leida = uso(&leida.to_lowercase());
        let frecuencias: Vec<f32> =
            halladas.keys().map(|n| juez::frecuencia(n, uso(&n.to_lowercase()))).collect();
        halladas
            .into_iter()
            .enumerate()
            .map(|(k, (nueva, letras))| {
                let rivales = frecuencias.iter().enumerate().filter(|(i, _)| *i != k).map(|(_, f)| *f);
                let Votos(ciertas, falsas) = ajuste(&nueva, self.votos(&letras.0, &letras.1));
                let senales = Propuesta {
                    leida,
                    nueva: &nueva,
                    confianza,
                    votos: (ciertas, falsas),
                    usos: (uso_leida, uso(&nueva.to_lowercase())),
                    rival: rivales.fold(lexico::DESCONOCIDA, f32::max),
                }
                .senales();
                Candidata { letras, nueva, senales }
            })
            .collect()
    }

    fn votos(&self, a: &str, b: &str) -> Votos {
        let de = |p: &Perfil| p.confusiones.get(a).and_then(|d| d.get(b)).copied().unwrap_or_default();
        let (mios, suyos) = (de(self), self.base.map(de).unwrap_or_default());
        Votos(mios.0 + suyos.0, mios.1 + suyos.1)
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
            self.corregir_palabras(pagina.bloques.iter_mut().flat_map(Bloque::palabras_mut));
        }
        cambian_tipos
    }

    /// Corrige palabras seguidas leídas por el OCR y ajusta su confianza. Las que llevan estilo son digitales y no se tocan.
    pub fn corregir_palabras<'a>(&self, palabras: impl IntoIterator<Item = &'a mut Palabra>) {
        let mut cortada = false;
        for p in palabras.into_iter().filter(|p| p.estilo.is_none()) {
            // Los trozos de una palabra partida con guion no están en ningún vocabulario.
            let trozo = std::mem::replace(&mut cortada, p.texto.ends_with('-')) || cortada;
            if let Some(nueva) = (!trozo).then(|| self.corregir(&p.texto, p.confianza)).flatten() {
                p.texto_ocr = Some(std::mem::replace(&mut p.texto, nueva));
            }
            if !trozo {
                p.confianza = self.recelar(&p.texto, p.confianza);
            }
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

#[cfg(test)]
mod pruebas;
