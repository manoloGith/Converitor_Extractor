//! Formas de montar una página en Word.
//!
//! Lo normal es que todo el texto vaya en párrafos seguidos. Un cuadro de texto
//! solo compensa si sin él la página se descoloca, como en un cartel o un mapa.

use super::{Creador, Medidas, modelo};
use super::pagina::{Maqueta, son_columnas_de_texto};
use super::parrafo::tamano;
use crate::aspecto::{PaginaVista, es_dibujo};

/// Parte que se conserva de los huecos y de los renglones, para no pasar de página.
const APRETAR: [(f32, f32); 3] = [(1.0, 1.0), (0.85, 0.985), (0.6, 0.96)];
/// Puntos que conviene dejar libres al final de la página.
const LIBRE: f32 = 20.0;

/// Una forma de montar la página.
#[derive(Clone, PartialEq, Debug)]
pub struct Plan {
    /// Bloques que van fijos en su sitio en vez de seguidos.
    pub fijos: Vec<bool>,
    /// Parte que se conserva de los huecos entre párrafos.
    pub huecos: f32,
    /// Parte que se conserva de la distancia entre renglones.
    pub renglones: f32,
}

impl Plan {
    pub fn seguido(bloques: usize) -> Self {
        Self { fijos: vec![false; bloques], huecos: 1.0, renglones: 1.0 }
    }
}

/// Qué bloques pueden ir fijos, de ninguno a todos.
fn repartos(v: &PaginaVista) -> Vec<Vec<bool>> {
    let bloques = &v.pagina.bloques;
    let n = bloques.len();
    let con_texto: Vec<usize> =
        (0..n).filter(|&i| !es_dibujo(&bloques[i]) && (!bloques[i].lineas.is_empty() || bloques[i].tabla.is_some())).collect();
    let maqueta = Maqueta::nueva(bloques);
    let al_lado: Vec<usize> = maqueta.al_lado(&con_texto, &|columnas| son_columnas_de_texto(v, columnas));
    let palabras = |i: usize| bloques[i].palabras().count();

    let mut grupos: Vec<Vec<bool>> = vec![vec![false; n]];
    let mut anadir = |indices: &[usize]| {
        let mut fijos = grupos.last().cloned().unwrap_or_default();
        indices.iter().for_each(|&i| fijos[i] = true);
        if grupos.last() != Some(&fijos) {
            grupos.push(fijos);
        }
    };
    let sueltos = maqueta.sueltos(&con_texto);
    anadir(&sueltos);
    let seguidos: Vec<usize> = con_texto.iter().copied().filter(|i| !sueltos.contains(i)).collect();
    anadir(&maqueta.al_margen(&seguidos, &palabras));
    anadir(&al_lado.iter().copied().filter(|&i| palabras(i) <= 4).collect::<Vec<_>>());
    anadir(&al_lado);
    anadir(&con_texto);
    grupos
}

/// Lo que el modelo ve de una página y de una forma de montarla.
pub const RASGOS: [&str; 25] = [
    "bloques", "palabras", "renglones", "en_tablas", "tablas", "fondo", "aspecto", "escaneada", "dibujos", "reglas",
    "sueltos", "densidad", "letra", "al_lado", "columnas", "marginales", "sin_sitio", "en_cuadros", "cuadros", "huecos", "renglon", "desvio", "desvio_mayor",
    "fin", "invisibles",
];

