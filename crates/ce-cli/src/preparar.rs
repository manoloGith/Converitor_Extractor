//! Descarga de las bibliotecas y los modelos, comprobando su huella SHA-256.

use crate::Resultado;
use clap::ValueEnum;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Cursor, Read};
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Sistema {
    Windows,
    Linux,
}

impl Sistema {
    pub fn actual() -> Self {
        if cfg!(windows) { Self::Windows } else { Self::Linux }
    }
}

struct Descarga {
    url: &'static str,
    sha256: &'static str,
    /// Archivo que se saca del comprimido. Vacío si se guarda tal cual.
    dentro: &'static str,
    destino: &'static str,
    /// Licencias que acompañan a la biblioteca: un archivo o una carpeta del comprimido.
    licencias: &'static [&'static str],
}

const fn d(url: &'static str, sha256: &'static str, dentro: &'static str, destino: &'static str) -> Descarga {
    Descarga { url, sha256, dentro, destino, licencias: &[] }
}

const fn con_licencias(d: Descarga, licencias: &'static [&'static str]) -> Descarga {
    Descarga { licencias, ..d }
}

const WINDOWS: &[Descarga] = &[
    con_licencias(d("https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F8230/pdfium-win-x64.tgz",
      "87e9e231c61305fb571cd18e2fa19f9d95a2f3604bd2214a82153da9bfaebdfa", "bin/pdfium.dll", "pdfium.dll"), &["LICENSE", "licenses/"]),
    con_licencias(d("https://github.com/microsoft/onnxruntime/releases/download/v1.31.0/onnxruntime-win-x64-1.31.0.zip",
      "3958d8a44984160692c1b4ffd0de3cb48f8c39f9d34bb31e433db06e30b82195",
      "onnxruntime-win-x64-1.31.0/lib/onnxruntime.dll", "onnxruntime.dll"), &["onnxruntime-win-x64-1.31.0/LICENSE", "onnxruntime-win-x64-1.31.0/ThirdPartyNotices.txt"]),
];

const LINUX: &[Descarga] = &[
    con_licencias(d("https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F8230/pdfium-linux-x64.tgz",
      "c6574db9540041abed514ec5ab51a764a281b9c36bee764b81397ac39ead63a8", "lib/libpdfium.so", "libpdfium.so"), &["LICENSE", "licenses/"]),
    con_licencias(d("https://github.com/microsoft/onnxruntime/releases/download/v1.31.0/onnxruntime-linux-x64-1.31.0.tgz",
      "cc5c72baf5ae5c8238a6841f0897227be2d02826b9cf98eaf02fdefaeeb03a57",
      "onnxruntime-linux-x64-1.31.0/lib/libonnxruntime.so.1.31.0", "libonnxruntime.so"), &["onnxruntime-linux-x64-1.31.0/LICENSE", "onnxruntime-linux-x64-1.31.0/ThirdPartyNotices.txt"]),
];

const MODELOS: &[Descarga] = &[
    d("https://github.com/GreatV/oar-ocr/releases/download/v0.7.0/pp-ocrv6_small_det.onnx",
      "d73e0058b7a8086bbd57f3d10b8bcd4ff95363f67e06e2762b5e814fe9c9410e", "", "modelos/pp-ocrv6_small_det.onnx"),
    d("https://github.com/GreatV/oar-ocr/releases/download/v0.7.0/pp-ocrv6_small_rec.onnx",
      "5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634", "", "modelos/pp-ocrv6_small_rec.onnx"),
    d("https://github.com/GreatV/oar-ocr/releases/download/v0.7.0/ppocrv6_dict.txt",
      "b5f2bfe2bdd9448429e3e82b51c789775d9b42f2403d082b00662eb77e401c5d", "", "modelos/ppocrv6_dict.txt"),
    d("https://github.com/GreatV/oar-ocr/releases/download/v0.3.0/pp-lcnet_x1_0_doc_ori.onnx",
      "bbcd6c2b43ab15d2e605455aef2cd280ab87b570824522d24a69e9298875a1ac", "", "modelos/pp-lcnet_x1_0_doc_ori.onnx"),
    d("https://github.com/GreatV/oar-ocr/releases/download/v0.3.0/pp-doclayout-s.onnx",
      "c2336493a0a13cd9b9b457ca68aea370b327c362a4a7da4917c2bba96029bceb", "", "modelos/pp-doclayout-s.onnx"),
    d("https://github.com/GreatV/oar-ocr/releases/download/v0.11.2/pp-doclayoutv4.onnx",
      "88729081d05408c7435a0c8766dc62f03d655767cca220bae00742e7a0cdf49a", "", "modelos/pp-doclayoutv4.onnx"),
    d("https://huggingface.co/Magn1mf/pp-ocrv6-small-htr-onnx/resolve/a1407c6f95a480177421d289d9d17df4f2e44d18/htr-small-fp32.onnx",
      "8a9442932438bd8b41506f863fd59e3d9708463472e403f8e1deef78e2b5c3a4", "", "modelos/htr-small-fp32.onnx"),
];

