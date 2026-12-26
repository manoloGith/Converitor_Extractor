//! El archivo `.docx`: un ZIP con el texto, los estilos y las imágenes.

use super::numeracion::Numeracion;
use super::xml::{emu, escapar};
use crate::ErrorExportar;
use crate::aspecto::{Color, RecorteImagen};
use ce_modelo::Rect;
use std::collections::HashMap;
use std::io::{Cursor, Write};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

const RELACIONES: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const ESPACIOS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
    xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
    xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
    xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
    xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\" \
    xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" \
    xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"";

#[derive(Default)]
pub struct Paquete {
    imagenes: Vec<(String, Vec<u8>)>,
    /// Encabezados y pies: su contenido y si es un pie.
    marginales: Vec<(String, bool)>,
    repetidos: HashMap<(String, bool), usize>,
    pub numeracion: Numeracion,
    dibujos: usize,
    /// Solo se calcula cómo quedaría: no guarda las imágenes.
    pub simulado: bool,
}

/// Dónde va un dibujo.
pub enum Sitio {
    EnLinea,
    /// En una posición fija de la página, por delante o por detrás del texto.
    Fijo { detras: bool },
}

impl Paquete {
    /// Añade un encabezado o un pie y devuelve su referencia para la sección.
    pub fn marginal(&mut self, contenido: String, pie: bool) -> String {
        let siguiente = self.marginales.len();
        let n = *self.repetidos.entry((contenido.clone(), pie)).or_insert(siguiente);
        if n == siguiente {
            self.marginales.push((contenido, pie));
        }
        let clase = if pie { "footerReference" } else { "headerReference" };
        format!("<w:{clase} w:type=\"default\" r:id=\"rIdM{n}\"/>")
    }

    /// Añade una imagen y devuelve el contenido que la dibuja.
    pub fn imagen(&mut self, recorte: &RecorteImagen, caja: &Rect, descripcion: &str, sitio: Sitio) -> String {
        let n = self.imagenes.len();
        self.imagenes.push((format!("imagen{n}.{}", recorte.extension), if self.simulado { Vec::new() } else { recorte.datos.clone() }));
        let (ancho, alto) = (emu(caja.ancho).max(1), emu(caja.alto).max(1));
        let grafico = format!(
            "<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic>\
             <pic:nvPicPr><pic:cNvPr id=\"{n}\" name=\"Imagen {n}\"/><pic:cNvPicPr/></pic:nvPicPr>\
             <pic:blipFill><a:blip r:embed=\"rIdI{n}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
             <pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{ancho}\" cy=\"{alto}\"/></a:xfrm>\
             <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>"
        );
        let dibujo = match sitio {
            Sitio::EnLinea => {
                let propiedades = self.propiedades_dibujo(descripcion);
                format!(
                    "<w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{ancho}\" cy=\"{alto}\"/>\
                     {propiedades}{grafico}</wp:inline></w:drawing>"
                )
            }
            Sitio::Fijo { detras } => self.fijo(caja, detras, descripcion, &grafico),
        };
        format!("<w:r><w:rPr><w:sz w:val=\"2\"/></w:rPr>{dibujo}</w:r>")
    }

    /// Línea recta dibujada en una posición fija de la página.
    pub fn regla(&mut self, caja: &Rect, [r, g, b]: Color) -> String {
        let forma = format!(
            "<a:graphic><a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"><wps:wsp>\
             <wps:cNvCnPr/><wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>\
             <a:prstGeom prst=\"line\"><a:avLst/></a:prstGeom><a:ln w=\"9525\"><a:solidFill><a:srgbClr val=\"{r:02X}{g:02X}{b:02X}\"/></a:solidFill></a:ln>\
             </wps:spPr><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic>",
            emu(caja.ancho), emu(caja.alto)
        );
        let dibujo = self.fijo(caja, true, "", &forma);
        format!("<w:r><mc:AlternateContent><mc:Choice Requires=\"wps\">{dibujo}</mc:Choice></mc:AlternateContent></w:r>")
    }