/// Compara una forma ya escrita con la página original.
pub fn rasgos(v: &PaginaVista, plan: &Plan, medidas: &Medidas) -> [f32; RASGOS.len()] {
    let p = &v.pagina;
    let de_texto = |i: &usize| !es_dibujo(&p.bloques[*i]) && (!p.bloques[*i].lineas.is_empty() || p.bloques[*i].tabla.is_some());
    let con_texto: Vec<usize> = (0..p.bloques.len()).filter(de_texto).collect();
    let palabras = |i: usize| p.bloques[i].palabras().count() as f32;
    let total = con_texto.iter().map(|&i| palabras(i)).sum::<f32>().max(1.0);
    let parte = |elegidos: &[usize]| elegidos.iter().map(|&i| palabras(i)).sum::<f32>() / total;
    let elegir = |f: &dyn Fn(usize) -> bool| con_texto.iter().copied().filter(|&i| f(i)).collect::<Vec<_>>();
    let tablas = elegir(&|i| p.bloques[i].tabla.is_some());
    let fijos = elegir(&|i| plan.fijos[i]);
    let maqueta = Maqueta::nueva(&p.bloques);
    let al_lado = maqueta.al_lado(&con_texto, &|_| false);
    let sin_columnas = maqueta.al_lado(&con_texto, &|c| son_columnas_de_texto(v, c));
    let area: f32 = con_texto.iter().map(|&i| p.bloques[i].caja.area()).sum();
    let mut letras: Vec<f32> = con_texto.iter().flat_map(|&i| &p.bloques[i].lineas).map(tamano).collect();
    letras.sort_by(f32::total_cmp);
    let n = medidas.desvios.len().max(1) as f32;
    let logaritmo = |n: usize| (n as f32).ln_1p();
    [
        logaritmo(con_texto.len()),
        total.ln_1p(),
        logaritmo(letras.len()),
        parte(&tablas),
        logaritmo(tablas.len()),
        f32::from(v.fondo.is_some()),
        p.ancho / p.alto.max(1.0),
        f32::from(p.bloques.iter().flat_map(|b| b.palabras()).any(|p| p.confianza < 1.0)),
        logaritmo(p.bloques.iter().filter(|b| es_dibujo(b)).count()),
        logaritmo(v.reglas.len()),
        logaritmo(v.sueltos.len()),
        area / (p.ancho * p.alto).max(1.0),
        letras.get(letras.len() / 2).copied().unwrap_or(0.0) / p.alto.max(1.0) * 100.0,
        parte(&sin_columnas),
        parte(&al_lado) - parte(&sin_columnas),
        parte(&elegir(&|i| p.bloques[i].tipo.es_marginal())),
        parte(&maqueta.sueltos(&con_texto)),
        parte(&fijos),
        logaritmo(fijos.len()),
        plan.huecos,
        plan.renglones,
        medidas.desvios.iter().map(|d| d.min(50.0)).sum::<f32>() / n,
        medidas.desvios.iter().copied().fold(0.0, f32::max).min(200.0),
        medidas.fin,
        logaritmo(medidas.tablas),
    ]
}

/// Lo que tiene que ganar una página para que compense tener todo su texto en
/// cuadros, y para que compense tener alguno. Los usa también `entrenar.py`.
const COSTE_TEXTO: f32 = 0.1;
const COSTE_CUADRO: f32 = 0.02;

fn coste(rasgos: &[f32; RASGOS.len()]) -> f32 {
    let rasgo = |nombre: &str| RASGOS.iter().position(|r| *r == nombre).map_or(0.0, |i| rasgos[i]);
    COSTE_TEXTO * rasgo("en_cuadros") + if rasgo("cuadros") > 0.0 { COSTE_CUADRO } else { 0.0 }
}

impl Creador<'_> {
    /// Formas posibles de una página, de la que menos cuadros usa a la que más, con
    /// lo que se calcula al escribirlas de prueba.
    pub fn formas(&self, v: &PaginaVista, hay_marginales: bool) -> Vec<(Plan, Medidas)> {
        let probar = |plan: Plan| {
            let mut prueba = Creador::nuevo(self.opciones, self.tamano);
            prueba.paquete.simulado = true;
            prueba.plan = plan;
            prueba.pagina(v, hay_marginales, true);
            (prueba.plan, prueba.medidas)
        };
        let repartos = repartos(v);
        let ultimo = repartos.len() - 1;
        let mut formas = Vec::new();
        for (n, fijos) in repartos.into_iter().enumerate() {
            // Con todo fijo no hay nada que apretar.
            let niveles = if n == ultimo && n > 0 { &APRETAR[..1] } else { &APRETAR[..] };
            for &(huecos, renglones) in niveles {
                formas.push(probar(Plan { fijos: fijos.clone(), huecos, renglones }));
            }
            let normal = &formas[formas.len() - niveles.len()].1;
            let falta = LIBRE - v.pagina.alto * (1.0 - normal.fin);
            if niveles.len() > 1 && falta > 0.0 && normal.huecos > 0.0 {
                // Llega al final de la página: se quita de los huecos justo lo que falta.
                let huecos = (1.0 - falta / normal.huecos).max(0.3);
                formas.push(probar(Plan { fijos, huecos, renglones: 1.0 }));
            }
        }
        formas
    }

    /// Compara cada forma con la página original y se queda con la que el modelo
    /// cree que se parecerá más con menos cuadros.
    pub fn elegir(&self, v: &PaginaVista, hay_marginales: bool) -> Plan {
        let valor = |(plan, medidas): (Plan, Medidas)| {
            let rasgos = rasgos(v, &plan, &medidas);
            (modelo::parecido(&rasgos) - coste(&rasgos), plan)
        };
        let mejor = self.formas(v, hay_marginales).into_iter().map(valor).reduce(|a, b| if b.0 > a.0 { b } else { a });
        mejor.map_or_else(|| Plan::seguido(v.pagina.bloques.len()), |(_, plan)| plan)
    }
}
