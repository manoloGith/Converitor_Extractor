//! Crea una plantilla con la factura digital y la aplica a las escaneadas.
//!
//! Necesita las bibliotecas y los modelos (`converitor preparar`), en `CE_RUNTIME`
//! o en la carpeta `runtime` del repositorio.

use ce_campos::{Campo, Estado, Plantilla, TipoCampo, buscar_habituales, detectar_formulario, sugerir};
use ce_modelo::TipoBloque;
use ce_nucleo::{Config, Nucleo, Opciones};
use std::path::{Path, PathBuf};

fn raiz() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn pdf(nombre: &str) -> PathBuf {
    raiz().join(format!("pruebas/pdf/{nombre}.pdf"))
}

fn nucleo() -> Nucleo {
    let carpeta = std::env::var_os("CE_RUNTIME").map_or_else(|| raiz().join("runtime"), PathBuf::from);
    Nucleo::nuevo(Config::en(carpeta)).expect("faltan las bibliotecas; usa «converitor preparar»")
}

#[test]
#[ignore = "necesita los modelos"]
fn plantilla_digital_sobre_escaneados() {
    let nucleo = nucleo();
    let opciones = Opciones::default();
    let ruta = |version: &str| pdf(&format!("factura{version}"));

    let muestra = nucleo.analizar(ruta(""), &opciones).unwrap();
    let tabla = muestra.paginas[0].bloques.iter().find(|b| b.tipo == TipoBloque::Tabla).unwrap();
    let mut campos: Vec<_> = buscar_habituales(&muestra).iter().map(|h| h.a_campo()).collect();
    campos.push(sugerir(&muestra, 1, tabla.caja.ampliar(2.0)));
    let plantilla = Plantilla::crear("Factura", &muestra, campos);

    for version in ["", "_escaneado", "_malo"] {
        let doc = nucleo.analizar(ruta(version), &opciones).unwrap();
        let registro = nucleo.extraer_campos(ruta(version), &doc, std::slice::from_ref(&plantilla), false, &opciones).remove(0);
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

#[test]
#[ignore = "necesita los modelos"]
fn formulario_impreso_sin_plantilla() {
    let (nucleo, opciones) = (nucleo(), Opciones::default());
    for version in ["", "_escaneado", "_malo"] {
        let ruta = pdf(&format!("solicitud{version}"));
        let doc = nucleo.analizar(&ruta, &opciones).unwrap();
        let registro = nucleo.extraer_campos(&ruta, &doc, &[], false, &opciones).remove(0);
        let vistos: Vec<_> = registro.campos.iter().map(|c| (c.nombre.as_str(), c.valor.as_str())).collect();
        assert_eq!(vistos, [
            ("Nombre y apellidos", "Begoña Íñiguez Peña"),
            ("DNI", "12345678Z"),
            ("Fecha de nacimiento", "1998-11-05"),
            ("Correo electrónico", "begona@ejemplo.es"),
            ("Teléfono", "600000000"),
            ("Cambio de residencia", "Sí"),
            ("Nacimiento", "No"),
            ("Omisión", "No"),
            ("¿Vive de alquiler?: Sí", "No"),
            ("¿Vive de alquiler?: No", "Sí"),
            ("Dirección", "Calle Cigüeña, 17, 2.º izquierda"),
            ("Código postal", "50001"),
            ("Municipio", "Zaragoza"),
            ("Provincia", "Zaragoza"),
            ("Personas en la vivienda", "3"),
        ], "en «{version}»");
    }
}

/// Casillas redondas, hoja de respuestas y firmas.
#[test]
#[ignore = "necesita los modelos"]
fn cuestionario_firmado() {
    let (nucleo, opciones) = (nucleo(), Opciones::default());
    for version in ["", "_escaneado", "_malo"] {
        let ruta = pdf(&format!("firmado{version}"));
        let doc = nucleo.analizar(&ruta, &opciones).unwrap();
        let registro = nucleo.extraer_campos(&ruta, &doc, &[], false, &opciones).remove(0);
        let valor = |nombre: &str| registro.campo(nombre).map(|c| c.valor.as_str());
        let respuestas: Vec<_> = (1..=12).map(|i| valor(&format!("{i:02}")).unwrap_or("?")).collect();
        assert_eq!(respuestas.concat(), "CADBBDACABDC", "en «{version}»");
        assert_eq!(["Mañana", "Tarde", "Noche"].map(valor), [Some("No"), Some("Sí"), Some("No")], "en «{version}»");
        assert_eq!(["Firma del visitante", "Firma del responsable"].map(valor), [Some("Sí"), Some("No")], "en «{version}»");
        assert_eq!(registro.campos.len(), 17, "{:?}", registro.campos);
    }
}

/// La plantilla se crea con el rellenable en blanco: sus campos y un recuadro a mano.
#[test]
#[ignore = "necesita los modelos"]
fn plantilla_mixta_de_rellenable_y_recuadro() {
    let (nucleo, opciones) = (nucleo(), Opciones::default());
    let blanco = nucleo.analizar(pdf("rellenable"), &opciones).unwrap();
    let mut campos = detectar_formulario(&blanco).campos;
    assert_eq!(campos.len(), 9);
    let titulo = blanco.paginas[0].bloques.first().unwrap();
    campos.push(Campo { nombre: "Título".into(), ..sugerir(&blanco, 1, titulo.caja.ampliar(1.0)) });
    let plantilla = Plantilla::crear("Alta", &blanco, campos);

    let ruta = pdf("rellenable_relleno");
    let doc = nucleo.analizar(&ruta, &opciones).unwrap();
    let registro = nucleo.extraer_campos(&ruta, &doc, &[plantilla], false, &opciones).remove(0);
    for (nombre, valor) in [
        ("Nombre y apellidos", "Óscar Yáñez Gutiérrez"),
        ("NIF", "12345678Z"),
        ("Fecha de alta", "2026-09-02"),
        ("Quiero recibir el boletín", "Sí"),
        ("Autorizo el uso de fotografías", "No"),
        ("Forma de pago", "Efectivo"),
        ("Título", &titulo.texto()),
    ] {
        assert_eq!(registro.campo(nombre).map(|c| c.valor.as_str()), Some(valor), "{nombre}");
    }
}
