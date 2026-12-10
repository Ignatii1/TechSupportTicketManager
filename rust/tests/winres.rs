//! Значок exe (`src/winres.rs`, его зовёт `build.rs`): `.res` из `ui/app.ico` — байт в байт как у компилятора ресурсов.
//! Golden `tests/golden/app.res` сделан `llvm-rc` (link.exe берёт такой `.res` так же, как от `rc.exe`), в папке с `app.ico`:
//!     printf '1 ICON "app.ico"\n' > app.rc && llvm-rc /fo app.res app.rc

use std::fs;
use std::path::Path;
use ticketboard::winres::icon_res;

#[test]
fn the_icon_res_is_what_llvm_rc_makes_of_app_ico() {
    let ours = icon_res(include_bytes!("../ui/app.ico"));
    let rc: &[u8] = include_bytes!("golden/app.res");
    let first = ours.iter().zip(rc).position(|(a, b)| a != b).unwrap_or(ours.len().min(rc.len()));
    assert!(ours == rc, "не как у llvm-rc: длина {} против {}, первое расхождение — байт {first}", ours.len(), rc.len());
}

/// Значок exe — тот же, что у C# (`<ApplicationIcon>`). Пропускается там, где папки C# нет (копия `rust/` у прогона мутантов).
#[test]
fn the_app_ico_is_byte_identical_to_the_csharp_one() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let original = root.join("../TicketBoard/Assets/app.ico");
    if !original.exists() {
        return;
    }
    let copy = fs::read(root.join("ui/app.ico")).unwrap();
    assert!(copy == fs::read(original).unwrap(), "ui/app.ico не совпал с TicketBoard/Assets/app.ico");
}
