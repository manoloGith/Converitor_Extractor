//! Capa de texto invisible.

use ce_modelo::{Linea, Pagina, Palabra};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use std::collections::BTreeMap;
use std::fmt::Write;

/// Fuente con letras vacías, todas de media unidad de ancho.
///
/// Se incluye en el PDF y solo sirve para que los lectores sepan qué letra hay
/// en cada sitio: así no importa qué fuentes tenga el equipo ni qué alfabeto sea.
#[derive(Default)]
pub struct Fuente {
    letras: BTreeMap<char, u16>,
}

const ANCHO_LETRA: f32 = 0.5;
/// Parte de la altura del renglón que queda bajo la línea de base.
const DESCENSO: f32 = 0.2;

impl Fuente {
    fn codificar(&mut self, texto: &str) -> String {
        let mut hex = String::new();
        for c in texto.chars() {
            let siguiente = self.letras.len() as u16 + 1;
            let codigo = *self.letras.entry(c).or_insert(siguiente);
            let _ = write!(hex, "{codigo:04X}");
        }
        hex
    }

    /// Escribe la fuente en el PDF, en el objeto que se reservó para ella.
    pub fn guardar(self, pdf: &mut Document, id: ObjectId) {
        let glifos = self.letras.len() as u16 + 1;
        let ttf = fuente_vacia(glifos);
        let largo = ttf.len() as i64;
        let archivo = pdf.add_object(comprimido(dictionary! { "Length1" => largo }, ttf));
        let descriptor = pdf.add_object(dictionary! {
            "Type" => "FontDescriptor", "FontName" => "CEAAAA+SinGlifos", "Flags" => 4,
            "FontBBox" => vec![0.into(), (-200).into(), 500.into(), 800.into()],
            "ItalicAngle" => 0, "Ascent" => 800, "Descent" => -200, "CapHeight" => 700, "StemV" => 80,
            "FontFile2" => archivo,
        });
        let cid = pdf.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => "CEAAAA+SinGlifos",
            "CIDSystemInfo" => dictionary! {
                "Registry" => Object::string_literal("Adobe"), "Ordering" => Object::string_literal("Identity"),
                "Supplement" => 0,
            },
            "FontDescriptor" => descriptor, "DW" => 500, "CIDToGIDMap" => "Identity",
        });
        let unicode = pdf.add_object(comprimido(Dictionary::new(), self.a_unicode().into_bytes()));
        pdf.set_object(id, dictionary! {
            "Type" => "Font", "Subtype" => "Type0", "BaseFont" => "CEAAAA+SinGlifos", "Encoding" => "Identity-H",
            "DescendantFonts" => vec![cid.into()], "ToUnicode" => unicode,
        });
    }

    fn a_unicode(&self) -> String {
        let mut s = String::from(
            "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo \
             << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n\
             /CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
        );
        let pares: Vec<_> = self.letras.iter().collect();
        for grupo in pares.chunks(100) {
            let _ = writeln!(s, "{} beginbfchar", grupo.len());
            for (letra, codigo) in grupo {
                let _ = write!(s, "<{codigo:04X}> <");
                for u in letra.encode_utf16(&mut [0; 2]) {
                    let _ = write!(s, "{u:04X}");
                }
                s.push_str(">\n");
            }
            s.push_str("endbfchar\n");
        }
        s.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
        s
    }
}

/// Un flujo de datos comprimido.
pub fn comprimido(dic: Dictionary, datos: Vec<u8>) -> Stream {
    let mut s = Stream::new(dic, datos);
    // Si no se puede comprimir, se guarda tal cual.
    let _ = s.compress();
    s
}

/// Órdenes que escriben las palabras elegidas de la página, en orden de lectura.
///
/// `a_pdf` pasa de la página enderezada a las coordenadas del PDF.
pub fn escribir(
    pagina: &Pagina,
    fuente: &mut Fuente,
    nombre: &str,
    incluir: impl Fn(&Palabra) -> bool,
    a_pdf: impl Fn(f32, f32) -> (f32, f32),
) -> Vec<u8> {
    let mut s = String::from("BT\n3 Tr\n");
    let vacio = s.len();
    let lineas = pagina.bloques.iter().flat_map(|b| {
        b.lineas.iter().chain(b.tabla.iter().flat_map(|t| &t.celdas).flat_map(|c| &c.lineas))
    });
    for linea in lineas {
        escribir_linea(&mut s, linea, fuente, nombre, &incluir, &a_pdf);
    }
    if s.len() == vacio {
        return Vec::new();
    }
    s.push_str("ET\n");
    s.into_bytes()
}

