//! Aprendizaje local a partir de las correcciones del usuario.
//!
//! No hay entrenamiento ni red neuronal: el [`Perfil`] recuerda ejemplos y los
//! aplica a casos parecidos, así que aprende al instante y casi no gasta CPU ni
//! RAM. Aprende tres cosas:
//!
//! 1. **Palabras** mal leídas y su corrección.
//! 2. **Confusiones** de letras (`rn` por `m`) que, junto con el vocabulario ya
//!    visto, permiten corregir palabras nuevas.
//! 3. **Tipos de bloque**: qué aspecto tienen los que el usuario ha cambiado.
//!
//! Las palabras con cifras nunca se tocan: un importe o un NIF «corregido» por
//! parecido sería peor que uno mal leído. Todo cambio deja constancia del valor
//! anterior en `texto_ocr` o `tipo_detectado`.

mod alinear;
mod tipos;

use alinear::{cambio_de_letras, parejas};
use ce_modelo::{Bloque, Documento, OrigenTexto, Palabra, TipoBloque};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::{fs, io, path::Path};
use tipos::EjemploTipo;

const VERSION_PERFIL: u32 = 1;
const MAX_VOCABULARIO: usize = 200_000;
const MAX_EJEMPLOS: usize = 2_000;
/// Veces que hay que ver una confusión para aplicarla a palabras nuevas.
const MIN_CONFUSION: u32 = 2;
/// Por encima de esta confianza no se corrige por parecido.
const CONFIANZA_SEGURA: f32 = 0.98;

/// Lo aprendido. Se guarda en un archivo JSON que no sale del equipo.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Perfil {
    version: u32,
    /// Lectura del OCR → texto correcto → veces.
    palabras: BTreeMap<String, BTreeMap<String, u32>>,
    /// Letras leídas → letras correctas → veces.
    confusiones: BTreeMap<String, BTreeMap<String, u32>>,
    /// Palabras que se sabe que están bien, en minúsculas.
    vocabulario: BTreeMap<String, u32>,
    tipos: Vec<EjemploTipo>,
}

