fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into()).with_edition((1, 19));
    slint_build::compile_with_config("ui/app.slint", config).unwrap();

    // Icono y datos del programa, para el Explorador de Windows.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut recursos = winresource::WindowsResource::new();
        recursos
            .set_icon("ui/iconos/programa.ico")
            .set("ProductName", "Converitor")
            .set("FileDescription", "Converitor")
            .set("LegalCopyright", "Licencia MIT")
            .set_language(0x0C0A);
        recursos.compile().unwrap();
    }
}