fn escribir_linea(
    s: &mut String,
    linea: &Linea,
    fuente: &mut Fuente,
    nombre: &str,
    incluir: impl Fn(&Palabra) -> bool,
    a_pdf: impl Fn(f32, f32) -> (f32, f32),
) {
    for p in linea.palabras.iter().filter(|p| incluir(p) && !p.texto.is_empty()) {
        // La altura del renglón hace que la selección quede uniforme, salvo si
        // la palabra es de otro tamaño.
        let caja = if p.caja.alto > 0.6 * linea.caja.alto { (linea.caja.y, linea.caja.alto) } else { (p.caja.y, p.caja.alto) };
        let (arriba, alto) = caja;
        if alto <= 0.0 || p.caja.ancho <= 0.0 {
            continue;
        }
        let base = arriba + alto * (1.0 - DESCENSO);
        let (x, y) = a_pdf(p.caja.x, base);
        // Vectores unitarios de la página enderezada vistos en el PDF.
        let (hx, hy) = a_pdf(p.caja.x + 100.0, base);
        let (vx, vy) = a_pdf(p.caja.x, base - 100.0);
        let u = |a: f32, b: f32| (a - b) / 100.0;
        let letras = p.texto.chars().count() as f32;
        let estirar = 100.0 * p.caja.ancho / (letras * ANCHO_LETRA * alto);
        let hex = fuente.codificar(&p.texto) + &fuente.codificar(" ");
        let _ = writeln!(
            s,
            "/{nombre} {alto:.2} Tf {estirar:.2} Tz {:.5} {:.5} {:.5} {:.5} {x:.2} {y:.2} Tm <{hex}> Tj",
            u(hx, x), u(hy, y), u(vx, x), u(vy, y),
        );
    }
}

/// Una fuente TrueType mínima y válida con todos los glifos vacíos.
fn fuente_vacia(glifos: u16) -> Vec<u8> {
    let n = glifos;
    let be = |v: &[i32]| -> Vec<u8> { v.iter().flat_map(|&x| (x as u16).to_be_bytes()).collect() };
    let mut head = be(&[1, 0, 1, 0, 0, 0, 0x5F0F, 0x3CF5, 0, 1000]);
    head.extend([0; 16]);
    head.extend(be(&[0, -200, 500, 800, 0, 8, 2, 0, 0]));
    let mut hhea = be(&[1, 0, 800, -200, 0, 500, 0, 0, 500, 1, 0, 0]);
    hhea.extend(be(&[0, 0, 0, 0, 0, 1]));
    let mut maxp = be(&[1, 0, i32::from(n), 0, 0, 0, 0, 2]);
    maxp.extend([0; 16]);
    let mut hmtx = be(&[500, 0]);
    hmtx.extend(vec![0; 2 * (usize::from(n) - 1)]);
    let loca = vec![0; 2 * (usize::from(n) + 1)];
    // Tabla de caracteres vacía: el PDF ya dice qué glifo es cada código.
    let cmap = be(&[0, 1, 3, 0, 0, 12, 4, 24, 0, 2, 2, 0, 0, 0xFFFF, 0, 0xFFFF, 1, 0]);
    let tablas: [(&[u8; 4], Vec<u8>); 7] = [
        (b"cmap", cmap), (b"glyf", vec![0; 4]), (b"head", head), (b"hhea", hhea), (b"hmtx", hmtx),
        (b"loca", loca), (b"maxp", maxp),
    ];
    let mut salida = be(&[1, 0, 7, 64, 2, 48]);
    let mut datos = Vec::new();
    for (nombre, tabla) in &tablas {
        let suma = tabla.chunks(4).fold(0u32, |s, c| {
            let mut b = [0; 4];
            b[..c.len()].copy_from_slice(c);
            s.wrapping_add(u32::from_be_bytes(b))
        });
        salida.extend_from_slice(*nombre);
        for v in [suma, (12 + 16 * tablas.len() + datos.len()) as u32, tabla.len() as u32] {
            salida.extend(v.to_be_bytes());
        }
        datos.extend_from_slice(tabla);
        datos.resize(datos.len().next_multiple_of(4), 0);
    }
    salida.extend(datos);
    salida
}