    /// Cuadro de texto en una posición fija de la página, para lo que va encima
    /// de un dibujo o de otro texto.
    pub fn cuadro(&mut self, caja: &Rect, contenido: &str) -> String {
        let forma = format!(
            "<a:graphic><a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"><wps:wsp>\
             <wps:cNvSpPr txBox=\"1\"/><wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>\
             <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/><a:ln><a:noFill/></a:ln></wps:spPr>\
             <wps:txbx><w:txbxContent>{contenido}</w:txbxContent></wps:txbx>\
             <wps:bodyPr wrap=\"square\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" anchor=\"t\"><a:noAutofit/></wps:bodyPr>\
             </wps:wsp></a:graphicData></a:graphic>",
            emu(caja.ancho), emu(caja.alto)
        );
        let dibujo = self.fijo(caja, false, "", &forma);
        format!("<w:r><mc:AlternateContent><mc:Choice Requires=\"wps\">{dibujo}</mc:Choice></mc:AlternateContent></w:r>")
    }

    fn fijo(&mut self, caja: &Rect, detras: bool, descripcion: &str, grafico: &str) -> String {
        let propiedades = self.propiedades_dibujo(descripcion);
        format!(
            "<w:drawing><wp:anchor distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\" simplePos=\"0\" relativeHeight=\"{}\" \
             behindDoc=\"{}\" locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/>\
             <wp:positionH relativeFrom=\"page\"><wp:posOffset>{}</wp:posOffset></wp:positionH>\
             <wp:positionV relativeFrom=\"page\"><wp:posOffset>{}</wp:posOffset></wp:positionV>\
             <wp:extent cx=\"{}\" cy=\"{}\"/><wp:wrapNone/>{propiedades}{grafico}</wp:anchor></w:drawing>",
            self.dibujos, u8::from(detras), emu(caja.x), emu(caja.y), emu(caja.ancho), emu(caja.alto)
        )
    }

    fn propiedades_dibujo(&mut self, descripcion: &str) -> String {
        self.dibujos += 1;
        let n = self.dibujos;
        format!("<wp:docPr id=\"{n}\" name=\"Dibujo {n}\" descr=\"{}\"/><wp:cNvGraphicFramePr/>", escapar(descripcion))
    }

