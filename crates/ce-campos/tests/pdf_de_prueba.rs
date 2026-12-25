//! Crea una plantilla con la factura digital y la aplica a las escaneadas.
//!
//! Necesita las bibliotecas y los modelos (`converitor preparar`), en `CE_RUNTIME`
//! o en la carpeta `runtime` del repositorio.

use ce_campos::{Estado, Plantilla, TipoCampo, buscar_habituales, sugerir};
use ce_modelo::TipoBloque;
use ce_nucleo::{Config, Nucleo, Opciones};
use std::path::{Path, PathBuf};

#[test]
#[ignore = "necesita los modelos"]
fn plantilla_digital_sobre_escaneados() {
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let carpeta = std::env::var_os("CE_RUNTIME").map_or_else(|| raiz.join("runtime"), PathBuf::from);
    let nucleo = Nucleo::nuevo(Config::en(carpeta)).expect("faltan las bibliotecas; usa «converitor preparar»");
    let opciones = Opciones::default();
    let ruta = |version: &str| raiz.join(format!("pruebas/pdf/factura{version}.pdf"));

    let muestra = nucleo.analizar(ruta(""), &opciones).unwrap();
    let tabla = muestra.paginas[0].bloques.iter().find(|b| b.tipo == TipoBloque::Tabla).unwrap();
    let mut campos: Vec<_> = buscar_habituales(&muestra).iter().map(|h| h.a_campo()).collect();
    campos.push(sugerir(&muestra, 1, tabla.caja.ampliar(2.0)));
    let plantilla = Plantilla::crear("Factura", &muestra, campos);

    for version in ["", "_escaneado", "_malo"] {
        let doc = nucleo.analizar(ruta(version), &opciones).unwrap();
        let registro = plantilla.extraer_con(&doc, &mut |p, zona| {
            let preparada = nucleo.preparar_pagina(ruta(version), p.numero, p.enderezado, &opciones).ok()?;
            Some(nucleo.leer_zona(&preparada, zona, TipoBloque::Parrafo).ok()?.lineas)
        });
        for (nombre, valor) in [
            ("FACTURA Nº", "2026/0147"),
            ("NIF", "B12345674"),
            ("Fecha de emisión", "2026-03-14"),
            ("Base imponible", "871.70"),
            ("Total", "1054.76"),
        ] {
            let campo = registro.campo(nombre).unwrap_or_else(|| panic!("falta {nombre}"));
            assert_eq!((campo.valor.as_str(), campo.estado), (valor, Estado::Correcto), "{nombre} en «{version}»");
        }
        let filas = registro.campos.iter().find(|c| c.tipo == TipoCampo::Tabla).unwrap();
        assert_eq!((filas.filas.len(), filas.filas[0].len()), (8, 5));
    }
}