/// Lo que ha aportado una corrección.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Aprendido {
    pub palabras: usize,
    pub tipos: usize,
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
    /// Lee el perfil. Si el archivo no existe, empieza uno vacío.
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
                Ok(perfil)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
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
    pub fn aprender(&mut self, original: &Documento, corregido: &Documento) -> Aprendido {
        let mut total = Aprendido::default();
        for antes in &original.paginas {
            let Some(despues) = corregido.paginas.iter().find(|p| p.numero == antes.numero) else { continue };
            let pares: Vec<(&Bloque, &Bloque)> = antes
                .bloques
                .iter()
                .filter_map(|a| Some((a, despues.bloques.iter().find(|b| b.id == a.id)?)))
                .collect();
            let cambia = |(a, b): &(&Bloque, &Bloque)| {
                a.tipo != b.tipo || !a.palabras().map(|p| &p.texto).eq(b.palabras().map(|p| &p.texto))
            };
            if !pares.iter().any(cambia) {
                continue;
            }
            for (a, b) in pares {
                if a.tipo != b.tipo {
                    total.tipos += 1;
                }
                self.aprender_tipo(a, antes, b.tipo);
                let (pa, pb): (Vec<&Palabra>, Vec<&Palabra>) = (a.palabras().collect(), b.palabras().collect());
                for (i, j) in parejas(&pa, &pb, |x, y| x.texto == y.texto) {
                    let leida = pa[i].texto_ocr.as_deref().unwrap_or(&pa[i].texto);
                    if pa[i].texto != pb[j].texto && self.aprender_palabra(leida, &pb[j].texto) {
                        total.palabras += 1;
                    }
                }
                self.observar(pb.iter().map(|p| p.texto.as_str()));
            }
        }
        total
    }

    /// Aprende la corrección de una palabra. Devuelve `false` si no es utilizable.
    pub fn aprender_palabra(&mut self, leida: &str, correcta: &str) -> bool {
        let (_, leida, _) = separar_signos(leida);
        let (_, correcta, _) = separar_signos(correcta);
        // Si el OCR leyó una cifra donde hay una letra también sirve; lo que no se
        // aprende es a cambiar cifras por otras cifras.
        if leida.is_empty() || !solo_letras(correcta) {
            return false;
        }
        *self.palabras.entry(leida.into()).or_default().entry(correcta.into()).or_default() += 1;
        if leida != correcta
            && let Some((a, b)) = cambio_de_letras(leida, correcta)
        {
            *self.confusiones.entry(a).or_default().entry(b).or_default() += 1;
        }
        true
    }

    fn aprender_tipo(&mut self, bloque: &Bloque, pagina: &ce_modelo::Pagina, correcto: TipoBloque) {
        if let Some(e) = EjemploTipo::nuevo(bloque, pagina, correcto) {
            if self.tipos.len() >= MAX_EJEMPLOS {
                self.tipos.remove(0);
            }
            self.tipos.push(e);
        }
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
        let existe = self.vocabulario.contains_key(&leida.to_lowercase());
        (mejor != leida && *votos > otros && !existe).then(|| mejor.clone())
    }

    fn por_parecido(&self, leida: &str, confianza: f32) -> Option<String> {
        if confianza >= CONFIANZA_SEGURA
            || leida.chars().count() < 4
            || !solo_letras(leida)
            || self.vocabulario.contains_key(&leida.to_lowercase())
        {
            return None;
        }
        let mut mejor: Option<(u64, String)> = None;
        for (a, destinos) in &self.confusiones {
            for (i, _) in leida.match_indices(a.as_str()) {
                for (b, &veces) in destinos.iter().filter(|(_, v)| **v >= MIN_CONFUSION) {
                    let candidata = format!("{}{b}{}", &leida[..i], &leida[i + a.len()..]);
                    if let Some(&uso) = self.vocabulario.get(&candidata.to_lowercase()) {
                        let puntos = u64::from(veces) * u64::from(uso);
                        if mejor.as_ref().is_none_or(|(p, _)| puntos > *p) {
                            mejor = Some((puntos, candidata));
                        }
                    }
                }
            }
        }
        mejor.map(|(_, c)| c)
    }

    /// Aplica lo aprendido a un documento recién analizado.
    ///
    /// El texto digital no se toca. Si cambia algún tipo de bloque devuelve
    /// `true`, y entonces hay que volver a numerar el documento.
    pub fn aplicar(&self, doc: &mut Documento) -> bool {
        let mut cambian_tipos = false;
        for pagina in &mut doc.paginas {
            let nuevos: Vec<Option<TipoBloque>> =
                pagina.bloques.iter().map(|b| tipos::predecir(&self.tipos, b, pagina)).collect();
            for (b, nuevo) in pagina.bloques.iter_mut().zip(nuevos) {
                if let Some(t) = nuevo {
                    b.tipo_detectado.get_or_insert(b.tipo);
                    b.tipo = t;
                    cambian_tipos = true;
                }
            }
            if pagina.origen == OrigenTexto::Digital {
                continue;
            }
            for p in pagina.bloques.iter_mut().flat_map(Bloque::palabras_mut).filter(|p| p.estilo.is_none()) {
                if let Some(nueva) = self.corregir(&p.texto, p.confianza) {
                    p.texto_ocr = Some(std::mem::replace(&mut p.texto, nueva));
                }
            }
        }
        cambian_tipos
    }

    pub fn resumen(&self) -> String {
        format!(
            "{} palabras corregidas, {} confusiones de letras, {} ejemplos de bloques y {} palabras de vocabulario",
            self.palabras.len(),
            self.confusiones.values().map(BTreeMap::len).sum::<usize>(),
            self.tipos.len(),
            self.vocabulario.len()
        )
    }
}

#[cfg(test)]
mod pruebas;