    /// Junta todas las piezas en un `.docx`.
    pub fn cerrar(self, cuerpo: &str, estilos: &str, titulo: &str) -> Result<Vec<u8>, ErrorExportar> {
        let mut tipos = String::from(
            "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
             <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
             <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
             <Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/>\
             <Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>",
        );
        let mut relaciones = format!("<Relationships xmlns=\"{}\">", "http://schemas.openxmlformats.org/package/2006/relationships");
        let mut partes: Vec<(String, String)> = Vec::new();
        let principal = "application/vnd.openxmlformats-officedocument.wordprocessingml";
        let mut parte = |id: String, nombre: String, clase: &str, tipo: &str, xml: String| {
            tipos += &format!("<Override PartName=\"/word/{nombre}\" ContentType=\"{principal}.{tipo}+xml\"/>");
            if !id.is_empty() {
                relaciones += &format!("<Relationship Id=\"{id}\" Type=\"{RELACIONES}/{clase}\" Target=\"{nombre}\"/>");
            }
            partes.push((format!("word/{nombre}"), xml));
        };
        let documento = format!("<w:document {ESPACIOS}><w:body>{cuerpo}</w:body></w:document>");
        parte(String::new(), "document.xml".into(), "", "document.main", documento);
        parte("rIdE".into(), "styles.xml".into(), "styles", "styles", estilos.into());
        parte("rIdN".into(), "numbering.xml".into(), "numbering", "numbering", self.numeracion.a_xml(ESPACIOS));
        parte("rIdA".into(), "settings.xml".into(), "settings", "settings", format!(
            "<w:settings {ESPACIOS}><w:defaultTabStop w:val=\"708\"/><w:characterSpacingControl w:val=\"doNotCompress\"/><w:compat>\
             <w:compatSetting w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"15\"/>\
             </w:compat><w:themeFontLang w:val=\"es-ES\"/></w:settings>"
        ));
        for (n, (contenido, pie)) in self.marginales.into_iter().enumerate() {
            let (etiqueta, clase) = if pie { ("ftr", "footer") } else { ("hdr", "header") };
            let xml = format!("<w:{etiqueta} {ESPACIOS}>{contenido}</w:{etiqueta}>");
            parte(format!("rIdM{n}"), format!("{clase}{n}.xml"), clase, clase, xml);
        }
        for (n, (nombre, _)) in self.imagenes.iter().enumerate() {
            relaciones += &format!("<Relationship Id=\"rIdI{n}\" Type=\"{RELACIONES}/image\" Target=\"media/{nombre}\"/>");
        }
        tipos += "</Types>";
        relaciones += "</Relationships>";
        let raiz = format!(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
             <Relationship Id=\"rId1\" Type=\"{RELACIONES}/officeDocument\" Target=\"word/document.xml\"/>\
             <Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" \
             Target=\"docProps/core.xml\"/></Relationships>"
        );
        let propiedades = format!(
            "<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" \
             xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:title>{}</dc:title><dc:language>es-ES</dc:language></cp:coreProperties>",
            escapar(titulo)
        );
        let fijas = [
            ("[Content_Types].xml".to_string(), tipos), ("_rels/.rels".into(), raiz),
            ("docProps/core.xml".into(), propiedades), ("word/_rels/document.xml.rels".into(), relaciones),
        ];
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let comprimido = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (nombre, xml) in fijas.into_iter().chain(partes) {
            zip.start_file(nombre, comprimido)?;
            zip.write_all(b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n")?;
            zip.write_all(xml.as_bytes())?;
        }
        // Las imágenes ya están comprimidas.
        let tal_cual = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (nombre, datos) in self.imagenes {
            zip.start_file(format!("word/media/{nombre}"), tal_cual)?;
            zip.write_all(&datos)?;
        }
        Ok(zip.finish()?.into_inner())
    }
}

/// Estilos del documento, con la letra más usada como normal.
pub fn estilos(fuente: &str, tamano: f32) -> String {
    let fuente = escapar(fuente);
    let medios = (tamano * 2.0).round() as i32;
    let mut s = format!(
        "<w:styles {ESPACIOS}><w:docDefaults><w:rPrDefault><w:rPr>\
         <w:rFonts w:ascii=\"{fuente}\" w:hAnsi=\"{fuente}\" w:eastAsia=\"{fuente}\" w:cs=\"{fuente}\"/>\
         <w:sz w:val=\"{medios}\"/><w:szCs w:val=\"{medios}\"/><w:lang w:val=\"es-ES\"/></w:rPr></w:rPrDefault>\
         <w:pPrDefault/></w:docDefaults>\
         <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>\
         <w:style w:type=\"character\" w:default=\"1\" w:styleId=\"Predeterminado\"><w:name w:val=\"Default Paragraph Font\"/></w:style>\
         <w:style w:type=\"table\" w:default=\"1\" w:styleId=\"TablaNormal\"><w:name w:val=\"Normal Table\"/><w:tblPr>\
         <w:tblInd w:w=\"0\" w:type=\"dxa\"/></w:tblPr></w:style>"
    );
    for nivel in 1..=6 {
        s += &format!(
            "<w:style w:type=\"paragraph\" w:styleId=\"Titulo{nivel}\"><w:name w:val=\"heading {nivel}\"/><w:basedOn w:val=\"Normal\"/>\
             <w:next w:val=\"Normal\"/><w:qFormat/><w:pPr><w:keepNext/><w:outlineLvl w:val=\"{}\"/></w:pPr><w:rPr><w:b/></w:rPr></w:style>",
            nivel - 1
        );
    }
    for (id, nombre) in [
        ("Encabezado", "header"), ("Pie", "footer"), ("Leyenda", "caption"), ("NotaPie", "footnote text"),
        ("Lista", "List Paragraph"),
    ] {
        s += &format!(
            "<w:style w:type=\"paragraph\" w:styleId=\"{id}\"><w:name w:val=\"{nombre}\"/><w:basedOn w:val=\"Normal\"/></w:style>"
        );
    }
    s + "</w:styles>"
}
