#[path = "src/winres.rs"]
mod winres;

fn main() {
    // стиль Fluent — как WPF-UI у C#-версии; на всех платформах один (на Linux — для проверок и снимков)
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    // имена элементов — проверкам окон (`i-slint-backend-testing`: найти кнопку по имени); в выпуске их нет
    let config = config.with_debug_info(std::env::var("PROFILE").as_deref() == Ok("debug"));
    slint_build::compile_with_config("ui/board.slint", config).expect("ui/board.slint собирается");
    // значок exe (`src/winres.rs`); ponytail: только MSVC — релиз собирается им (`rust.yml`), ld из MinGW `.res` не берёт
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let res = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("app.res");
        std::fs::write(&res, winres::icon_res(include_bytes!("ui/app.ico"))).expect("app.res пишется");
        println!("cargo:rustc-link-arg-bins={}", res.display());
    }
}