const MANUSCRITA: &str = "htr-small";

pub fn preparar(carpeta: &Path, sistema: Sistema) -> Resultado {
    fs::create_dir_all(carpeta.join("modelos"))?;
    let bibliotecas = if sistema == Sistema::Windows { WINDOWS } else { LINUX };
    for archivo in bibliotecas.iter().chain(MODELOS) {
        let destino = carpeta.join(archivo.destino);
        // El archivo solo aparece con su nombre definitivo si llegó entero.
        if destino.is_file() {
            println!("Ya está: {}", archivo.destino);
            continue;
        }
        println!("Descargando {}…", archivo.destino);
        let datos = match descargar(archivo, carpeta) {
            Ok(d) => d,
            // El programa funciona igual sin este: solo lee peor lo escrito a mano.
            Err(e) if archivo.destino.contains(MANUSCRITA) => {
                eprintln!("No se ha podido descargar el modelo de letra manuscrita, que es opcional ({e})");
                continue;
            }
            Err(e) => return Err(format!("{}: {e}", archivo.url).into()),
        };
        let temporal = destino.with_extension("parte");
        fs::write(&temporal, datos)?;
        fs::rename(temporal, destino)?;
    }
    println!("Todo listo en {}", carpeta.display());
    Ok(())
}

fn descargar(archivo: &Descarga, carpeta: &Path) -> Resultado<Vec<u8>> {
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    let agente = ureq::Agent::new_with_config(ureq::Agent::config_builder().tls_config(tls).build());
    let datos = agente.get(archivo.url).call()?.into_body().into_with_config().limit(500 << 20).read_to_vec()?;
    let huella: String = Sha256::digest(&datos).iter().map(|b| format!("{b:02x}")).collect();
    if huella != archivo.sha256 {
        return Err("el archivo descargado no es el esperado".into());
    }
    if archivo.dentro.is_empty() {
        return Ok(datos);
    }
    let mut biblioteca = None;
    let licencias = carpeta.join("licencias").join(Path::new(archivo.destino).file_stem().unwrap_or_default());
    recorrer(&datos, archivo.url.ends_with(".zip"), |nombre, leer| {
        let mut contenido = Vec::new();
        if nombre == archivo.dentro {
            leer.read_to_end(&mut contenido)?;
            biblioteca = Some(contenido);
        } else if archivo.licencias.iter().any(|l| nombre == *l || (l.ends_with('/') && nombre.starts_with(l))) {
            leer.read_to_end(&mut contenido)?;
            fs::create_dir_all(&licencias)?;
            fs::write(licencias.join(Path::new(nombre).file_name().unwrap_or_default()), contenido)?;
        }
        Ok(())
    })?;
    biblioteca.ok_or_else(|| format!("no contiene {}", archivo.dentro).into())
}

/// Pasa por los archivos de un comprimido, `.zip` o `.tgz`.
fn recorrer(datos: &[u8], zip: bool, mut ver: impl FnMut(&str, &mut dyn Read) -> Resultado) -> Resultado {
    if zip {
        let mut comprimido = zip::ZipArchive::new(Cursor::new(datos))?;
        for i in 0..comprimido.len() {
            let mut entrada = comprimido.by_index(i)?;
            if entrada.is_file() {
                let nombre = entrada.name()?.into_owned();
                ver(&nombre, &mut entrada)?;
            }
        }
        return Ok(());
    }
    for entrada in tar::Archive::new(flate2::read::GzDecoder::new(datos)).entries()? {
        let mut entrada = entrada?;
        if entrada.header().entry_type().is_file() {
            let nombre = entrada.path()?.to_string_lossy().trim_start_matches("./").to_string();
            ver(&nombre, &mut entrada)?;
        }
    }
    Ok(())
}
