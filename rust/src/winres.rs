//! Значок exe — как `<ApplicationIcon>` у C#: Проводник, ярлык, закреплённая кнопка панели задач берут его из ресурсов
//! exe (окно и трей задают свой сами). `build.rs` пишет `.res` отсюда и отдаёт компоновщику MSVC, link.exe берёт его сам.
//! ponytail: кадры ICO — как лежат, число плоскостей — 1 (как пишет `llvm-rc`), язык 0x409; сверено байт в байт с
//! `llvm-rc` (`tests/winres.rs`). Испорченный ICO — паника сборки, не exe без значка.

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

/// `.res` со значком `ico` (файл ICO) номер 1 — то же, что `rc.exe` делает из `1 ICON "app.ico"`: кадры — RT_ICON 1..n,
/// их каталог (у каждого номер кадра вместо смещения) — RT_GROUP_ICON 1.
pub fn icon_res(ico: &[u8]) -> Vec<u8> {
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    // первая запись файла .res — пустая (32 байта: размер 0, заголовок 32, тип 0 и имя 0 числами)
    let mut res = vec![0, 0, 0, 0, 32, 0, 0, 0, 0xFF, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0];
    res.resize(32, 0);
    let mut group = vec![0, 0, 1, 0]; // резерв, тип 1 — значок
    group.extend(count.to_le_bytes());
    for n in 0..count {
        let dir = &ico[6 + 16 * n as usize..][..16]; // ширина, высота, цвета, резерв, плоскости, бит, размер, смещение
        let size = u32::from_le_bytes([dir[8], dir[9], dir[10], dir[11]]) as usize;
        let offset = u32::from_le_bytes([dir[12], dir[13], dir[14], dir[15]]) as usize;
        entry(&mut res, RT_ICON, n + 1, 0x1010, &ico[offset..offset + size]);
        group.extend(&dir[..4]);
        group.extend(1u16.to_le_bytes());
        group.extend(&dir[6..12]);
        group.extend((n + 1).to_le_bytes());
    }
    entry(&mut res, RT_GROUP_ICON, 1, 0x1030, &group);
    res
}

/// Запись `.res`: заголовок 32 байта (размер данных, размер заголовка, тип и имя — числами, версия данных, флаги
/// MOVEABLE|DISCARDABLE [|PURE], язык 0x409, версия, характеристики), данные, нули до кратного 4.
fn entry(res: &mut Vec<u8>, kind: u16, name: u16, flags: u16, data: &[u8]) {
    res.extend((data.len() as u32).to_le_bytes());
    res.extend(32u32.to_le_bytes());
    res.extend([0xFF, 0xFF]);
    res.extend(kind.to_le_bytes());
    res.extend([0xFF, 0xFF]);
    res.extend(name.to_le_bytes());
    res.extend([0; 4]);
    res.extend(flags.to_le_bytes());
    res.extend(0x409u16.to_le_bytes());
    res.extend([0; 8]);
    res.extend(data);
    res.resize(res.len().next_multiple_of(4), 0);
}
